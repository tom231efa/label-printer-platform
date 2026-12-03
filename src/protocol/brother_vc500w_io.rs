//! Low-level TCP 9100 framing, timeouts, client-side cancellation, and per-device lock
//! serialization for Brother VC-500W.
use super::{
    config::{Vc500wConfig, parse_config_xml},
    status::{self, Vc500wStatus, parse_status_xml},
    xml::{
        MAX_ACK_HEADER_BYTES, MAX_READ_PAYLOAD_BYTES, Vc500wAck, build_read_config_command,
        build_read_status_command, find_status_end, is_frame_separator, parse_ack_xml,
    },
};
use crate::protocol::{
    connect,
    device_state::{ObservedUpdate, PrintFailure},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    future::Future,
    net::SocketAddr,
    sync::{
        Arc, Mutex as StdMutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::{Mutex, Notify},
    time::{sleep, timeout},
};

/// Chunk size used by the official application when streaming raw RGB bytes over TCP 9100.
pub const VC500W_WRITE_CHUNK_BYTES: usize = 4096;

/// Timeouts and retry bounds governing VC-500W TCP 9100 operations.
///
/// Defaults match official application behavior (`5 s` connect / 1st ACK, `30 s` 2nd ACK / write,
/// `500 ms` completion poll, `1000 ms` / `300 s` error recovery, `10` busy retries), with a
/// bounded `300 s` ceiling added to completion polling so a stalled device can never hang forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vc500wLinkTimeouts {
    pub connect: Duration,
    pub read_ack: Duration,
    pub read_ack_after_data: Duration,
    pub write_chunk: Duration,
    pub completion_poll: Duration,
    pub completion_timeout: Duration,
    pub error_recovery_poll: Duration,
    pub error_recovery_timeout: Duration,
    pub busy_send_retries: usize,
}

impl Vc500wLinkTimeouts {
    pub const DEFAULT: Self = Self {
        connect: Duration::from_secs(5),
        read_ack: Duration::from_secs(5),
        read_ack_after_data: Duration::from_secs(30),
        write_chunk: Duration::from_secs(30),
        completion_poll: Duration::from_millis(500),
        completion_timeout: Duration::from_secs(300),
        error_recovery_poll: Duration::from_millis(1_000),
        error_recovery_timeout: Duration::from_secs(300),
        busy_send_retries: 10,
    };
}

/// Client-side cooperative cancellation handle.
///
/// Per official application behavior, VC-500W has no wire cancel command: cancelling wakes any
/// active sleep or I/O immediately, stops polling, and prevents subsequent labels from being sent.
#[derive(Debug, Clone, Default)]
pub struct Vc500wCancelToken {
    inner: Arc<CancelInner>,
}

#[derive(Debug, Default)]
struct CancelInner {
    cancelled: AtomicBool,
    notify: Notify,
}

