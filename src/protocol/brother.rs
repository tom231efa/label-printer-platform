//! Raster transport of the networked P-touch models in the model table.
//! A successful socket write is never a successful print result.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, sleep, timeout},
};

const STATUS_REQUEST: [u8; 3] = [0x1b, 0x69, 0x53];
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(120);
/// The status block as an SNMP object. A networked PT-P900 series printer does not answer `ESC i S` on its raw TCP port (the
/// Raster Reference describes the network flow, 5.6, as one-way); its agent returns the same 32 bytes
/// here in any command mode. Observed on the device.
const STATUS_OBJECT: [u32; 14] = [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0];
const POLL_START: Duration = Duration::from_millis(100);
const POLL_STEADY: Duration = Duration::from_millis(300);
const POLL_START_WINDOW: Duration = Duration::from_secs(2);

#[path = "brother_codec_cube.rs"]
pub mod codec_cube;
#[path = "brother_codec_d410.rs"]
pub mod codec_d410;
#[path = "brother_codec_d450.rs"]
pub mod codec_d450;
#[path = "brother_codec_e3e5.rs"]
pub mod codec_e3e5;
#[path = "brother_codec_e550.rs"]
pub mod codec_e550;
#[path = "brother_codec_h500.rs"]
pub mod codec_h500;
#[path = "brother_codec_p710bt.rs"]
pub mod codec_p710bt;
#[path = "brother_codec_p910bt.rs"]
pub mod codec_p910bt;
#[path = "brother_codec_pt9800.rs"]
pub mod codec_pt9800;
#[path = "brother_dispatch.rs"]
mod dispatch;
#[path = "brother_encoding.rs"]
mod encoding;
#[path = "brother_media.rs"]
pub mod media;
#[path = "brother_options.rs"]
pub mod options;
#[path = "brother_packbits.rs"]
pub mod packbits;
#[path = "brother_status.rs"]
pub mod status;
use super::{
    device_state::{ObservedUpdate, PrintFailure},
    snmp,
};
pub use dispatch::{encode_job, plan_job};
pub(crate) use dispatch::{encode_job_with_options, plan_job_inner};
pub use encoding::{EncodedJob, PlannedJob};
use options::PrintOptions;

