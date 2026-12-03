//! Network transport (wired LAN / Wi-Fi) for networked Brother next-generation QL2 (`ql2-bson`)
//! printers: `QL-2140NW`, `QL-2150NWB`, and `QL-4150NWB`.
//!
//! # Network Protocol Flow (Official Application Behavior)
//! - **One-way TCP 9100 + SNMP UDP 161** (standard networked QL2 path):
//!   - Read-only [`probe`] queries SNMP OID `1.3.6.1.4.1.2435.3.3.9.1.6.1.0` directly without
//!     opening TCP 9100; falls back to one `ESC i S` (`1B 69 53`) on TCP when SNMP does not
//!     answer.
//!   - Read-only [`probe_media_chip`] queries SNMP OID `1.3.6.1.4.1.2435.3.3.9.1.8.1.50.1.2.1`
//!     using multi-byte BER length decoding (`0x81` / `0x82`) and decodes the returned raw
//!     154-byte BSON media-chip document (no DC1 wrapper over SNMP) without touching TCP 9100.
//!   - [`print_job`] validates options and encodes all pages before opening any socket, checks
//!     live readiness, loaded media, Mode 9 capability (status byte 15 bit 0), and two-color roll
//!     type (status byte 25) via SNMP before writing a single byte, sets `ESC i ! 01` (do not
//!     notify) on the TCP stream, writes one page at a time, and polls SNMP until active printing
//!     is observed followed by an error-free idle state.
//! - **Two-way TCP fallback** (when no SNMP agent answers on UDP 161):
//!   - Sends `ESC i S` once before transmitting page 1 to verify readiness and media, enables
//!     `ESC i ! 00` (Notify), sends each page, and reads automatic 32-byte status notifications
//!     until `PrintingCompleted` + `WaitingToReceive`.
//! - **Strict mid-print rule**: `ESC i S` is **never** sent after print data transmission begins.
//! - **Cancellation**: [`cancel_job`] transmits `661` zero invalidate bytes followed by
//!   `ESC i CAN` (`1B 69 18`).
//! - **Failure semantics**: any error before the first print byte is written yields
//!   `PrintFailure::PreStart`; any error, fault frame, media change, or timeout after writing
//!   begins yields `PrintFailure::Uncertain` with exact `confirmed_pages` and is never retried.
//!
//! Local-agent USB, Classic Bluetooth SPP, and BLE transports reuse `models`, `media`, `chip`,
//! `mode9`, `encoding`, and `status` directly (see `crate::agent::brother_ql2`).
#[cfg(test)]
pub(crate) use super::snmp_long::{
    build_snmp_test_reply, encode_oid_arcs_for_test, requested_snmp_oid,
};
use super::{
    chip::{self, Ql2LoadedChipMedia, Ql2MediaChipV1},
    encoding::{Ql2Compression, Ql2EncodedJob, Ql2PrintOptions, cancel_command, encode_job},
    media::{Ql2Media, Ql2MediaKind},
    models::{BROTHER_SNMP_MEDIA_CHIP_OID, BROTHER_SNMP_STATUS_OID, Ql2Model},
    snmp_long::snmp_get_long_bytes,
    status::{self, Ql2PageEvent, Ql2PageProgress, Ql2Status, Ql2StatusSummary},
};
use crate::protocol::{
    connect,
    device_state::{ObservedUpdate, PrintFailure},
    snmp,
};
use anyhow::{Context, Result, bail, ensure};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, sleep, timeout},
};

const STATUS_REQUEST: [u8; 3] = [0x1B, 0x69, 0x53];
const MAX_NOTIFICATION_FRAMES_PER_PAGE: usize = 1_024;

/// Timeouts governing QL2 network probe, media-chip query, cancel, and print operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ql2LinkTimeouts {
    pub connect: Duration,
    pub status: Duration,
    pub write: Duration,
    pub completion: Duration,
    pub poll_start: Duration,
    pub poll_steady: Duration,
    pub poll_start_window: Duration,
    pub snmp_attempts: usize,
    pub snmp_wait: Duration,
}

