//! Network transport for Brother Series 0x43 FBPL printers (TCP 9100 bidirectional + SNMP).
//!
//! # Transport Differences Across Physical Interfaces (Documentation Only for Local Transports)
//!
//! Only **Wired LAN / Wi-Fi (TCP 9100 + SNMP)** is implemented here. Local interfaces (USB,
//! Bluetooth Classic SPP, and BLE Group B) are intentionally not implemented in the server process
//! and are intended for a future local host agent reusing `brother_fbpl::{models, options, encoding, status}`:
//!
//! - **Wired LAN / Wi-Fi (implemented below)**:
//!   - Supported on all 19 `TD-4T` / `TJ` models (built-in Ethernet; built-in Wi-Fi on
//!     `TD-4650/4750*`, optional Wi-Fi on `TJ`) and on `RJ-2055WB` / `RJ-3055WB` (built-in Wi-Fi).
//!     Not supported on `RJ-2035B` / `RJ-3035B`.
//!   - Unlike Brother ESC/i raster printers, FBPL printers accept `<ESC>!S` (`1B 21 53`) and
//!     `<ESC>!?` (`1B 21 3F`) directly on TCP 9100 at any time, including while printing
//!     (FBPL Command Reference v14, pp. 93, 100).
//!   - `TD-4T` and `TJ` models additionally expose SNMP status OID `1.3.6.1.4.1.2435.2.6.3.3311.3`
//!     (same byte semantics as `<ESC>!?`) and mileage OID `.1` (List of MPS Related Information v1).
//!   - On `TJ-4420TN/4422TN/4520TN/4522TN/4620TN`, Ethernet and Wi-Fi/Bluetooth are mutually
//!     exclusive (`NET THROUGH` vs. `WLAN THROUGH`; FBPL v14 p. 271).
//!
//! - **USB (not implemented; local agent only)**:
//!   - All 23 models support USB 2.0 Printer Class (`VID = 0x04F9`). Exact per-model PIDs are
//!     unpublished in official FBPL manuals; agents must identify the model via IEEE-1284
//!     `GET_DEVICE_ID` (`MDL:`) and/or FBPL `~!T\r\n`.
//!   - Standard Bulk OUT carries FBPL jobs and immediate status queries (`<ESC>!S` / `<ESC>!?`);
//!     Bulk IN returns the 8-byte / 1-byte replies. No Editor Lite UMS mode switch applies.
//!
//! - **Bluetooth Classic SPP (not implemented; local agent only)**:
//!   - Supported on `RJ-2035B/2055WB/3035B/3055WB`, `TD-4650TNWB(R)`, `TD-4750TNWB(R)`, and
//!     optionally `TJ-4420TN/4422TN/4520TN/4522TN/4620TN`.
//!   - Connects over RFCOMM SDP UUID `00001101-0000-1000-8000-00805F9B34FB` (iOS MFi iAP on
//!     `RJ-2035B` / `RJ-3035B`; Specification Sheet v02, pp. 2, 4). Bidirectional FBPL and
//!     `<ESC>!S` / `<ESC>!?` / `~!T` flow identically to TCP 9100.
//!
//! - **Bluetooth Low Energy — BLE Group B (not implemented; local agent only)**:
//!   - Supported on the same 13 Bluetooth-capable models using Brother BLE Group B GATT UUIDs
//!     (Service `49535343-FE7D-4AE5-8FA9-9FAFD205E455`, From Printer Notify/Read
//!     `49535343-1E4D-4BD9-BA61-23C647249616`, To Printer Write
//!     `49535343-8841-43F4-A8D4-ECBE34729BB3`).
//!   - **Mode switch required before BLE connection** (FBPL Command Reference v14, pp. 257-258):
//!     - `TD-4650/4750*`, `RJ-2055WB/3055WB`, `TJ-44xx/45xx/4620TN` (module firmware `5.2.1.0R5`+):
//!       send `BT MODE "BT4.0"`, `WLAN MODULE SAVECFG`, `DELAY 30000`, `INITIALPRINTER` over USB
//!       or network and wait ~30 s for automatic restart (note `INITIALPRINTER` resets settings).
//!     - `RJ-2035B/3035B`: send `BT MODE BT4.0` and `SET BTLINKBACK OFF` (without quotes) and
//!       wait ~15 s for automatic restart (auto-reconnection is disabled while BLE is active).

use super::{
    encoding::{FbplEncodedJob, FbplRawBitmap, encode_job, encode_raw_bitmap_job},
    models::{FbplModelSpec, find_model},
    options::FbplOptions,
    status::{
        CMD_MODEL_INQUIRY, CMD_STATUS_EXTENDED, CMD_STATUS_IMMEDIATE, FbplExtendedStatus,
        FbplImmediateStatus, FbplProbeStatus, FbplStatusSource, SNMP_MILEAGE_OBJECT,
        SNMP_MODEL_OBJECT, SNMP_STATUS_OBJECT, decode_snmp_status_value, parse_model_response,
    },
};
use crate::protocol::{
    connect,
    device_state::{ObservedUpdate, PrintFailure},
    snmp,
};
use anyhow::{Context, Result, ensure};
use std::{net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::{Instant, sleep, timeout},
};

