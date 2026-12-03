//! Epson LabelWorks persistent device settings over UDP/TCP 9100 (`U`/`f`/`w`/`CF;`/`CR;`).
//!
//! Verified on real LW-Z5000 over Ethernet on 2026-11-29.
//!
//! Wire sequence (strictly NO `@` reset, NO `{` job prefix, NO UDP 0x100/0x101, NO UDP 4):
//! 1. UDP 5 (model identity check) + UDP 1 (status check: idle, no error/warning).
//! 2. UDP 2 (reserve ownership; refused -> abort before TCP).
//! 3. TCP 9100 connect + send `1B 7B 04 55 01 56 7D` (setting session start).
//! 4. Read (`f` -> 12-byte `CF;`) and/or write (`w` + 12-byte `CF;` -> 13-byte `CR;`, then read-back `f` -> `CF;`).
//! 5. Send `1B 7B 04 55 00 55 7D` (setting session end), wait until UDP 1 reports idle (`ST == 0`).
//! 6. Close TCP, then UDP 3 (release ownership). Guaranteed on every error path after reservation.
use super::{
    EpsonStatus, address,
    frames::{
        DEVICE_SETTING_SESSION_END, DEVICE_SETTING_SESSION_START, DEVICE_SETTING_WRITE_PREFIX,
        DeviceSetting, MAX_SETTING_REPLY_BODY, decode_setting_read_reply,
        decode_setting_write_reply, encode_setting_read, encode_setting_write_record,
    },
    profile,
    transfer::{connect_tcp, open_verified_session, wait_idle, with_ownership},
};
use crate::models::Epson;
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::{fmt, net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

const SETTINGS_IO_TIMEOUT: Duration = Duration::from_secs(5);
const SETTINGS_IDLE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSettings {
    pub half_cut_depth: Option<u8>,
    pub power_off: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct ReadSettingsOutcome {
    pub settings: DeviceSettings,
    pub status: EpsonStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingWriteResult {
    pub setting: DeviceSetting,
    pub previous: Option<u8>,
    pub requested: u8,
    pub value: u8,
}

#[derive(Debug, Clone)]
pub struct WriteSettingsOutcome {
    pub results: Vec<SettingWriteResult>,
    pub status: EpsonStatus,
}

#[derive(Debug)]
pub enum SettingsError {
    /// Configured model or requested setting is not supported.
    Unsupported(String),
    /// Requested value is outside the documented wire range.
    InvalidValue(String),
    /// Device busy, offline, ownership refused, protocol mismatch, nonzero result, or timeout.
    Device(anyhow::Error),
    /// Writing failed inside the session; preserves earlier completed writes and pre-write value for audit.
    WriteFailed {
        completed: Vec<SettingWriteResult>,
        failed: DeviceSetting,
        previous: Option<u8>,
        requested: u8,
        error: anyhow::Error,
    },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(reason) | Self::InvalidValue(reason) => f.write_str(reason),
            Self::Device(error) => f.write_str(&crate::error::user_message(error)),
            Self::WriteFailed {
                completed,
                failed,
                error,
                ..
            } => {
                let short = crate::error::user_message(error);
                if completed.is_empty() {
                    f.write_str(&short)
                } else {
                    let done: Vec<String> = completed
                        .iter()
                        .map(|item| format!("{}={}", item.setting.label(), item.value))
                        .collect();
                    write!(
                        f,
                        "已写入 {}，写入 {} 失败：{short}，请刷新确认",
                        done.join("、"),
                        failed.label()
                    )
                }
            }
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<anyhow::Error> for SettingsError {
    fn from(error: anyhow::Error) -> Self {
        Self::Device(error)
    }
}

fn supports_setting(device: &Epson, setting: DeviceSetting) -> bool {
    match setting {
        DeviceSetting::HalfCutDepth => device.device_setting_half_cut_depth,
        DeviceSetting::PowerOffTimer => device.device_setting_power_off,
    }
}

fn ensure_model_supported(model: &str) -> std::result::Result<&'static Epson, SettingsError> {
    let device = profile(model)
        .map_err(|_| SettingsError::Unsupported("该机型不支持设备设置".to_owned()))?;
    if !device.supports_device_settings() {
        return Err(SettingsError::Unsupported(
            "该机型不支持设备设置".to_owned(),
        ));
    }
    Ok(device)
}

fn validate_write_item(
    _model: &str,
    device: &Epson,
    setting: DeviceSetting,
    value: u8,
) -> std::result::Result<(), SettingsError> {
    if !supports_setting(device, setting) {
        return Err(SettingsError::Unsupported(format!(
            "该机型不支持{}",
            setting.label()
        )));
    }
    encode_setting_write_record(setting, value)
        .map_err(|e| SettingsError::InvalidValue(e.to_string()))?;
    Ok(())
}

fn validate_idle_status(status: &EpsonStatus) -> std::result::Result<(), SettingsError> {
    super::status::check_idle_for_settings(status).map_err(SettingsError::Device)
}

async fn write_all_timeout(
    tcp: &mut TcpStream,
    bytes: &[u8],
    io_timeout: Duration,
    label: &str,
) -> Result<()> {
    timeout(io_timeout, async {
        tcp.write_all(bytes).await?;
        tcp.flush().await
    })
    .await
    .with_context(|| format!("{label}超时"))?
    .with_context(|| format!("{label}失败"))
}

async fn read_setting_frame(
    tcp: &mut TcpStream,
    expected_prefix: &[u8; 3],
    io_timeout: Duration,
) -> Result<Vec<u8>> {
    let mut header = [0_u8; 5];
    timeout(io_timeout, tcp.read_exact(&mut header))
        .await
        .context("读取设备设置超时")?
        .context("读取设备设置失败，连接已断开")?;
    ensure!(&header[..3] == expected_prefix, "设备设置响应格式异常");
    let body_len = usize::from(u16::from_le_bytes([header[3], header[4]]));
    ensure!(
        (1..=MAX_SETTING_REPLY_BODY).contains(&body_len),
        "设备设置响应长度异常"
    );
    let mut frame = vec![0_u8; 5 + body_len];
    frame[..5].copy_from_slice(&header);
    timeout(io_timeout, tcp.read_exact(&mut frame[5..]))
        .await
        .context("读取设备设置超时")?
        .context("读取设备设置失败，连接已断开")?;
    Ok(frame)
}

async fn exchange_read(
    tcp: &mut TcpStream,
    setting: DeviceSetting,
    io_timeout: Duration,
) -> Result<u8> {
    let request = encode_setting_read(setting);
    write_all_timeout(
        tcp,
        &request,
        io_timeout,
        &format!("读取{}", setting.label()),
    )
    .await?;
    let reply = read_setting_frame(tcp, b"CF;", io_timeout).await?;
    decode_setting_read_reply(setting, &reply)
}

async fn exchange_write(
    tcp: &mut TcpStream,
    setting: DeviceSetting,
    value: u8,
    io_timeout: Duration,
) -> Result<()> {
    let record = encode_setting_write_record(setting, value)?;
    write_all_timeout(
        tcp,
        &DEVICE_SETTING_WRITE_PREFIX,
        io_timeout,
        &format!("写入{}", setting.label()),
    )
    .await?;
    write_all_timeout(
        tcp,
        &record,
        io_timeout,
        &format!("写入{}", setting.label()),
    )
    .await?;
    let reply = read_setting_frame(tcp, b"CR;", io_timeout).await?;
    decode_setting_write_reply(setting, &reply)
}

enum SessionOp<'a> {
    Read(&'static Epson),
    WriteOne(DeviceSetting, u8),
    Update(&'a [(DeviceSetting, u8)]),
}

enum SessionResult {
    Read(DeviceSettings),
    WriteOne(u8),
    Update(Vec<SettingWriteResult>),
}

async fn run_session(
    target: SocketAddr,
    model: &str,
    io_timeout: Duration,
    op: SessionOp<'_>,
) -> std::result::Result<(SessionResult, EpsonStatus), SettingsError> {
    let (session, initial) = open_verified_session(target, model, "设备设置").await?;
    validate_idle_status(&initial)?;
    with_ownership(
        &session,
        "设备正被其他主机占用，请稍后再试",
        "释放设备占用失败",
        async {
            let mut tcp = connect_tcp(session.target).await?;
            write_all_timeout(
                &mut tcp,
                &DEVICE_SETTING_SESSION_START,
                io_timeout,
                "开始设置会话",
            )
            .await?;
            let body_result: std::result::Result<SessionResult, SettingsError> = match op {
                SessionOp::Read(device) => {
                    async {
                        let half_cut_depth = if device.device_setting_half_cut_depth {
                            Some(
                                exchange_read(&mut tcp, DeviceSetting::HalfCutDepth, io_timeout)
                                    .await?,
                            )
                        } else {
                            None
                        };
                        let power_off = if device.device_setting_power_off {
                            Some(
                                exchange_read(&mut tcp, DeviceSetting::PowerOffTimer, io_timeout)
                                    .await?,
                            )
                        } else {
                            None
                        };
                        Ok(SessionResult::Read(DeviceSettings {
                            half_cut_depth,
                            power_off,
                        }))
                    }
                    .await
                }
                SessionOp::WriteOne(setting, value) => {
                    async {
                        exchange_write(&mut tcp, setting, value, io_timeout).await?;
                        let readback = exchange_read(&mut tcp, setting, io_timeout).await?;
                        Ok(SessionResult::WriteOne(readback))
                    }
                    .await
                }
                SessionOp::Update(changes) => {
                    async {
                        let mut completed = Vec::with_capacity(changes.len());
                        for &(setting, requested) in changes {
                            let previous = match exchange_read(&mut tcp, setting, io_timeout).await
                            {
                                Ok(value) => value,
                                Err(error) => {
                                    return Err(SettingsError::WriteFailed {
                                        completed,
                                        failed: setting,
                                        previous: None,
                                        requested,
                                        error,
                                    });
                                }
                            };
                            if let Err(error) =
                                exchange_write(&mut tcp, setting, requested, io_timeout).await
                            {
                                return Err(SettingsError::WriteFailed {
                                    completed,
                                    failed: setting,
                                    previous: Some(previous),
                                    requested,
                                    error,
                                });
                            }
                            let value = match exchange_read(&mut tcp, setting, io_timeout).await {
                                Ok(value) => value,
                                Err(error) => {
                                    return Err(SettingsError::WriteFailed {
                                        completed,
                                        failed: setting,
                                        previous: Some(previous),
                                        requested,
                                        error,
                                    });
                                }
                            };
                            completed.push(SettingWriteResult {
                                setting,
                                previous: Some(previous),
                                requested,
                                value,
                            });
                        }
                        Ok(SessionResult::Update(completed))
                    }
                    .await
                }
            };
            // Always attempt to end the `U` session and wait for idle before closing TCP and releasing UDP 3.
            let end_result = write_all_timeout(
                &mut tcp,
                &DEVICE_SETTING_SESSION_END,
                io_timeout,
                "结束设置会话",
            )
            .await;
            let idle_result = if end_result.is_ok() {
                Some(wait_idle(&session, model, SETTINGS_IDLE_TIMEOUT).await)
            } else {
                None
            };
            // Close TCP strictly before `with_ownership` issues UDP 3 to release device ownership.
            let _ = tcp.shutdown().await;
            drop(tcp);

            let value = body_result?;
            end_result?;
            let final_status = match idle_result {
                Some(Ok(status)) => status,
                Some(Err(error)) => return Err(SettingsError::Device(error)),
                None => {
                    return Err(SettingsError::Device(anyhow!("设置完成后未确认设备状态")));
                }
            };
            Ok((value, final_status))
        },
    )
    .await
}

/// Reads all supported persistent device settings for `model` in a single `U` session.
/// Caller must enforce IP allowlist, hold `AppState::device_lock`, and verify no job is sending.
pub async fn read_settings(
    endpoint: &str,
    model: &str,
) -> std::result::Result<ReadSettingsOutcome, SettingsError> {
    let target = address(endpoint)?;
    read_settings_at_with_timeout(target, model, SETTINGS_IO_TIMEOUT).await
}

/// Writes one persistent setting and reads it back in the same `U` session, returning the read-back value.
/// Never retries automatically.
pub async fn write_setting(
    endpoint: &str,
    model: &str,
    setting: DeviceSetting,
    value: u8,
) -> std::result::Result<u8, SettingsError> {
    let target = address(endpoint)?;
    write_setting_at_with_timeout(target, model, setting, value, SETTINGS_IO_TIMEOUT).await
}

/// Writes one or more requested settings in a single `U` session, reading previous and post-write
/// values of each item for auditability. Never retries automatically.
pub async fn write_settings(
    endpoint: &str,
    model: &str,
    changes: &[(DeviceSetting, u8)],
) -> std::result::Result<WriteSettingsOutcome, SettingsError> {
    let target = address(endpoint)?;
    write_settings_at_with_timeout(target, model, changes, SETTINGS_IO_TIMEOUT).await
}

pub(super) async fn read_settings_at_with_timeout(
    target: SocketAddr,
    model: &str,
    io_timeout: Duration,
) -> std::result::Result<ReadSettingsOutcome, SettingsError> {
    let device = ensure_model_supported(model)?;
    let (result, status) = run_session(target, model, io_timeout, SessionOp::Read(device)).await?;
    let SessionResult::Read(settings) = result else {
        unreachable!()
    };
    Ok(ReadSettingsOutcome { settings, status })
}

pub(super) async fn write_setting_at_with_timeout(
    target: SocketAddr,
    model: &str,
    setting: DeviceSetting,
    value: u8,
    io_timeout: Duration,
) -> std::result::Result<u8, SettingsError> {
    let device = ensure_model_supported(model)?;
    validate_write_item(model, device, setting, value)?;
    let (result, _) = run_session(
        target,
        model,
        io_timeout,
        SessionOp::WriteOne(setting, value),
    )
    .await?;
    let SessionResult::WriteOne(readback) = result else {
        unreachable!()
    };
    Ok(readback)
}

pub(super) async fn write_settings_at_with_timeout(
    target: SocketAddr,
    model: &str,
    changes: &[(DeviceSetting, u8)],
    io_timeout: Duration,
) -> std::result::Result<WriteSettingsOutcome, SettingsError> {
    let device = ensure_model_supported(model)?;
    if changes.is_empty() {
        return Err(SettingsError::InvalidValue(
            "请至少选择一项设备设置".to_owned(),
        ));
    }
    for &(setting, value) in changes {
        validate_write_item(model, device, setting, value)?;
    }
    let (result, status) =
        run_session(target, model, io_timeout, SessionOp::Update(changes)).await?;
    let SessionResult::Update(results) = result else {
        unreachable!()
    };
    Ok(WriteSettingsOutcome { results, status })
}

#[cfg(test)]
#[path = "epson_settings_tests.rs"]
mod tests;
