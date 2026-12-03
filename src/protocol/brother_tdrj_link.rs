//! Networked raster print and read-only status probe transport for Brother TD / RJ models.
//!
//! Architecture follows `src/protocol/brother.rs` and official Brother network flowcharts:
//! - Read-only `probe`: queries SNMP (`1.3.6.1.4.1.2435.3.3.9.1.6.1.0`) first; if no SNMP agent
//!   responds, opens raw TCP and sends `ESC i S` (`1B 69 53`) once.
//! - `print_job`:
//!   1. Rejects non-networked models and encodes/validates all pages before opening a socket.
//!   2. Performs a pre-print status check (via SNMP if reachable, otherwise one `ESC i S` over
//!      TCP before any print data is written).
//!   3. Strictly NEVER transmits `ESC i S` once print data begins.
//!   4. Sends pages one by one and confirms completion per page:
//!      - SNMP mode: polls the 32-byte status OID until active processing is observed followed by
//!        a clean idle state; silence or stalled state ends as `PrintFailure::Uncertain`.
//!      - Bidirectional TCP mode: reads printer-pushed 32-byte notifications until `0x01`
//!        (Printing completed), handling `0x06` phase changes and `0x05` notifications (`0x03/04`
//!        cooling, `0x05` peeling/linerless cut, `0x07` pause), immediately failing on `0x02`
//!        errors or `0x04` power-off.
//!   5. Sends the family mode-restore trailer (`ESC i a FF` on `td-g-modern` and `rj-g`) only
//!      after all pages are confirmed complete.
use super::{
    encode_job,
    models::TdRjModel,
    raster::{EncodedJob, TdRjPrintOptions},
    status::{self, STATUS_FRAME_LEN, TdRjStatus},
};
use crate::protocol::{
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

/// Brother enterprise SNMP OID returning the raw 32-byte raster status block in any command mode.
pub const STATUS_OBJECT: [u32; 14] = [1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 6, 1, 0];

/// Configurable timeouts for network probes, page writes, and completion waits.
#[derive(Debug, Clone, Copy)]
pub struct LinkTimeouts {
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

impl LinkTimeouts {
    const fn snmp_patience(&self) -> snmp::Patience {
        snmp::Patience {
            attempts: self.snmp_attempts,
            wait: self.snmp_wait,
        }
    }
}

impl Default for LinkTimeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            status: Duration::from_secs(5),
            write: Duration::from_secs(30),
            completion: Duration::from_secs(120),
            poll_start: Duration::from_millis(100),
            poll_steady: Duration::from_millis(300),
            poll_start_window: Duration::from_secs(2),
            snmp_attempts: snmp::Patience::FIRM.attempts,
            snmp_wait: snmp::Patience::FIRM.wait,
        }
    }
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

fn agent_of(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip(), snmp::PORT)
}

async fn agent_status(
    agent: SocketAddr,
    patience: snmp::Patience,
) -> Result<[u8; STATUS_FRAME_LEN]> {
    match snmp::get(agent, &STATUS_OBJECT, patience).await? {
        snmp::Value::Bytes(block) => block.try_into().ok().context("读取设备状态失败"),
        snmp::Value::Integer(_) => bail!("读取设备状态失败"),
    }
}

async fn read_status(stream: &mut TcpStream) -> Result<TdRjStatus> {
    let mut frame = [0_u8; STATUS_FRAME_LEN];
    stream
        .read_exact(&mut frame)
        .await
        .context("设备状态响应不完整")?;
    status::parse_status(&frame)
}

async fn request_status(stream: &mut TcpStream, limit: Duration) -> Result<TdRjStatus> {
    timeout(limit, async {
        stream
            .write_all(&STATUS_REQUEST)
            .await
            .context("查询设备状态失败")?;
        let parsed = read_status(stream).await?;
        ensure!(parsed.state_type == 0x00, "设备未返回状态信息");
        Ok(parsed)
    })
    .await
    .context("查询设备状态超时")?
}

fn check_expected_model(model: &TdRjModel, actual: &TdRjStatus) -> Result<()> {
    ensure!(
        actual.series_code == model.series_code && actual.model_code == model.model_code,
        "连接设备型号与配置不符"
    );
    Ok(())
}

fn observed_update(parsed: &TdRjStatus) -> Option<ObservedUpdate> {
    let eval = status::evaluate(parsed);
    let mut cap = serde_json::to_value(parsed).ok()?;
    cap["device_state"] = serde_json::to_value(&eval).ok()?;
    Some(ObservedUpdate {
        status: eval.category,
        capabilities: cap,
    })
}