impl Vc500wCancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    pub(super) async fn cancelled(&self) {
        let notified = self.inner.notify.notified();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

pub(super) fn is_cancelled(cancel: Option<&Vc500wCancelToken>) -> bool {
    cancel.is_some_and(Vc500wCancelToken::is_cancelled)
}

/// Returns `true` if cancelled before `duration` elapses, `false` otherwise.
pub(super) async fn sleep_or_cancel(
    duration: Duration,
    cancel: Option<&Vc500wCancelToken>,
) -> bool {
    if is_cancelled(cancel) {
        return true;
    }
    let Some(token) = cancel else {
        sleep(duration).await;
        return false;
    };
    tokio::select! {
        biased;
        () = token.cancelled() => true,
        () = sleep(duration) => false,
    }
}

/// Runs `fut` unless `cancel` fires first (`Err(())` means cancelled).
pub(super) async fn run_or_cancel<F, T>(
    cancel: Option<&Vc500wCancelToken>,
    fut: F,
) -> std::result::Result<T, ()>
where
    F: Future<Output = T>,
{
    if is_cancelled(cancel) {
        return Err(());
    }
    let Some(token) = cancel else {
        return Ok(fut.await);
    };
    tokio::select! {
        biased;
        () = token.cancelled() => Err(()),
        value = fut => Ok(value),
    }
}

/// Returns the per-endpoint serialization mutex keyed by `SocketAddr`.
/// Weak entries are opportunistically pruned once no caller holds the lock handle.
pub(super) fn device_lock(address: SocketAddr) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<StdMutex<HashMap<SocketAddr, Weak<Mutex<()>>>>> = OnceLock::new();
    let mut map = LOCKS
        .get_or_init(|| StdMutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.retain(|_, weak| weak.strong_count() > 0);
    if let Some(existing) = map.get(&address).and_then(Weak::upgrade) {
        return existing;
    }
    let created = Arc::new(Mutex::new(()));
    map.insert(address, Arc::downgrade(&created));
    created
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

pub(super) async fn connect_tcp(address: SocketAddr, limit: Duration) -> Result<TcpStream> {
    let endpoint = format!("tcp://{address}");
    timeout(limit, connect(&endpoint))
        .await
        .context("连接设备超时")?
}

pub(super) async fn write_all_flushed(
    stream: &mut TcpStream,
    bytes: &[u8],
    limit: Duration,
    timeout_msg: &'static str,
    io_msg: &'static str,
) -> Result<()> {
    timeout(limit, async {
        stream.write_all(bytes).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| anyhow::anyhow!(timeout_msg))?
    .context(io_msg)
}

/// Streams raw RGB24 bytes in 4096-byte chunks with flush after each chunk and zero pre-delay.
pub(super) async fn write_rgb_chunked(
    stream: &mut TcpStream,
    rgb: &[u8],
    chunk_timeout: Duration,
) -> Result<()> {
    for chunk in rgb.chunks(VC500W_WRITE_CHUNK_BYTES) {
        write_all_flushed(
            stream,
            chunk,
            chunk_timeout,
            "发送打印数据超时",
            "发送打印数据失败",
        )
        .await?;
    }
    Ok(())
}

/// Reads bytes into `buf` until `</status>` is observed, skipping any leading framing separators
/// while enforcing `MAX_ACK_HEADER_BYTES`. Returns the end index right after `</status>`.
async fn read_until_status_end(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Result<usize> {
    let mut scratch = [0_u8; 1024];
    let mut leading_skipped = 0_usize;
    loop {
        if let Some(end) = find_status_end(buf) {
            ensure!(end <= MAX_ACK_HEADER_BYTES, "设备响应超出长度限制");
            return Ok(end);
        }
        ensure!(buf.len() <= MAX_ACK_HEADER_BYTES, "设备响应超出长度限制");
        let n = stream
            .read(&mut scratch)
            .await
            .context("读取设备响应失败")?;
        ensure!(n > 0, "设备响应不完整");
        let chunk = &scratch[..n];
        if buf.is_empty() {
            let first = chunk
                .iter()
                .position(|b| !is_frame_separator(*b))
                .unwrap_or(chunk.len());
            leading_skipped += first;
            ensure!(leading_skipped <= 64, "设备响应格式异常");
            buf.extend_from_slice(&chunk[first..]);
        } else {
            buf.extend_from_slice(chunk);
        }
    }
}

/// Reads and parses a single `<status>...</status>` ACK frame from `stream` with timeout `limit`.
pub(super) async fn read_ack(stream: &mut TcpStream, limit: Duration) -> Result<Vc500wAck> {
    timeout(limit, async {
        let mut buf = Vec::with_capacity(256);
        let header_end = read_until_status_end(stream, &mut buf).await?;
        parse_ack_xml(&buf[..header_end])
    })
    .await
    .map_err(|_| anyhow::anyhow!("读取设备响应超时"))?
}

/// Reads a framed `<read>` reply (`<status><code>0</code><datasize>N</datasize></status>` +
/// 1-byte separator + exact `N`-byte XML payload), handling arbitrary TCP fragmentation.
pub(super) async fn read_framed_xml(stream: &mut TcpStream, limit: Duration) -> Result<Vec<u8>> {
    timeout(limit, async {
        let mut buf = Vec::with_capacity(1024);
        let header_end = read_until_status_end(stream, &mut buf).await?;
        let ack = parse_ack_xml(&buf[..header_end])?;
        ensure!(ack.code.is_ready(), "{}", ack.code.label());
        let data_size = ack.data_size.context("设备响应缺少数据长度")?;
        ensure!(data_size > 0, "设备响应数据长度无效");
        ensure!(data_size <= MAX_READ_PAYLOAD_BYTES, "设备响应超出长度限制");

        let total_needed = header_end
            .checked_add(1)
            .and_then(|n| n.checked_add(data_size))
            .context("设备响应超出长度限制")?;

        let mut scratch = [0_u8; 4096];
        while buf.len() < total_needed {
            let remaining = total_needed - buf.len();
            let to_read = remaining.min(scratch.len());
            let n = stream
                .read(&mut scratch[..to_read])
                .await
                .context("读取设备响应失败")?;
            if n == 0 {
                bail!("设备响应不完整");
            }
            buf.extend_from_slice(&scratch[..n]);
        }

        let sep = buf[header_end];
        ensure!(is_frame_separator(sep), "设备响应格式异常");
        let tail = &buf[total_needed..];
        ensure!(
            tail.iter().all(|b| is_frame_separator(*b)),
            "设备响应长度与正文不符"
        );
        Ok(buf[header_end + 1..total_needed].to_vec())
    })
    .await
    .map_err(|_| anyhow::anyhow!("读取设备响应超时"))?
}

/// Opens a short TCP 9100 connection, reads `/config.xml`, and closes the connection immediately.
pub(super) async fn fetch_config_unlocked(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
) -> Result<Vc500wConfig> {
    let mut stream = connect_tcp(address, timeouts.connect).await?;
    write_all_flushed(
        &mut stream,
        build_read_config_command(),
        timeouts.write_chunk,
        "发送指令超时",
        "发送指令失败",
    )
    .await?;
    let body = read_framed_xml(&mut stream, timeouts.read_ack).await?;
    drop(stream);
    parse_config_xml(&body)
}

/// Opens a short TCP 9100 connection, reads `/status.xml`, and closes the connection immediately.
pub(super) async fn fetch_status_unlocked(
    address: SocketAddr,
    timeouts: Vc500wLinkTimeouts,
) -> Result<Vc500wStatus> {
    let mut stream = connect_tcp(address, timeouts.connect).await?;
    write_all_flushed(
        &mut stream,
        build_read_status_command(),
        timeouts.write_chunk,
        "发送指令超时",
        "发送指令失败",
    )
    .await?;
    let body = read_framed_xml(&mut stream, timeouts.read_ack).await?;
    drop(stream);
    parse_status_xml(&body)
}

pub(super) fn observed_update(
    status: &Vc500wStatus,
    config: Option<&Vc500wConfig>,
) -> Option<ObservedUpdate> {
    let summary = status::summarize(status, config);
    let mut cap = serde_json::to_value(status).ok()?;
    if let Some(cfg) = config {
        cap["config"] = serde_json::to_value(cfg).ok()?;
    }
    cap["device_state"] = serde_json::to_value(&summary.device_state).ok()?;
    cap["loaded_roll"] = serde_json::to_value(&summary.loaded_roll).ok()?;
    Some(ObservedUpdate {
        status: summary.device_state.category,
        capabilities: cap,
    })
}

pub(super) fn pre_start_error(
    message: impl Into<String>,
    busy: bool,
    status: Option<&Vc500wStatus>,
    config: Option<&Vc500wConfig>,
) -> anyhow::Error {
    anyhow::Error::new(
        PrintFailure::pre_start(message, busy)
            .with_observed(status.and_then(|s| observed_update(s, config))),
    )
}

pub(super) fn uncertain_error(
    message: impl Into<String>,
    confirmed_pages: usize,
    transmitted_pages: usize,
    total_pages: usize,
    status: Option<&Vc500wStatus>,
    config: Option<&Vc500wConfig>,
) -> anyhow::Error {
    anyhow::Error::new(
        PrintFailure::uncertain(message, confirmed_pages, total_pages)
            .with_transmitted(transmitted_pages)
            .with_observed(status.and_then(|s| observed_update(s, config))),
    )
}

pub(super) fn fail_job(
    message: impl Into<String>,
    busy: bool,
    confirmed_pages: usize,
    transmitted_pages: usize,
    total_pages: usize,
    status: Option<&Vc500wStatus>,
    config: Option<&Vc500wConfig>,
) -> anyhow::Error {
    if transmitted_pages == 0 {
        pre_start_error(message, busy, status, config)
    } else {
        uncertain_error(
            message,
            confirmed_pages,
            transmitted_pages,
            total_pages,
            status,
            config,
        )
    }
}