impl Ql2LinkTimeouts {
    pub const DEFAULT: Self = Self {
        connect: Duration::from_secs(5),
        status: Duration::from_secs(5),
        write: Duration::from_secs(30),
        completion: Duration::from_secs(120),
        poll_start: Duration::from_millis(100),
        poll_steady: Duration::from_millis(300),
        poll_start_window: Duration::from_secs(2),
        snmp_attempts: snmp::Patience::FIRM.attempts,
        snmp_wait: snmp::Patience::FIRM.wait,
    };

    pub const fn snmp_patience(&self) -> snmp::Patience {
        snmp::Patience {
            attempts: self.snmp_attempts,
            wait: self.snmp_wait,
        }
    }
}

/// Confirmed outcome of a completed network QL2 print job.
#[derive(Debug, Clone, PartialEq)]
pub struct Ql2PrintOutcome {
    pub total_pages: usize,
    pub completed_pages: usize,
    pub final_status: Ql2Status,
    pub final_summary: Ql2StatusSummary,
}

pub(crate) fn socket_address(endpoint: &str) -> Result<SocketAddr> {
    let uri = reqwest::Url::parse(endpoint).context("设备地址格式错误")?;
    ensure!(uri.scheme() == "tcp", "设备地址需使用 tcp://IP:端口");
    ensure!(
        uri.username().is_empty() && uri.password().is_none(),
        "设备地址不支持账号密码"
    );
    ensure!(
        uri.path().is_empty() || uri.path() == "/",
        "设备地址不能包含路径"
    );
    ensure!(
        uri.query().is_none() && uri.fragment().is_none(),
        "设备地址不能包含查询参数"
    );
    let host = uri
        .host_str()
        .context("设备地址缺少主机")?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .context("设备地址须为 IP 地址")?;
    let port = uri.port().context("设备地址缺少端口")?;
    ensure!(port != 0, "端口号不能为 0");
    Ok(SocketAddr::new(host, port))
}

fn agent_of(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip(), snmp::PORT)
}

// --- TCP & SNMP status / media-chip queries ---

async fn connect_tcp(address: SocketAddr, limit: Duration) -> Result<TcpStream> {
    let endpoint = format!("tcp://{address}");
    timeout(limit, connect(&endpoint))
        .await
        .context("连接设备超时")?
}

async fn read_status_frame(stream: &mut TcpStream) -> Result<Ql2Status> {
    let mut frame = [0_u8; 32];
    stream
        .read_exact(&mut frame)
        .await
        .context("设备状态响应不完整")?;
    status::parse_status(&frame)
}

async fn request_tcp_status(stream: &mut TcpStream, limit: Duration) -> Result<Ql2Status> {
    timeout(limit, async {
        stream
            .write_all(&STATUS_REQUEST)
            .await
            .context("查询设备状态失败")?;
        let parsed = read_status_frame(stream).await?;
        ensure!(parsed.status_type == 0x00, "设备未返回状态信息");
        Ok(parsed)
    })
    .await
    .context("查询设备状态超时")?
}

async fn agent_status(agent: SocketAddr, patience: snmp::Patience) -> Result<Ql2Status> {
    match snmp::get(agent, &BROTHER_SNMP_STATUS_OID, patience).await? {
        snmp::Value::Bytes(block) => status::parse_status_slice(&block),
        snmp::Value::Integer(_) => bail!("读取设备状态失败"),
    }
}

/// Read-only status query for a networked QL2 printer.
/// Queries SNMP first without touching TCP 9100; falls back to one `ESC i S` on TCP if SNMP
/// does not respond. The caller must enforce its network allowlist and endpoint serialization.
pub async fn probe(endpoint: &str) -> Result<Ql2Status> {
    let address = socket_address(endpoint)?;
    probe_at(address, Some(agent_of(address)), Ql2LinkTimeouts::DEFAULT).await
}