fn pre_start_from_status(parsed: &TdRjStatus, error: anyhow::Error) -> anyhow::Error {
    let eval = status::evaluate(parsed);
    anyhow::Error::new(
        PrintFailure::pre_start(error.to_string(), eval.recoverable_busy)
            .with_observed(observed_update(parsed)),
    )
}

/// Read-only status query for a networked Brother TD / RJ printer.
///
/// Queries SNMP (`1.3.6.1.4.1.2435.3.3.9.1.6.1.0`) first so raw TCP is left untouched whenever
/// the SNMP agent responds; falls back to one TCP `ESC i S` query otherwise. If `expected_model`
/// is supplied, rejects non-networked models and verifies the returned status series/model code.
pub async fn probe(endpoint: &str, expected_model: Option<&TdRjModel>) -> Result<TdRjStatus> {
    if let Some(model) = expected_model {
        ensure!(model.can_use_network(), "该机型不支持网络连接");
    }
    let address = socket_address(endpoint)?;
    probe_at(
        address,
        agent_of(address),
        expected_model,
        LinkTimeouts::default(),
    )
    .await
}

/// Read-only status query targeting explicit TCP and SNMP addresses (useful for loopback tests).
pub async fn probe_at(
    address: SocketAddr,
    agent: SocketAddr,
    expected_model: Option<&TdRjModel>,
    timeouts: LinkTimeouts,
) -> Result<TdRjStatus> {
    if let Some(model) = expected_model {
        ensure!(model.can_use_network(), "该机型不支持网络连接");
    }
    let parsed = if let Ok(frame) = agent_status(agent, timeouts.snmp_patience()).await {
        status::parse_status(&frame)?
    } else {
        let mut stream = timeout(timeouts.connect, TcpStream::connect(address))
            .await
            .context("连接设备超时")?
            .context("无法连接设备")?;
        request_status(&mut stream, timeouts.status).await?
    };
    if let Some(model) = expected_model {
        check_expected_model(model, &parsed)?;
    }
    Ok(parsed)
}

struct Link {
    stream: TcpStream,
    agent: Option<SocketAddr>,
    timeouts: LinkTimeouts,
}

impl Link {
    async fn open(address: SocketAddr, agent: SocketAddr, timeouts: LinkTimeouts) -> Result<Self> {
        let stream = timeout(timeouts.connect, TcpStream::connect(address))
            .await
            .context("连接设备超时")?
            .context("无法连接设备")?;
        let agent = agent_status(agent, timeouts.snmp_patience())
            .await
            .is_ok()
            .then_some(agent);
        Ok(Self {
            stream,
            agent,
            timeouts,
        })
    }

    async fn pre_print_status(&mut self) -> Result<TdRjStatus> {
        match self.agent {
            Some(agent) => {
                let frame = agent_status(agent, self.timeouts.snmp_patience()).await?;
                status::parse_status(&frame)
            }
            None => request_status(&mut self.stream, self.timeouts.status).await,
        }
    }

    async fn wait_page_completion(
        &mut self,
        model: &TdRjModel,
    ) -> std::result::Result<TdRjStatus, (anyhow::Error, Option<TdRjStatus>)> {
        match self.agent {
            Some(agent) => polled_completion(agent, model, self.timeouts).await,
            None => {
                bidirectional_completion(&mut self.stream, model, self.timeouts.completion).await
            }
        }
    }

    async fn write_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        timeout(self.timeouts.write, self.stream.write_all(bytes))
            .await
            .map_err(|_| anyhow::anyhow!("发送打印数据超时"))?
            .context("发送打印数据失败")
    }
}

async fn bidirectional_completion(
    stream: &mut TcpStream,
    model: &TdRjModel,
    limit: Duration,
) -> std::result::Result<TdRjStatus, (anyhow::Error, Option<TdRjStatus>)> {
    timeout(limit, async {
        for _ in 0..1024 {
            let parsed = read_status(stream).await.map_err(|e| (e, None))?;
            if parsed.series_code != model.series_code || parsed.model_code != model.model_code {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(parsed)));
            }
            if let Err(err) = status::check_mid_print(&parsed) {
                return Err((err, Some(parsed)));
            }
            match parsed.state_type {
                0x01 => return Ok(parsed),
                0x05 | 0x06 => {} // Cooling, peeling, pause, or phase transitions keep waiting.
                _ => {
                    eprintln!(
                        "brother_tdrj unexpected state_type during print completion: 0x{:02X}",
                        parsed.state_type
                    );
                    return Err((anyhow::anyhow!("未知状态"), Some(parsed)));
                }
            }
        }
        Err((anyhow::anyhow!("未收到打印完成确认"), None))
    })
    .await
    .map_err(|_| (anyhow::anyhow!("等待打印完成超时"), None))?
}