fn default_series_code() -> u8 {
    0x30
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrotherStatus {
    /// Byte 3 of the 32-byte status block (`0x30` for P-touch PT series, `0x41` for PT-N25BT).
    #[serde(default = "default_series_code")]
    pub series_code: u8,
    pub model_code: u8,
    pub media_width_mm: u8,
    pub media_type: u8,
    pub error_1: u8,
    pub error_2: u8,
    pub state_type: u8,
    pub phase_type: u8,
    pub extended_error: u8,
    pub country_code: u8,
    pub battery_level: u8,
    /// Status byte 10 is a media code; heat-shrink physical width is different.
    pub media_width_code: u8,
    pub media_length_mm: u8,
    /// Various-mode flags, NOT ESC/P/Raster/P-touch Template command mode.
    pub mode: u8,
    pub phase_number: u16,
    pub notification_number: u8,
    pub tape_color: u8,
    pub text_color: u8,
    pub raw_status_hex: String,
}

fn socket_address(endpoint: &str) -> Result<SocketAddr> {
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

/// Pure decoder for a 32-byte Brother P-touch (`series_code = 0x30` or `0x41`) raster status block.
/// Accepts all documented country codes (byte 5, e.g. `30h`/`32h`/`33h`/`39h`).
pub fn parse_status(frame: &[u8; 32]) -> Result<BrotherStatus> {
    ensure!(
        frame[..3] == [0x80, 0x20, 0x42] && matches!(frame[3], 0x30 | 0x41),
        "设备状态数据无效"
    );
    ensure!(frame[23] == 0, "不支持该设备状态格式");
    Ok(BrotherStatus {
        series_code: frame[3],
        model_code: frame[4],
        media_width_mm: frame[10],
        media_type: frame[11],
        error_1: frame[8],
        error_2: frame[9],
        state_type: frame[18],
        phase_type: frame[19],
        extended_error: frame[7],
        country_code: frame[5],
        battery_level: frame[6],
        media_width_code: frame[10],
        media_length_mm: frame[17],
        mode: frame[15],
        phase_number: u16::from_be_bytes([frame[20], frame[21]]),
        notification_number: frame[22],
        tape_color: frame[24],
        text_color: frame[25],
        raw_status_hex: frame.iter().map(|byte| format!("{byte:02X}")).collect(),
    })
}

/// Pure slice wrapper around `parse_status` for local-agent USB / Bluetooth transports.
pub fn parse_status_slice(data: &[u8]) -> Result<BrotherStatus> {
    let frame: &[u8; 32] = data.try_into().ok().context("设备状态数据长度无效")?;
    parse_status(frame)
}

async fn read_status(stream: &mut TcpStream) -> Result<([u8; 32], BrotherStatus)> {
    let mut frame = [0; 32];
    stream
        .read_exact(&mut frame)
        .await
        .context("设备状态响应不完整")?;
    let status = parse_status(&frame)?;
    Ok((frame, status))
}

async fn request_status(stream: &mut TcpStream) -> Result<([u8; 32], BrotherStatus)> {
    timeout(STATUS_TIMEOUT, async {
        stream
            .write_all(&STATUS_REQUEST)
            .await
            .context("查询设备状态失败")?;
        let result = read_status(stream).await?;
        ensure!(result.1.state_type == 0, "设备未返回状态信息");
        Ok(result)
    })
    .await
    .context("查询设备状态超时")?
}

/// Read-only status. The SNMP agent is asked first: over the LAN the print port never answers a
/// status request, while the agent returns the block in any command mode. A printer without an agent
/// is asked on its print port. The caller must validate its configured network allowlist first.
pub async fn probe(endpoint: &str) -> Result<BrotherStatus> {
    let address = socket_address(endpoint)?;
    probe_at(address, agent_of(address)).await
}

/// Read-only SNMP-only status query with brief patience (never opens the TCP print port).
/// Used to enrich Template-mode web observations without risking a stalled TCP status request.
pub async fn probe_snmp_brief(endpoint: &str) -> Result<BrotherStatus> {
    let address = socket_address(endpoint)?;
    probe_snmp_at(agent_of(address), snmp::Patience::BRIEF).await
}

pub(crate) async fn probe_snmp_at(
    agent: SocketAddr,
    patience: snmp::Patience,
) -> Result<BrotherStatus> {
    let frame = agent_status_with(agent, patience).await?;
    parse_status(&frame)
}

async fn probe_at(address: SocketAddr, agent: SocketAddr) -> Result<BrotherStatus> {
    if let Ok(frame) = agent_status(agent).await {
        return parse_status(&frame);
    }
    let mut stream = timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
        .await
        .context("连接设备超时")?
        .context("无法连接设备")?;
    Ok(request_status(&mut stream).await?.1)
}

/// Legacy one-page/default-options entry point.
pub fn encode_png(payload: &[u8], tape_width_mm: u8) -> Result<Vec<u8>> {
    encode_png_page(payload, tape_width_mm, true)
}

fn encode_png_page(payload: &[u8], tape_width_mm: u8, initialize: bool) -> Result<Vec<u8>> {
    Ok(encoding::encode_job_inner(
        &[payload],
        tape_width_mm,
        &PrintOptions::default(),
        initialize,
        false,
    )?
    .pages
    .remove(0))
}

#[cfg(test)]
fn ready_for_native_print(frame: &[u8; 32], status: &BrotherStatus, width: u8) -> Result<()> {
    ready_with_options(frame, status, width, &PrintOptions::default())
}

fn ready_with_options(
    _frame: &[u8; 32],
    status: &BrotherStatus,
    width: u8,
    options: &PrintOptions,
) -> Result<()> {
    status::check_ready(status)?;
    options.validate_for_status(status, width)?;
    Ok(())
}

fn observed_update(status: &BrotherStatus) -> Option<ObservedUpdate> {
    let eval = status::evaluate(status);
    let mut cap = serde_json::to_value(status).ok()?;
    cap["device_state"] = serde_json::to_value(&eval).ok()?;
    Some(ObservedUpdate {
        status: eval.category,
        capabilities: cap,
    })
}

fn pre_start_from_status(status: &BrotherStatus, error: anyhow::Error) -> anyhow::Error {
    let eval = status::evaluate(status);
    anyhow::Error::new(
        PrintFailure::pre_start(error.to_string(), eval.recoverable_busy)
            .with_observed(observed_update(status)),
    )
}

async fn wait_for_completion(
    stream: &mut TcpStream,
    series: u8,
    model: u8,
    width: u8,
    limit: Duration,
) -> std::result::Result<BrotherStatus, (anyhow::Error, Option<BrotherStatus>)> {
    timeout(limit, async {
        for _ in 0..1024 {
            let (_frame, status) = read_status(stream).await.map_err(|e| (e, None))?;
            if status.series_code != series || status.model_code != model {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(status)));
            }
            if let Err(err) = status::check_mid_print(&status) {
                return Err((err, Some(status)));
            }
            match status.state_type {
                0x01 => {
                    if status.media_width_mm != width {
                        return Err((anyhow::anyhow!("打印期间带宽变化"), Some(status)));
                    }
                    return Ok(status);
                }
                0x05 | 0x06 => {} // Notifications (e.g. cooling) and phase changes are not completion.
                _ => {
                    eprintln!(
                        "brother unexpected state_type during print completion: 0x{:02X}",
                        status.state_type
                    );
                    return Err((anyhow::anyhow!("未知状态"), Some(status)));
                }
            }
        }
        Err((anyhow::anyhow!("未收到打印完成确认"), None))
    })
    .await
    .map_err(|_| (anyhow::anyhow!("等待打印完成超时，请现场核对输出"), None))?
}