/// Brief SNMP-only status query that never opens the TCP print port.
pub async fn probe_snmp_brief(endpoint: &str) -> Result<Ql2Status> {
    let address = socket_address(endpoint)?;
    agent_status(agent_of(address), snmp::Patience::BRIEF).await
}

/// Read-only SNMP media-chip query (`1.3.6.1.4.1.2435.3.3.9.1.8.1.50.1.2.1`) returning the
/// decoded 42-field v1 binary chip record without touching TCP 9100.
pub async fn probe_media_chip(endpoint: &str) -> Result<Ql2MediaChipV1> {
    let address = socket_address(endpoint)?;
    probe_media_chip_at(agent_of(address), Ql2LinkTimeouts::DEFAULT.snmp_patience()).await
}

/// Read-only SNMP media-chip query summarized against `model`'s catalog.
pub async fn probe_loaded_chip_media(
    endpoint: &str,
    model: &Ql2Model,
) -> Result<Ql2LoadedChipMedia> {
    let chip_data = probe_media_chip(endpoint).await?;
    Ok(chip_data.summarize(Some(model)))
}

/// Read-only status query that also reads the SNMP media chip whenever the SNMP status OID
/// answers, avoiding a second SNMP timeout on TCP-only links.
pub async fn probe_with_chip(
    endpoint: &str,
    model: &Ql2Model,
) -> Result<(Ql2Status, Option<Ql2LoadedChipMedia>)> {
    let address = socket_address(endpoint)?;
    probe_with_chip_at(
        address,
        Some(agent_of(address)),
        model,
        Ql2LinkTimeouts::DEFAULT,
    )
    .await
}

pub(crate) async fn probe_with_chip_at(
    address: SocketAddr,
    agent: Option<SocketAddr>,
    model: &Ql2Model,
    timeouts: Ql2LinkTimeouts,
) -> Result<(Ql2Status, Option<Ql2LoadedChipMedia>)> {
    if let Some(agent_addr) = agent
        && let Ok(parsed) = agent_status(agent_addr, timeouts.snmp_patience()).await
    {
        let chip = probe_media_chip_at(agent_addr, timeouts.snmp_patience())
            .await
            .ok()
            .map(|record| record.summarize(Some(model)));
        return Ok((parsed, chip));
    }
    let mut stream = connect_tcp(address, timeouts.connect).await?;
    let parsed = request_tcp_status(&mut stream, timeouts.status).await?;
    Ok((parsed, None))
}

pub(crate) async fn probe_media_chip_at(
    agent: SocketAddr,
    patience: snmp::Patience,
) -> Result<Ql2MediaChipV1> {
    let raw_bson = snmp_get_long_bytes(agent, &BROTHER_SNMP_MEDIA_CHIP_OID, patience).await?;
    chip::decode_bson_media_chip(&raw_bson)
}

pub(crate) async fn probe_at(
    address: SocketAddr,
    agent: Option<SocketAddr>,
    timeouts: Ql2LinkTimeouts,
) -> Result<Ql2Status> {
    if let Some(agent_addr) = agent
        && let Ok(parsed) = agent_status(agent_addr, timeouts.snmp_patience()).await
    {
        return Ok(parsed);
    }
    let mut stream = connect_tcp(address, timeouts.connect).await?;
    request_tcp_status(&mut stream, timeouts.status).await
}

/// Sends the QL2 cancel sequence (`661` zero invalidate bytes + `ESC i CAN` `1B 69 18`) to a
/// networked printer over TCP.
pub async fn cancel_job(endpoint: &str) -> Result<()> {
    let address = socket_address(endpoint)?;
    cancel_job_at(address, Ql2LinkTimeouts::DEFAULT).await
}