const MAX_MODEL_REPLY_BYTES: usize = 256;

/// Timeouts and polling cadence for FBPL network operations.
#[derive(Debug, Clone, Copy)]
pub struct FbplTransportTimeouts {
    pub status: Duration,
    pub write: Duration,
    pub completion: Duration,
    pub poll_start: Duration,
    pub poll_steady: Duration,
    pub poll_start_window: Duration,
}

impl Default for FbplTransportTimeouts {
    fn default() -> Self {
        Self {
            status: Duration::from_secs(5),
            write: Duration::from_secs(30),
            completion: Duration::from_secs(120),
            poll_start: Duration::from_millis(100),
            poll_steady: Duration::from_millis(300),
            poll_start_window: Duration::from_secs(2),
        }
    }
}

/// Confirmed result of a completed FBPL network print job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FbplPrintReceipt {
    pub model: &'static str,
    pub total_labels: usize,
    pub encoded_bytes: usize,
    pub final_status: FbplExtendedStatus,
}

/// Validates a `tcp://host:port` endpoint string and returns the parsed port and optional IP.
fn validate_tcp_endpoint(endpoint: &str) -> Result<Option<SocketAddr>> {
    let uri = reqwest::Url::parse(endpoint).context("设备地址格式错误")?;
    ensure!(uri.scheme() == "tcp", "设备地址格式错误");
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
        .trim_matches(['[', ']']);
    let port = uri.port().context("设备地址缺少端口")?;
    ensure!(port != 0, "端口号不能为0");
    Ok(host.parse().ok().map(|ip| SocketAddr::new(ip, port)))
}

/// Queries the 8-byte extended immediate status (`<ESC>!S`) on an open TCP stream.
pub async fn request_extended_status(
    stream: &mut TcpStream,
    limit: Duration,
) -> Result<FbplExtendedStatus> {
    timeout(limit, async {
        stream
            .write_all(&CMD_STATUS_EXTENDED)
            .await
            .context("查询设备状态失败")?;
        stream.flush().await.context("查询设备状态失败")?;
        let mut frame = [0_u8; 8];
        stream
            .read_exact(&mut frame)
            .await
            .context("查询设备状态失败")?;
        FbplExtendedStatus::decode(&frame)
    })
    .await
    .context("查询设备状态超时")?
}

/// Queries the 1-byte immediate status (`<ESC>!?`) on an open TCP stream.
pub async fn request_immediate_status(
    stream: &mut TcpStream,
    limit: Duration,
) -> Result<FbplImmediateStatus> {
    timeout(limit, async {
        stream
            .write_all(&CMD_STATUS_IMMEDIATE)
            .await
            .context("查询设备状态失败")?;
        stream.flush().await.context("查询设备状态失败")?;
        let mut byte = [0_u8; 1];
        stream
            .read_exact(&mut byte)
            .await
            .context("查询设备状态失败")?;
        Ok(FbplImmediateStatus::decode(byte[0]))
    })
    .await
    .context("查询设备状态超时")?
}

/// Queries the printer model string (`~!T\r\n`) on an open TCP stream.
/// Per FBPL Command Reference v14 (p. 2, p. 110), `~` commands answer only when the printer is ready.
pub async fn request_model_name(
    stream: &mut TcpStream,
    limit: Duration,
) -> Result<(String, Option<&'static FbplModelSpec>)> {
    timeout(limit, async {
        stream
            .write_all(CMD_MODEL_INQUIRY)
            .await
            .context("查询设备型号失败")?;
        stream.flush().await.context("查询设备型号失败")?;
        let mut buf = Vec::with_capacity(64);
        let mut byte = [0_u8; 1];
        while buf.len() < MAX_MODEL_REPLY_BYTES {
            let n = stream.read(&mut byte).await.context("查询设备型号失败")?;
            if n == 0 {
                break;
            }
            if byte[0] == b'\r' || byte[0] == b'\n' {
                if !buf.is_empty() {
                    break;
                }
                continue;
            }
            buf.push(byte[0]);
        }
        parse_model_response(&buf)
    })
    .await
    .context("查询设备型号超时")?
}

/// Read-only TCP 9100 status query (`<ESC>!S`, plus `~!T` when the device is ready).
pub async fn probe_tcp(endpoint: &str) -> Result<FbplProbeStatus> {
    probe_tcp_with(endpoint, FbplTransportTimeouts::default()).await
}