/// One status block from the printer's SNMP agent.
async fn agent_status(agent: SocketAddr) -> Result<[u8; 32]> {
    agent_status_with(agent, snmp::Patience::FIRM).await
}

async fn agent_status_with(agent: SocketAddr, patience: snmp::Patience) -> Result<[u8; 32]> {
    match snmp::get(agent, &STATUS_OBJECT, patience).await? {
        snmp::Value::Bytes(block) => block.try_into().ok().context("读取设备状态失败"),
        snmp::Value::Integer(_) => bail!("读取设备状态失败"),
    }
}

/// Completion where status is polled: the block must show the page being processed and then the idle,
/// error-free state again. Polls that never show activity end as an uncertain result, never as success.
async fn polled_completion(
    agent: SocketAddr,
    series: u8,
    model: u8,
    width: u8,
    limit: Duration,
) -> std::result::Result<BrotherStatus, (anyhow::Error, Option<BrotherStatus>)> {
    let started = Instant::now();
    timeout(limit, async {
        let mut active = false;
        loop {
            let frame = agent_status(agent).await.map_err(|e| (e, None))?;
            let status = parse_status(&frame).map_err(|e| (e, None))?;
            if status.series_code != series || status.model_code != model {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(status)));
            }
            if let Err(err) = status::check_mid_print(&status) {
                return Err((err, Some(status)));
            }
            let cooling = status.notification_number == 0x03;
            if status.phase_type != 0 || status.phase_number != 0 || cooling {
                active = true;
            } else if active {
                if status.media_width_mm != width {
                    return Err((anyhow::anyhow!("打印期间带宽变化"), Some(status)));
                }
                return Ok(status);
            }
            let quick = !active && started.elapsed() < POLL_START_WINDOW;
            sleep(if quick { POLL_START } else { POLL_STEADY }).await;
        }
    })
    .await
    .map_err(|_| (anyhow::anyhow!("等待打印完成超时，请现场核对输出"), None))?
}

/// The print connection of one job together with its status channel. Over the LAN the printer sends no
/// status on the print connection and reports by SNMP; a peer without an SNMP agent is asked on the
/// connection itself, as the raster flow describes for a two-way link.
struct Link {
    stream: TcpStream,
    agent: Option<SocketAddr>,
}

impl Link {
    async fn open(address: SocketAddr, agent: SocketAddr) -> Result<Self> {
        let stream = timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
            .await
            .context("连接设备超时")?
            .context("无法连接设备")?;
        let agent = agent_status(agent).await.is_ok().then_some(agent);
        Ok(Self { stream, agent })
    }
    async fn status(&mut self) -> Result<([u8; 32], BrotherStatus)> {
        match self.agent {
            Some(agent) => {
                let frame = agent_status(agent).await?;
                Ok((frame, parse_status(&frame)?))
            }
            None => request_status(&mut self.stream).await,
        }
    }
    /// Waits for one page of the model whose status started the job.
    async fn completion(
        &mut self,
        series: u8,
        model: u8,
        width: u8,
    ) -> std::result::Result<BrotherStatus, (anyhow::Error, Option<BrotherStatus>)> {
        match self.agent {
            Some(agent) => polled_completion(agent, series, model, width, COMPLETION_TIMEOUT).await,
            None => {
                wait_for_completion(&mut self.stream, series, model, width, COMPLETION_TIMEOUT)
                    .await
            }
        }
    }
    async fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.stream.write_all(bytes).await
    }
}