pub(crate) async fn cancel_job_at(address: SocketAddr, timeouts: Ql2LinkTimeouts) -> Result<()> {
    let mut stream = connect_tcp(address, timeouts.connect).await?;
    let payload = cancel_command();
    timeout(timeouts.write, async {
        stream
            .write_all(&payload)
            .await
            .context("发送取消指令失败")?;
        stream.flush().await.context("发送取消指令失败")
    })
    .await
    .context("发送取消指令超时")?
}

// --- Network Print Link ---

fn observed_update(status: &Ql2Status, media: Option<&Ql2Media>) -> Option<ObservedUpdate> {
    let summary = media.map_or_else(
        || status::summarize(status),
        |m| status::summarize_for_media(status, m),
    );
    let mut cap = serde_json::to_value(status).ok()?;
    cap["device_state"] = serde_json::to_value(&summary.device_state).ok()?;
    cap["loaded_media"] = serde_json::to_value(&summary.loaded_media).ok()?;
    Some(ObservedUpdate {
        status: summary.device_state.category,
        capabilities: cap,
    })
}

fn pre_start_error(
    message: impl Into<String>,
    busy: bool,
    status: Option<&Ql2Status>,
    media: Option<&Ql2Media>,
) -> anyhow::Error {
    anyhow::Error::new(
        PrintFailure::pre_start(message, busy)
            .with_observed(status.and_then(|s| observed_update(s, media))),
    )
}

fn same_media(expected: &Ql2Status, actual: &Ql2Status) -> Result<()> {
    let expected_kind = Ql2MediaKind::from_status_code(expected.media_type);
    let actual_kind = Ql2MediaKind::from_status_code(actual.media_type);
    ensure!(
        expected.series_code == actual.series_code
            && expected.model_code == actual.model_code
            && expected_kind.is_some()
            && expected_kind == actual_kind
            && expected.media_width_code == actual.media_width_code
            && expected.media_length_code == actual.media_length_code
            && expected.color_mode_code == actual.color_mode_code,
        "装载耗材已变化"
    );
    Ok(())
}

async fn verify_dynamic_chip_roll(
    link: &Ql2Link,
    model: &Ql2Model,
    media: &Ql2Media,
    initial: &Ql2Status,
) -> Result<()> {
    if !media.is_dynamic_chip() {
        return Ok(());
    }
    let Some(agent) = link.agent else {
        return Ok(());
    };
    let record = probe_media_chip_at(agent, link.timeouts.snmp_patience())
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, Some(initial), Some(media)))?;
    let summary = record.summarize(Some(model));
    let live = status::chip_media_for_status(initial, model, &summary)
        .map_err(|e| pre_start_error(e.to_string(), false, Some(initial), Some(media)))?;
    if !media.same_dynamic_geometry(&live) {
        return Err(pre_start_error(
            "装载耗材芯片与任务不符",
            false,
            Some(initial),
            Some(media),
        ));
    }
    Ok(())
}

async fn verify_two_color_roll(
    link: &Ql2Link,
    initial: &Ql2Status,
    media: &Ql2Media,
) -> Result<()> {
    if initial.color_mode_code != 0x00 && !initial.is_two_color_roll() {
        return Err(pre_start_error(
            "未装黑红卷",
            false,
            Some(initial),
            Some(media),
        ));
    }
    let chip_color = if let Some(agent) = link.agent {
        probe_media_chip_at(agent, link.timeouts.snmp_patience())
            .await
            .ok()
            .map(|c| c.color_structure())
    } else {
        None
    };
    if !status::is_confirmed_two_color_roll(initial, chip_color) {
        return Err(pre_start_error(
            "未装黑红卷",
            false,
            Some(initial),
            Some(media),
        ));
    }
    Ok(())
}

struct Ql2Link {
    stream: TcpStream,
    agent: Option<SocketAddr>,
    timeouts: Ql2LinkTimeouts,
}

