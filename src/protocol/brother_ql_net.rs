//! Network transport (wired LAN / Wi-Fi) for networked Brother QL (`ql-g`) printers:
//! `QL-810W`, `QL-820NWB`, `QL-1110NWB`, and `QL-1115NWB`.
//!
//! # Network Protocol Flow
//! - **One-way TCP 9100 + SNMP UDP 161** (standard Brother LAN / Wi-Fi behavior, Raster Command
//!   Reference §5.9 and Brother SNMP OID `1.3.6.1.4.1.2435.3.3.9.1.6.1.0`):
//!   - Read-only `probe` queries the SNMP agent directly without opening TCP 9100.
//!   - `print_job` checks device readiness and loaded DK media via SNMP before writing a single
//!     byte, sends `ESC i ! 01` (do not notify) on the print stream, writes one page at a time,
//!     and polls SNMP until active printing/cooling is observed followed by an error-free idle
//!     state.
//! - **Two-way TCP fallback** (when no SNMP agent responds on UDP 161):
//!   - `probe` connects over TCP, sends `ESC i S` (`1B 69 53`) once, and decodes the 32-byte reply.
//!   - `print_job` sends `ESC i S` once before transmitting page 1 to verify readiness and media,
//!     enables `ESC i ! 00` (Notify), sends each page, and reads the automatic 32-byte status
//!     notifications (`PhaseChange(Printing)` -> `[CoolingStarted/Finished]*` ->
//!     `PrintingCompleted` -> `PhaseChange(WaitingToReceive)`).
//! - **Strict rule**: `ESC i S` is **never** sent after print data transmission begins, per
//!   QL-800 v1.01 pp.4, 22 and QL-1100 v1.00 pp.4, 22.
//! - **Failure semantics**: any failure before the first print byte is written yields
//!   `PrintFailure::PreStart`; any error, missing completion notification, or timeout after writing
//!   begins yields `PrintFailure::Uncertain` with exact `confirmed_pages` and is never auto-retried.
//!
//! # USB and Bluetooth Transport Differences (Not Implemented Here)
//! Local-agent transports for USB and Bluetooth Classic will reuse `models`, `media`, `encoding`,
//! and `status` directly with the following flow differences:
//! - **USB (Printer Class `0x07`, VID `0x04F9`, EP1 Bulk-IN 64B / EP2 Bulk-OUT 64B)**:
//!   - `QL-800` / `QL-810W` / `QL-820NWB` may enumerate as USB Mass Storage (Editor Lite) with a
//!     root `ptlite.prn` file; the local agent switches it to Printer Class before opening Bulk I/O.
//!   - Sending uncompressed raster over USB triggers **concurrent printing** (QL-600 v1.02 pp.4,
//!     34–37; QL-800 v1.01 pp.4, 36–39; QL-1100 v1.00 pp.4, 37–40): the printer begins feeding and
//!     printing before `0x0C`/`0x1A` arrives, and emits `PhaseChange(Printing)` while raster lines
//!     are still being written. On `QL-810W` / `QL-820NWB` / `QL-11xx`, using TIFF compression
//!     (`M 02`) avoids concurrent-print write/read interleaving; on `QL-600` and `QL-800`,
//!     compression is unsupported so the agent must read Bulk-IN notifications (including `0`-byte
//!     reads during cooling NAK periods per §5.4) and check whether `PhaseChange(Printing)` was
//!     received before an error to know which page failed (§5.2 vs §5.3).
//!   - Always send `ESC i ! 00` on `QL-8xx` / `QL-11xx` (omit on `QL-600`), never send `ESC i S`
//!     during printing, and consume the 3-frame completion sequence (`0x06 Printing` ->
//!     `0x01 Completed` -> `0x06 Waiting`).
//! - **Bluetooth Classic SPP (`QL-820NWB`, `QL-1110NWB`, `QL-1115NWB` only; no BLE on `ql-g`)**:
//!   - Connects via RFCOMM SDP UUID `00001101-0000-1000-8000-00805F9B34FB`.
//!   - Follows the same bidirectional 3-frame automatic notification flow as serial/USB (§5.6–§5.8),
//!     with `ESC i ! 00` and `M 02` TIFF compression strongly recommended for throughput.
use super::{
    encoding::{QlEncodedJob, QlPrintOptions, encode_job},
    media::{QlMedia, QlMediaKind},
    models::{BROTHER_SNMP_STATUS_OID, QlModel},
    status::{self, QlPageEvent, QlPageProgress, QlStatus, QlStatusSummary},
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

/// Timeouts governing network probe and print operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QlLinkTimeouts {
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

impl QlLinkTimeouts {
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

/// Confirmed outcome of a completed network QL print job.
#[derive(Debug, Clone, PartialEq)]
pub struct QlPrintOutcome {
    pub total_pages: usize,
    pub completed_pages: usize,
    pub final_status: QlStatus,
    pub final_summary: QlStatusSummary,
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

async fn connect_tcp(address: SocketAddr, limit: Duration) -> Result<TcpStream> {
    let endpoint = format!("tcp://{address}");
    timeout(limit, connect(&endpoint))
        .await
        .context("连接设备超时")?
}

async fn read_status_frame(stream: &mut TcpStream) -> Result<QlStatus> {
    let mut frame = [0_u8; 32];
    stream
        .read_exact(&mut frame)
        .await
        .context("设备状态响应不完整")?;
    status::parse_status(&frame)
}

async fn request_tcp_status(stream: &mut TcpStream, limit: Duration) -> Result<QlStatus> {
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

async fn agent_status(agent: SocketAddr, patience: snmp::Patience) -> Result<QlStatus> {
    match snmp::get(agent, &BROTHER_SNMP_STATUS_OID, patience).await? {
        snmp::Value::Bytes(block) => status::parse_status_slice(&block),
        snmp::Value::Integer(_) => bail!("读取设备状态失败"),
    }
}

/// Read-only status query for a networked QL printer.
/// Queries SNMP first without touching TCP 9100; falls back to one `ESC i S` on TCP if SNMP does
/// not respond. The caller must enforce its network allowlist and endpoint serialization first.
pub async fn probe(endpoint: &str) -> Result<QlStatus> {
    let address = socket_address(endpoint)?;
    probe_at(address, Some(agent_of(address)), QlLinkTimeouts::DEFAULT).await
}

/// Brief SNMP-only status query that never opens the TCP print port.
pub async fn probe_snmp_brief(endpoint: &str) -> Result<QlStatus> {
    let address = socket_address(endpoint)?;
    agent_status(agent_of(address), snmp::Patience::BRIEF).await
}

pub(crate) async fn probe_at(
    address: SocketAddr,
    agent: Option<SocketAddr>,
    timeouts: QlLinkTimeouts,
) -> Result<QlStatus> {
    if let Some(agent_addr) = agent
        && let Ok(parsed) = agent_status(agent_addr, timeouts.snmp_patience()).await
    {
        return Ok(parsed);
    }
    let mut stream = connect_tcp(address, timeouts.connect).await?;
    request_tcp_status(&mut stream, timeouts.status).await
}

fn observed_update(status: &QlStatus) -> Option<ObservedUpdate> {
    let summary = status::summarize(status);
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
    status: Option<&QlStatus>,
) -> anyhow::Error {
    anyhow::Error::new(
        PrintFailure::pre_start(message, busy).with_observed(status.and_then(observed_update)),
    )
}

pub(super) fn same_media(expected: &QlStatus, actual: &QlStatus) -> Result<()> {
    let expected_kind = QlMediaKind::from_status_code(expected.media_type);
    let actual_kind = QlMediaKind::from_status_code(actual.media_type);
    ensure!(
        expected.series_code == actual.series_code
            && expected.model_code == actual.model_code
            && expected_kind.is_some()
            && expected_kind == actual_kind
            && status::is_dt_status_code(expected.media_type)
                == status::is_dt_status_code(actual.media_type)
            && expected.media_width_code == actual.media_width_code
            && expected.media_length_code == actual.media_length_code,
        "装载耗材已变化"
    );
    Ok(())
}

struct QlLink {
    stream: TcpStream,
    agent: Option<SocketAddr>,
    timeouts: QlLinkTimeouts,
}

impl QlLink {
    async fn open(
        address: SocketAddr,
        agent: Option<SocketAddr>,
        timeouts: QlLinkTimeouts,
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

    async fn initial_status(&mut self) -> Result<QlStatus> {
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
        model: &QlModel,
        progress: &mut QlPageProgress,
    ) -> std::result::Result<QlStatus, (anyhow::Error, Option<QlStatus>)> {
        match self.agent {
            Some(agent) => wait_snmp_completion(agent, model, progress, self.timeouts).await,
            None => wait_tcp_notifications(&mut self.stream, model, progress, self.timeouts).await,
        }
    }
}

async fn wait_tcp_notifications(
    stream: &mut TcpStream,
    model: &QlModel,
    progress: &mut QlPageProgress,
    timeouts: QlLinkTimeouts,
) -> std::result::Result<QlStatus, (anyhow::Error, Option<QlStatus>)> {
    timeout(timeouts.completion, async {
        for _ in 0..MAX_NOTIFICATION_FRAMES_PER_PAGE {
            let status = read_status_frame(stream).await.map_err(|e| (e, None))?;
            if status.series_code != model.series_code || status.model_code != model.model_code {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(status)));
            }
            match progress.observe_notification(&status) {
                QlPageEvent::PageCompleted => return Ok(status),
                QlPageEvent::InProgress
                | QlPageEvent::CoolingStarted
                | QlPageEvent::CoolingFinished => {}
                QlPageEvent::Fault(state) => {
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
    model: &QlModel,
    progress: &mut QlPageProgress,
    timeouts: QlLinkTimeouts,
) -> std::result::Result<QlStatus, (anyhow::Error, Option<QlStatus>)> {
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
                QlPageEvent::PageCompleted => return Ok(status),
                QlPageEvent::InProgress
                | QlPageEvent::CoolingStarted
                | QlPageEvent::CoolingFinished => {}
                QlPageEvent::Fault(state) => {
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

/// Prints a single- or multi-page job to a networked QL printer on one TCP connection with no
/// automatic retry. Callers own endpoint serialization and network allowlist validation.
pub async fn print_job(
    endpoint: &str,
    model: &QlModel,
    payloads: &[&[u8]],
    media: &QlMedia,
    options: &QlPrintOptions,
) -> Result<QlPrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None))?;
    print_job_at(
        QlNetTarget {
            address,
            agent: Some(agent_of(address)),
            timeouts: QlLinkTimeouts::DEFAULT,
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
    model: &QlModel,
    payloads: &[&[u8]],
    media: &QlMedia,
    options: &QlPrintOptions,
    expected: &QlStatus,
) -> Result<QlPrintOutcome> {
    let address =
        socket_address(endpoint).map_err(|e| pre_start_error(e.to_string(), false, None))?;
    print_job_at(
        QlNetTarget {
            address,
            agent: Some(agent_of(address)),
            timeouts: QlLinkTimeouts::DEFAULT,
        },
        model,
        payloads,
        media,
        options,
        Some(expected),
    )
    .await
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct QlNetTarget {
    pub address: SocketAddr,
    pub agent: Option<SocketAddr>,
    pub timeouts: QlLinkTimeouts,
}

pub(crate) async fn print_job_at(
    target: QlNetTarget,
    model: &QlModel,
    payloads: &[&[u8]],
    media: &QlMedia,
    options: &QlPrintOptions,
    expected: Option<&QlStatus>,
) -> Result<QlPrintOutcome> {
    if !model.is_networked() {
        return Err(pre_start_error("该机型不支持网络连接", false, None));
    }
    if payloads.is_empty() {
        return Err(pre_start_error("缺少打印内容", false, None));
    }
    // Validate and encode all pages before touching any socket.
    let mut job = encode_job(model, payloads, media, options)
        .map_err(|e| pre_start_error(e.to_string(), false, None))?;

    let mut link = QlLink::open(target.address, target.agent, target.timeouts)
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, None))?;

    // On one-way SNMP LAN connections, disable TCP auto notifications (`ESC i ! 01`);
    // on two-way TCP connections, enable them (`ESC i ! 00`) so completion frames arrive.
    job.set_auto_status_notify(model, link.agent.is_none());

    let initial = link
        .initial_status()
        .await
        .map_err(|e| pre_start_error(e.to_string(), false, None))?;
    if let Err(err) = status::check_ready_for(&initial, model, media) {
        let eval = status::evaluate(&initial);
        return Err(pre_start_error(
            err.to_string(),
            eval.recoverable_busy,
            Some(&initial),
        ));
    }
    let baseline = expected.unwrap_or(&initial);
    if let Err(err) = same_media(baseline, &initial) {
        let eval = status::evaluate(&initial);
        return Err(pre_start_error(
            err.to_string(),
            eval.recoverable_busy,
            Some(&initial),
        ));
    }
    send_job(&mut link, model, job, baseline).await
}

async fn send_job(
    link: &mut QlLink,
    model: &QlModel,
    job: QlEncodedJob,
    baseline: &QlStatus,
) -> Result<QlPrintOutcome> {
    let total = job.pages.len();
    let mut progress = QlPageProgress::new(total);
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
                    .with_observed(observed.as_ref().and_then(observed_update)),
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
                .with_observed(observed_update(&completed)),
            ));
        }
        last_status = completed;
    }
    let final_summary = status::summarize(&last_status);
    Ok(QlPrintOutcome {
        total_pages: total,
        completed_pages: progress.completed_pages,
        final_status: last_status,
        final_summary,
    })
}