pub(crate) async fn probe_tcp_with(
    endpoint: &str,
    timeouts: FbplTransportTimeouts,
) -> Result<FbplProbeStatus> {
    let _ = validate_tcp_endpoint(endpoint)?;
    let mut stream = connect(endpoint).await?;
    let extended = request_extended_status(&mut stream, timeouts.status).await?;
    let reported_model = if extended.can_print() {
        request_model_name(&mut stream, timeouts.status.min(Duration::from_secs(2)))
            .await
            .ok()
            .map(|(name, _)| name)
    } else {
        None
    };
    Ok(FbplProbeStatus::from_extended(extended, reported_model))
}

/// Read-only SNMP status query using `1.3.6.1.4.1.2435.2.6.3.3311.3` (never opens TCP 9100).
pub async fn probe_snmp(endpoint: &str) -> Result<FbplProbeStatus> {
    let addr = validate_tcp_endpoint(endpoint)?.context("设备地址须为IP地址")?;
    let agent = SocketAddr::new(addr.ip(), snmp::PORT);
    probe_snmp_at(agent, snmp::Patience::FIRM).await
}

pub(crate) async fn probe_snmp_at(
    agent: SocketAddr,
    patience: snmp::Patience,
) -> Result<FbplProbeStatus> {
    let raw = snmp::get(agent, &SNMP_STATUS_OBJECT, patience).await?;
    let immediate = decode_snmp_status_value(&raw)?;
    let reported_model = match snmp::get(agent, &SNMP_MODEL_OBJECT, snmp::Patience::BRIEF).await {
        Ok(snmp::Value::Bytes(bytes)) => parse_model_response(&bytes).ok().map(|(name, _)| name),
        _ => None,
    };
    let mileage = match snmp::get(agent, &SNMP_MILEAGE_OBJECT, snmp::Patience::BRIEF).await {
        Ok(snmp::Value::Integer(m)) => Some(m),
        Ok(snmp::Value::Bytes(bytes)) => std::str::from_utf8(&bytes)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok()),
        _ => None,
    };
    Ok(FbplProbeStatus::from_immediate(
        FbplStatusSource::Snmp,
        immediate,
        reported_model,
        mileage,
    ))
}

/// Read-only status query: prefers TCP 9100 `<ESC>!S` (richer status on all 21 networked models)
/// and falls back to SNMP `2435.2.6.3.3311.3` when the endpoint carries an IP address and TCP fails.
pub async fn probe(endpoint: &str) -> Result<FbplProbeStatus> {
    let addr = validate_tcp_endpoint(endpoint)?;
    match probe_tcp(endpoint).await {
        Ok(status) => Ok(status),
        Err(tcp_err) => {
            if let Some(addr) = addr {
                let agent = SocketAddr::new(addr.ip(), snmp::PORT);
                if let Ok(snmp_status) = probe_snmp_at(agent, snmp::Patience::BRIEF).await {
                    return Ok(snmp_status);
                }
            }
            Err(tcp_err)
        }
    }
}

/// Read-only TCP 9100 model identification (`~!T`) after confirming the device is ready.
pub async fn probe_model(endpoint: &str) -> Result<(String, Option<&'static FbplModelSpec>)> {
    let _ = validate_tcp_endpoint(endpoint)?;
    let mut stream = connect(endpoint).await?;
    let extended = request_extended_status(&mut stream, Duration::from_secs(5)).await?;
    let state = extended.evaluate();
    ensure!(!state.blocking, "{}", state.short_error());
    request_model_name(&mut stream, Duration::from_secs(5)).await
}

fn observed_extended(status: FbplExtendedStatus) -> Option<ObservedUpdate> {
    let probe = FbplProbeStatus::from_extended(status, None);
    let cap = serde_json::to_value(&probe).ok()?;
    Some(ObservedUpdate {
        status: probe.device_state.category,
        capabilities: cap,
    })
}

fn pre_start_from_extended(status: FbplExtendedStatus) -> anyhow::Error {
    let eval = status.evaluate();
    anyhow::Error::new(
        PrintFailure::pre_start(eval.short_error(), eval.recoverable_busy)
            .with_observed(observed_extended(status)),
    )
}

/// Encodes and submits a monochrome PNG job over TCP 9100, then polls `<ESC>!S` until the printer
/// transitions through active processing back to an error-free idle state.
///
/// Any failure before the first print byte is written returns `PrintFailure::PreStart`.
/// Any failure after writing begins returns `PrintFailure::Uncertain` (never auto-retry).
pub async fn print_job(
    endpoint: &str,
    model: &str,
    pages: &[&[u8]],
    options: &FbplOptions,
) -> Result<FbplPrintReceipt> {
    let spec = find_model(model)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("不支持该机型", false)))?;
    if !spec.supports_network_transport() {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "该机型不支持网络打印",
            false,
        )));
    }
    let job = encode_job(model, pages, options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    print_encoded_job_with(endpoint, &job, FbplTransportTimeouts::default()).await
}