impl Ql2Link {
    async fn open(
        address: SocketAddr,
        agent: Option<SocketAddr>,
        timeouts: Ql2LinkTimeouts,
    ) -> Result<Self> {
        let stream = connect_tcp(address, timeouts.connect).await?;
        let active_agent = match agent {
            Some(addr) if agent_status(addr, timeouts.snmp_patience()).await.is_ok() => Some(addr),
            _ => None,
        };
        Ok(Self {
            stream,
            agent: active_agent,
            timeouts,
        })
    }

    async fn initial_status(&mut self) -> Result<Ql2Status> {
        match self.agent {
            Some(addr) => agent_status(addr, self.timeouts.snmp_patience()).await,
            None => request_tcp_status(&mut self.stream, self.timeouts.status).await,
        }
    }

    async fn write_page(&mut self, bytes: &[u8]) -> Result<()> {
        timeout(self.timeouts.write, self.stream.write_all(bytes))
            .await
            .map_err(|_| anyhow::anyhow!("发送打印数据超时"))
            .and_then(|res| res.context("发送打印数据失败"))
    }

    async fn wait_page_completion(
        &mut self,
        model: &Ql2Model,
        progress: &mut Ql2PageProgress,
    ) -> std::result::Result<Ql2Status, (anyhow::Error, Option<Ql2Status>)> {
        match self.agent {
            Some(agent) => wait_snmp_completion(agent, model, progress, self.timeouts).await,
            None => wait_tcp_notifications(&mut self.stream, model, progress, self.timeouts).await,
        }
    }
}

async fn wait_tcp_notifications(
    stream: &mut TcpStream,
    model: &Ql2Model,
    progress: &mut Ql2PageProgress,
    timeouts: Ql2LinkTimeouts,
) -> std::result::Result<Ql2Status, (anyhow::Error, Option<Ql2Status>)> {
    timeout(timeouts.completion, async {
        for _ in 0..MAX_NOTIFICATION_FRAMES_PER_PAGE {
            let status = read_status_frame(stream).await.map_err(|e| (e, None))?;
            if status.series_code != model.series_code || status.model_code != model.model_code {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(status)));
            }
            match progress.observe_notification(&status) {
                Ql2PageEvent::PageCompleted => return Ok(status),
                Ql2PageEvent::InProgress
                | Ql2PageEvent::CoolingStarted
                | Ql2PageEvent::CoolingFinished
                | Ql2PageEvent::WaitingForUserAction => {}
                Ql2PageEvent::Fault(state) => {
                    return Err((anyhow::anyhow!("{}", state.short_error()), Some(status)));
                }
            }
        }
        Err((anyhow::anyhow!("未收到打印完成确认"), None))
    })
    .await
    .map_err(|_| (anyhow::anyhow!("等待打印完成超时"), None))?
}

async fn wait_snmp_completion(
    agent: SocketAddr,
    model: &Ql2Model,
    progress: &mut Ql2PageProgress,
    timeouts: Ql2LinkTimeouts,
) -> std::result::Result<Ql2Status, (anyhow::Error, Option<Ql2Status>)> {
    let started = Instant::now();
    timeout(timeouts.completion, async {
        loop {
            let status = agent_status(agent, timeouts.snmp_patience())
                .await
                .map_err(|e| (e, None))?;
            if status.series_code != model.series_code || status.model_code != model.model_code {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(status)));
            }
            match progress.observe_polled(&status) {
                Ql2PageEvent::PageCompleted => return Ok(status),
                Ql2PageEvent::InProgress
                | Ql2PageEvent::CoolingStarted
                | Ql2PageEvent::CoolingFinished
                | Ql2PageEvent::WaitingForUserAction => {}
                Ql2PageEvent::Fault(state) => {
                    return Err((anyhow::anyhow!("{}", state.short_error()), Some(status)));
                }
            }
            let quick =
                !progress.phase_printing_seen && started.elapsed() < timeouts.poll_start_window;
            sleep(if quick {
                timeouts.poll_start
            } else {
                timeouts.poll_steady
            })
            .await;
        }
    })
    .await
    .map_err(|_| (anyhow::anyhow!("等待打印完成超时"), None))?
}