fn agent_of(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip(), snmp::PORT)
}

/// Submit on one TCP connection and wait for the device's explicit completion notification.
/// The caller must serialize jobs AND probes per endpoint and apply its network allowlist.
/// Any error after writing starts has an uncertain physical outcome; never auto-retry.
pub async fn print(endpoint: &str, payload: &[u8], tape_width_mm: u8) -> Result<()> {
    print_job(
        endpoint,
        &[payload],
        tape_width_mm,
        &PrintOptions::default(),
    )
    .await
}

/// One TCP connection/initialization for all physical pages, with no retry.
/// Callers own endpoint serialization, network policy, and durable job state.
pub async fn print_job(
    endpoint: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<()> {
    print_job_inner(endpoint, pages, tape_width_mm, options, None).await
}

/// Compare against the caller's frozen preview media, on the actual printing
/// socket after encoding and before writing any initialization or page bytes.
pub async fn print_job_with_expected_media(
    endpoint: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    expected: &BrotherStatus,
) -> Result<()> {
    print_job_inner(endpoint, pages, tape_width_mm, options, Some(expected)).await
}

async fn print_job_inner(
    endpoint: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    expected: Option<&BrotherStatus>,
) -> Result<()> {
    let job = encode_job(pages, tape_width_mm, options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let address = socket_address(endpoint)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let mut link = Link::open(address, agent_of(address))
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let (frame, status) = link
        .status()
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if let Err(err) = ready_with_options(&frame, &status, tape_width_mm, options) {
        return Err(pre_start_from_status(&status, err));
    }
    let baseline = expected.unwrap_or(&status);
    if let Err(err) = same_media(baseline, &status) {
        return Err(pre_start_from_status(&status, err));
    }
    send_job(&mut link, job, tape_width_mm, options, baseline).await
}

fn same_media(expected: &BrotherStatus, actual: &BrotherStatus) -> Result<()> {
    ensure!(
        expected.series_code == actual.series_code
            && expected.model_code == actual.model_code
            && expected.media_type == actual.media_type
            && expected.media_width_code == actual.media_width_code
            && expected.media_length_mm == actual.media_length_mm
            && expected.tape_color == actual.tape_color
            && expected.text_color == actual.text_color,
        "装载耗材已变化，已取消发送"
    );
    Ok(())
}

async fn send_job(
    link: &mut Link,
    job: EncodedJob,
    width: u8,
    options: &PrintOptions,
    baseline: &BrotherStatus,
) -> Result<()> {
    let count = job.pages.len();
    for (index, bytes) in job.pages.into_iter().enumerate() {
        let page = index + 1;
        let write_result = timeout(WRITE_TIMEOUT, link.write(&bytes))
            .await
            .map_err(|_| anyhow::anyhow!("发送打印数据超时"))
            .and_then(|res| res.context("发送打印数据失败"));
        if let Err(err) = write_result {
            return Err(anyhow::Error::new(
                PrintFailure::uncertain(format!("第 {page}/{count} 张，{err}"), index, count)
                    .with_transmitted(page),
            ));
        }
        // Byte 10 of the starting status, not the job width: a dual-bay printer reports its
        // tape slot there while it prints a tube.
        let completed = match link
            .completion(
                baseline.series_code,
                baseline.model_code,
                baseline.media_width_mm,
            )
            .await
        {
            Ok(status) => status,
            Err((err, observed)) => {
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(format!("第 {page}/{count} 张，{err}"), index, count)
                        .with_transmitted(page)
                        .with_observed(observed.as_ref().and_then(observed_update)),
                ));
            }
        };
        if let Err(err) = same_media(baseline, &completed) {
            let label = if completed.media_type == 0 {
                "未装标签带".to_owned()
            } else {
                err.to_string()
            };
            return Err(anyhow::Error::new(
                PrintFailure::uncertain(format!("第 {page}/{count} 张，{label}"), index, count)
                    .with_transmitted(page)
                    .with_observed(observed_update(&completed)),
            ));
        }
        if let Err(err) = options.validate_for_status(&completed, width) {
            return Err(anyhow::Error::new(
                PrintFailure::uncertain(format!("第 {page}/{count} 张，{err}"), index, count)
                    .with_transmitted(page)
                    .with_observed(observed_update(&completed)),
            ));
        }
    }
    Ok(())
}