/// Encodes and submits a pre-rasterized 1bpp monochrome job over TCP 9100.
pub async fn print_raw_bitmap_job(
    endpoint: &str,
    model: &str,
    pages: &[FbplRawBitmap<'_>],
    options: &FbplOptions,
) -> Result<FbplPrintReceipt> {
    let spec = find_model(model)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("不支持该机型", false)))?;
    if !spec.supports_network_transport() {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "该机型不支持网络打印",
            false,
        )));
    }
    let job = encode_raw_bitmap_job(model, pages, options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    print_encoded_job_with(endpoint, &job, FbplTransportTimeouts::default()).await
}

pub(crate) async fn print_encoded_job_with(
    endpoint: &str,
    job: &FbplEncodedJob,
    timeouts: FbplTransportTimeouts,
) -> Result<FbplPrintReceipt> {
    let _ = validate_tcp_endpoint(endpoint)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let mut stream = connect(endpoint)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    // Pre-print readiness check over the same TCP 9100 link before writing any print bytes.
    let pre = request_extended_status(&mut stream, timeouts.status)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if pre.evaluate().blocking {
        return Err(pre_start_from_extended(pre));
    }

    // Transmit the complete FBPL job payload.
    let write_res = timeout(timeouts.write, async {
        stream.write_all(&job.bytes).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| anyhow::anyhow!("发送打印数据超时"))
    .and_then(|res| res.context("发送打印数据失败"));
    if let Err(err) = write_res {
        return Err(anyhow::Error::new(
            PrintFailure::uncertain(err.to_string(), 0, job.total_labels)
                .with_transmitted(job.total_labels),
        ));
    }

    // Wait for explicit activity -> error-free Normal transition via `<ESC>!S`.
    match poll_completion_tcp(&mut stream, timeouts).await {
        Ok(final_status) => Ok(FbplPrintReceipt {
            model: job.model,
            total_labels: job.total_labels,
            encoded_bytes: job.encoded_bytes,
            final_status,
        }),
        Err((err, observed)) => Err(anyhow::Error::new(
            PrintFailure::uncertain(err.to_string(), 0, job.total_labels)
                .with_transmitted(job.total_labels)
                .with_observed(observed.and_then(observed_extended)),
        )),
    }
}

/// Polls `<ESC>!S` on `stream` until the printer shows activity and then returns to an error-free
/// `Normal` state. Silence or permanent `Normal` without ever showing activity fails as uncertain.
pub(crate) async fn poll_completion_tcp(
    stream: &mut TcpStream,
    timeouts: FbplTransportTimeouts,
) -> std::result::Result<FbplExtendedStatus, (anyhow::Error, Option<FbplExtendedStatus>)> {
    let started = Instant::now();
    timeout(timeouts.completion, async {
        let mut saw_activity = false;
        loop {
            let status = request_extended_status(stream, timeouts.status)
                .await
                .map_err(|e| (e, None))?;
            if let Err(err) = status.check_mid_print() {
                return Err((err, Some(status)));
            }
            if status.is_active() {
                saw_activity = true;
            } else if saw_activity && status.can_print() {
                return Ok(status);
            }
            let quick = !saw_activity && started.elapsed() < timeouts.poll_start_window;
            sleep(if quick {
                timeouts.poll_start
            } else {
                timeouts.poll_steady
            })
            .await;
        }
    })
    .await
    .map_err(|_| (anyhow::anyhow!("等待打印完成超时，请核对输出"), None))?
}

/// Polls SNMP OID `1.3.6.1.4.1.2435.2.6.3.3311.3` until the printer reports printing (`0x20`)
/// and then returns to error-free `0x00` (Normal).
pub async fn poll_completion_snmp(
    agent: SocketAddr,
    timeouts: FbplTransportTimeouts,
) -> Result<FbplImmediateStatus> {
    let started = Instant::now();
    timeout(timeouts.completion, async {
        let mut saw_activity = false;
        loop {
            let value = snmp::get(agent, &SNMP_STATUS_OBJECT, snmp::Patience::FIRM).await?;
            let status = decode_snmp_status_value(&value)?;
            if status.has_error() || status.paused {
                anyhow::bail!("{}", status.evaluate().short_error());
            }
            if status.is_active() {
                saw_activity = true;
            } else if saw_activity && status.is_normal() {
                return Ok(status);
            }
            let quick = !saw_activity && started.elapsed() < timeouts.poll_start_window;
            sleep(if quick {
                timeouts.poll_start
            } else {
                timeouts.poll_steady
            })
            .await;
        }
    })
    .await
    .context("等待打印完成超时，请核对输出")?
}