/// Prints a single- or multi-page job to a networked QL2 printer on one TCP connection with no
/// automatic retry. Callers own endpoint serialization and network allowlist validation.
pub async fn print_job(
    endpoint: &str,
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
) -> Result<Ql2PrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    print_job_at(
        Ql2NetTarget {
            address,
            agent: Some(agent_of(address)),
            timeouts: Ql2LinkTimeouts::DEFAULT,
        },
        model,
        payloads,
        media,
        options,
        None,
    )
    .await
}

/// Prints a job while requiring the live device media to match a frozen pre-flight `expected`
/// status before writing any print bytes.
pub async fn print_job_with_expected_media(
    endpoint: &str,
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    expected: &Ql2Status,
) -> Result<Ql2PrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    print_job_at(
        Ql2NetTarget {
            address,
            agent: Some(agent_of(address)),
            timeouts: Ql2LinkTimeouts::DEFAULT,
        },
        model,
        payloads,
        media,
        options,
        Some(expected),
    )
    .await
}

/// Prints a job with automatic raster compression selection (`Mode9` for monochrome when live
/// status byte 15 bit 0 is set, `Tiff` otherwise and always for two-color), verifying that the
/// live loaded media matches `expected` before writing any print bytes.
pub async fn print_job_auto_with_expected_media(
    endpoint: &str,
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    expected: &Ql2Status,
) -> Result<Ql2PrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    print_job_auto_at(
        Ql2NetTarget {
            address,
            agent: Some(agent_of(address)),
            timeouts: Ql2LinkTimeouts::DEFAULT,
        },
        model,
        payloads,
        media,
        options,
        Some(expected),
    )
    .await
}

async fn verify_preflight_ready(
    link: &Ql2Link,
    model: &Ql2Model,
    media: &Ql2Media,
    initial: &Ql2Status,
    baseline: &Ql2Status,
    two_color: bool,
    require_mode9: bool,
) -> Result<()> {
    if let Err(err) = status::check_ready_for(initial, model, media) {
        let eval = status::evaluate_for_media(initial, media);
        return Err(pre_start_error(
            err.to_string(),
            eval.recoverable_busy,
            Some(initial),
            Some(media),
        ));
    }
    if require_mode9 && !initial.supports_mode9() {
        return Err(pre_start_error(
            "设备不支持当前压缩模式",
            false,
            Some(initial),
            Some(media),
        ));
    }
    if two_color {
        verify_two_color_roll(link, initial, media).await?;
    }
    verify_dynamic_chip_roll(link, model, media, initial).await?;
    if let Err(err) = same_media(baseline, initial) {
        let eval = status::evaluate_for_media(initial, media);
        return Err(pre_start_error(
            err.to_string(),
            eval.recoverable_busy,
            Some(initial),
            Some(media),
        ));
    }
    Ok(())
}