async fn polled_completion(
    agent: SocketAddr,
    model: &TdRjModel,
    timeouts: LinkTimeouts,
) -> std::result::Result<TdRjStatus, (anyhow::Error, Option<TdRjStatus>)> {
    let started = Instant::now();
    timeout(timeouts.completion, async {
        let mut active = false;
        loop {
            let frame = agent_status(agent, timeouts.snmp_patience())
                .await
                .map_err(|e| (e, None))?;
            let parsed = status::parse_status(&frame).map_err(|e| (e, None))?;
            if parsed.series_code != model.series_code || parsed.model_code != model.model_code {
                return Err((anyhow::anyhow!("打印期间设备型号变化"), Some(parsed)));
            }
            if let Err(err) = status::check_mid_print(&parsed) {
                return Err((err, Some(parsed)));
            }
            let busy_notify = matches!(parsed.notification_number, 0x03 | 0x05 | 0x07);
            if parsed.phase_type != 0
                || parsed.phase_number != 0
                || busy_notify
                || parsed.state_type == 0x01
            {
                active = true;
            } else if active {
                return Ok(parsed);
            }
            let quick = !active && started.elapsed() < timeouts.poll_start_window;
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

/// Encodes and submits a print job to a networked Brother TD / RJ printer over TCP 9100 with
/// SNMP or bidirectional completion confirmation.
///
/// Any failure before the first print byte is written returns `PrintFailure::PreStart`; any
/// failure afterwards returns `PrintFailure::Uncertain` (never auto-retry).
pub async fn print_job(
    endpoint: &str,
    model: &TdRjModel,
    payloads: &[&[u8]],
    options: &TdRjPrintOptions,
) -> Result<TdRjStatus> {
    if !model.can_use_network() {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "该机型不支持网络连接",
            false,
        )));
    }
    let address = socket_address(endpoint)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let job = encode_job(model, payloads, options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    print_encoded_job_at(
        address,
        agent_of(address),
        model,
        job,
        LinkTimeouts::default(),
    )
    .await
}

/// Sends an already-encoded job to explicit `(tcp_addr, snmp_addr)` endpoints with custom
/// timeouts (used by loopback link tests and callers that separate encoding from transport).
pub async fn print_encoded_job_at(
    address: SocketAddr,
    agent: SocketAddr,
    model: &TdRjModel,
    job: EncodedJob,
    timeouts: LinkTimeouts,
) -> Result<TdRjStatus> {
    if !model.can_use_network() {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "该机型不支持网络连接",
            false,
        )));
    }
    let mut link = Link::open(address, agent, timeouts)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    if link.agent.is_none() && !job.notifications_enabled {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "双向打印须开启状态通知",
            false,
        )));
    }

    let initial = link
        .pre_print_status()
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if let Err(err) = check_expected_model(model, &initial) {
        return Err(pre_start_from_status(&initial, err));
    }
    if let Err(err) = status::check_ready(&initial) {
        return Err(pre_start_from_status(&initial, err));
    }

    let total = job.pages.len();
    let mut last_status = initial;
    for (index, page_bytes) in job.pages.into_iter().enumerate() {
        let page = index + 1;
        if let Err(err) = link.write_bytes(&page_bytes).await {
            return Err(anyhow::Error::new(
                PrintFailure::uncertain(format!("第 {page}/{total} 张，{err}"), index, total)
                    .with_transmitted(page),
            ));
        }
        match link.wait_page_completion(model).await {
            Ok(done) => last_status = done,
            Err((err, observed)) => {
                return Err(anyhow::Error::new(
                    PrintFailure::uncertain(format!("第 {page}/{total} 张，{err}"), index, total)
                        .with_transmitted(page)
                        .with_observed(observed.as_ref().and_then(observed_update)),
                ));
            }
        }
    }

    if !job.job_trailer.is_empty()
        && let Err(err) = link.write_bytes(&job.job_trailer).await
    {
        return Err(anyhow::Error::new(
            PrintFailure::uncertain(format!("恢复设备模式失败（{err}）"), total, total)
                .with_transmitted(total),
        ));
    }

    Ok(last_status)
}