/// Only for an explicit print job after the caller freshly confirms the configured model,
/// READY and P-touch Template via its web page. A probe MUST NOT call this.
/// Uses the documented dynamic mode command, never ESC @. On any uncertainty
/// it neither retries nor blindly restores the mode. The caller must re-read
/// the web Emulation field after success before claiming mode restoration.
pub async fn print_from_template(endpoint: &str, payload: &[u8], tape_width_mm: u8) -> Result<()> {
    print_job_from_template(
        endpoint,
        &[payload],
        tape_width_mm,
        &PrintOptions::default(),
    )
    .await
}

/// Template transition variant of print_job. All PNGs/options are validated
/// before switching; restoration is requested only after ALL page completions.
pub async fn print_job_from_template(
    endpoint: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<()> {
    print_job_from_template_inner(endpoint, pages, tape_width_mm, options, None).await
}

/// Template transition variant with frozen SNMP media verification before mode switching.
pub async fn print_job_from_template_with_expected_media(
    endpoint: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    expected: &BrotherStatus,
) -> Result<()> {
    print_job_from_template_inner(endpoint, pages, tape_width_mm, options, Some(expected)).await
}

async fn print_job_from_template_inner(
    endpoint: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    expected: Option<&BrotherStatus>,
) -> Result<()> {
    // Validate and rasterize before any I/O or mode mutation.
    let job = dispatch::encode_template_job(pages, tape_width_mm, options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let address = socket_address(endpoint)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    print_template_at(
        address,
        agent_of(address),
        job,
        tape_width_mm,
        options,
        expected,
    )
    .await
}

async fn print_template_at(
    address: SocketAddr,
    agent: SocketAddr,
    job: EncodedJob,
    tape_width_mm: u8,
    options: &PrintOptions,
    expected: Option<&BrotherStatus>,
) -> Result<()> {
    let mut link = Link::open(address, agent)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    // SNMP answers in any command mode, so the loaded tape is checked before the mode is touched.
    // A status request on the print connection is only answered once the printer is in raster mode.
    let checked = if link.agent.is_some() {
        let (frame, status) = link
            .status()
            .await
            .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
        if let Err(err) = ready_with_options(&frame, &status, tape_width_mm, options) {
            return Err(pre_start_from_status(&status, err));
        }
        if let Some(expected) = expected
            && let Err(err) = same_media(expected, &status)
        {
            return Err(pre_start_from_status(&status, err));
        }
        Some(status)
    } else {
        None
    };
    let total = job.pages.len();
    let result = async {
        timeout(WRITE_TIMEOUT, link.write(&[0x1b, 0x69, 0x61, 0x01]))
            .await
            .context("切换打印模式超时")??;
        let status = match checked {
            Some(status) => status,
            None => {
                let (frame, status) = link.status().await?;
                ready_with_options(&frame, &status, tape_width_mm, options)?;
                if let Some(expected) = expected {
                    same_media(expected, &status)?;
                }
                status
            }
        };
        send_job(&mut link, job, tape_width_mm, options, &status).await?;
        timeout(WRITE_TIMEOUT, link.write(&[0x1b, 0x69, 0x61, 0x03]))
            .await
            .map_err(|_| {
                anyhow::Error::new(
                    PrintFailure::uncertain("恢复设备模式超时", total, total)
                        .with_transmitted(total),
                )
            })?
            .map_err(|_| {
                anyhow::Error::new(
                    PrintFailure::uncertain("恢复设备模式失败", total, total)
                        .with_transmitted(total),
                )
            })?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    result.context("打印模式切换未完成，请现场检查设备和输出")
}

#[cfg(test)]
#[path = "brother_link_tests.rs"]
mod link_tests;
#[cfg(test)]
#[path = "brother_options_tests.rs"]
mod options_tests;
#[cfg(test)]
#[path = "brother_series_tests.rs"]
mod series_tests;
#[cfg(test)]
#[path = "brother_special_media_tests.rs"]
mod special_media_tests;
#[cfg(test)]
#[path = "brother_tests.rs"]
mod tests;