pub(crate) async fn print_job_auto_at(
    target: Ql2NetTarget,
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    expected: Option<&Ql2Status>,
) -> Result<Ql2PrintOutcome> {
    if !model.is_networked() {
        return Err(pre_start_error("该机型不支持网络连接", false, None, None));
    }
    if payloads.is_empty() {
        return Err(pre_start_error("缺少打印内容", false, None, None));
    }
    let mut base_options = options.clone();
    base_options.compression = Ql2Compression::Tiff;
    let mut job = encode_job(model, payloads, media, &base_options)
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;

    let mut link = Ql2Link::open(target.address, target.agent, target.timeouts)
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    let initial = link
        .initial_status()
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    let baseline = expected.unwrap_or(&initial);
    verify_preflight_ready(
        &link,
        model,
        media,
        &initial,
        baseline,
        base_options.two_color,
        false,
    )
    .await?;
    if !base_options.two_color && initial.supports_mode9() {
        base_options.compression = Ql2Compression::Mode9;
        base_options.auto_status_notify = link.agent.is_none();
        job = encode_job(model, payloads, media, &base_options)
            .map_err(|e| pre_start_error(e.to_string(), false, Some(&initial), Some(media)))?;
    } else {
        job.set_auto_status_notify(model, link.agent.is_none());
    }
    send_job(&mut link, model, media, job, baseline).await
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Ql2NetTarget {
    pub address: SocketAddr,
    pub agent: Option<SocketAddr>,
    pub timeouts: Ql2LinkTimeouts,
}

pub(crate) async fn print_job_at(
    target: Ql2NetTarget,
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    expected: Option<&Ql2Status>,
) -> Result<Ql2PrintOutcome> {
    if !model.is_networked() {
        return Err(pre_start_error("该机型不支持网络连接", false, None, None));
    }
    if payloads.is_empty() {
        return Err(pre_start_error("缺少打印内容", false, None, None));
    }
    // Validate and encode all pages before touching any socket.
    let mut job = encode_job(model, payloads, media, options)
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;

    let mut link = Ql2Link::open(target.address, target.agent, target.timeouts)
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;

    // One-way SNMP LAN disables TCP auto notifications (`ESC i ! 01`);
    // two-way TCP enables them (`ESC i ! 00`) so completion frames arrive.
    job.set_auto_status_notify(model, link.agent.is_none());

    let initial = link
        .initial_status()
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, None, None))?;
    let baseline = expected.unwrap_or(&initial);
    verify_preflight_ready(
        &link,
        model,
        media,
        &initial,
        baseline,
        options.two_color,
        options.compression == Ql2Compression::Mode9,
    )
    .await?;
    send_job(&mut link, model, media, job, baseline).await
}

async fn send_job(
    link: &mut Ql2Link,
    model: &Ql2Model,
    media: &Ql2Media,
    job: Ql2EncodedJob,
    baseline: &Ql2Status,
) -> Result<Ql2PrintOutcome> {
    let total = job.pages.len();
    let mut progress = Ql2PageProgress::new(total);
    let mut last_status = baseline.clone();
    for (index, page_bytes) in job.pages.into_iter().enumerate() {
        let page = index + 1;
        progress.begin_page(page);
        if let Err(err) = link.write_page(&page_bytes).await {
            return Err(anyhow::Error::new(
                PrintFailure::uncertain(
                    format!("第 {page}/{total} 张，{err}"),
                    progress.completed_pages,
                    total,
                )
                .with_transmitted(page),
            ));
        }
        let completed = match link.wait_page_completion(model, &mut progress).await {
            Ok(status) => status,
            Err((err, observed)) => {
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(
                        format!("第 {page}/{total} 张，{err}"),
                        progress.completed_pages,
                        total,
                    )
                    .with_transmitted(page)
                    .with_observed(
                        observed
                            .as_ref()
                            .and_then(|s| observed_update(s, Some(media))),
                    ),
                ));
            }
        };
        if let Err(err) = same_media(baseline, &completed) {
            let label = if completed.media_type == 0x00 {
                "未装标签卷".to_owned()
            } else {
                err.to_string()
            };
            return Err(anyhow::Error::new(
                PrintFailure::uncertain(
                    format!("第 {page}/{total} 张，{label}"),
                    progress.completed_pages.saturating_sub(1),
                    total,
                )
                .with_transmitted(page)
                .with_observed(observed_update(&completed, Some(media))),
            ));
        }
        last_status = completed;
    }
    let final_summary = status::summarize_for_media(&last_status, media);
    Ok(Ql2PrintOutcome {
        total_pages: total,
        completed_pages: progress.completed_pages,
        final_status: last_status,
        final_summary,
    })
}
