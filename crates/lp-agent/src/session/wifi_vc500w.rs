//! Brother VC-500W (`vc-zink`) Wi-Fi Direct executor using short-lived NIC-bound TCP 9100
//! connections per `/config.xml`, `/status.xml`, and `<print>` label dispatch.
//!
//! Wire framing matches `src/protocol/brother_vc500w_io.rs` and `src/protocol/brother_vc500w_net.rs`:
//! every XML read opens a fresh TCP 9100 connection and closes immediately after reading the
//! `<datasize>` body; every `<print>` label streams `<print>` XML -> 1st ACK (with Busy retry on a
//! fresh connection) -> 4 KiB RGB24 chunks -> 2nd ACK -> closes TCP -> two-phase `/status.xml` poll.

use crate::{
    channel::{ChannelError, ChannelResult},
    session::{
        DeviceManager, brother_vc500w::encode_vc500w_probe_payload, emit_progress, encode_b64,
        job_pre_start_err, job_uncertain, probe_err,
    },
    state::unix_now,
    wifi::{
        WifiLease,
        net_socket::{
            connect_tcp_bound, read_tcp_permitted, resolve_tcp_port, write_tcp_all_flushed,
        },
        permit::WifiPermitLease,
    },
};
use lp_agent_proto::{
    BrotherVc500wUsbPlan, DeviceProbeResult, ErrorCode, ExpectedMedia, JobDispatch, JobOutcome,
    JobPhase, JobProgress, JobResult, RawStatusFormat, VC500W_MAX_ACK_HEADER_BYTES,
    VC500W_MAX_READ_PAYLOAD_BYTES, VC500W_REQUEST_CONFIG_XML, VC500W_REQUEST_STATUS_XML,
    Vc500wRawAck, Vc500wRawConfig, Vc500wRawStatus, parse_vc500w_ack, parse_vc500w_config_summary,
    parse_vc500w_status_summary, vc500w_find_status_end, vc500w_is_frame_separator,
    vc500w_matches_model_name,
};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{net::TcpStream, sync::mpsc, time::Instant};

/// Documented fixed SoftAP IPv4 address for Brother VC-500W when DHCP option 54 / gateway is absent.
pub(crate) const VC500W_FALLBACK_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 0, 1);
const VC500W_DEFAULT_TCP_PORT: u16 = 9100;
const VC500W_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LEADING_SEPARATORS: usize = 64;

async fn read_until_status_end(
    stream: &mut TcpStream,
    buf: &mut Vec<u8>,
    deadline: Instant,
    permit: &WifiPermitLease,
) -> ChannelResult<usize> {
    let mut scratch = [0u8; 1024];
    let mut leading_skipped = 0usize;
    loop {
        if let Some(end) = vc500w_find_status_end(buf) {
            if end > VC500W_MAX_ACK_HEADER_BYTES {
                return Err(ChannelError::Io("设备响应超出长度限制".into()));
            }
            return Ok(end);
        }
        if buf.len() > VC500W_MAX_ACK_HEADER_BYTES {
            return Err(ChannelError::Io("设备响应超出长度限制".into()));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        let n = read_tcp_permitted(stream, &mut scratch, remaining, permit).await?;
        let chunk = &scratch[..n];
        if buf.is_empty() {
            let first = chunk
                .iter()
                .position(|b| !vc500w_is_frame_separator(*b))
                .unwrap_or(chunk.len());
            leading_skipped += first;
            if leading_skipped > MAX_LEADING_SEPARATORS {
                return Err(ChannelError::Io("设备响应格式异常".into()));
            }
            buf.extend_from_slice(&chunk[first..]);
        } else {
            buf.extend_from_slice(chunk);
        }
    }
}

async fn read_ack_tcp(
    stream: &mut TcpStream,
    limit: Duration,
    permit: &WifiPermitLease,
) -> ChannelResult<Vc500wRawAck> {
    let deadline = Instant::now() + limit;
    let mut buf = Vec::with_capacity(256);
    let header_end = read_until_status_end(stream, &mut buf, deadline, permit).await?;
    parse_vc500w_ack(&buf[..header_end]).map_err(|_| ChannelError::Io("设备响应格式异常".into()))
}

async fn read_framed_xml_tcp(
    stream: &mut TcpStream,
    limit: Duration,
    permit: &WifiPermitLease,
) -> ChannelResult<Vec<u8>> {
    let deadline = Instant::now() + limit;
    let mut buf = Vec::with_capacity(1024);
    let header_end = read_until_status_end(stream, &mut buf, deadline, permit).await?;
    let ack = parse_vc500w_ack(&buf[..header_end])
        .map_err(|_| ChannelError::Io("设备响应格式异常".into()))?;
    if !ack.is_ready() {
        return Err(if ack.is_busy() {
            ChannelError::Busy
        } else {
            ChannelError::Io(ack.short_error().to_owned())
        });
    }
    let Some(data_size) = ack.data_size.filter(|&n| n > 0) else {
        return Err(ChannelError::Io("设备响应缺少数据长度".into()));
    };
    if data_size > VC500W_MAX_READ_PAYLOAD_BYTES {
        return Err(ChannelError::Io("设备响应超出长度限制".into()));
    }
    let total_needed = header_end
        .checked_add(1)
        .and_then(|n| n.checked_add(data_size))
        .ok_or_else(|| ChannelError::Io("设备响应超出长度限制".into()))?;

    let mut scratch = [0u8; 4096];
    while buf.len() < total_needed {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        let to_read = (total_needed - buf.len()).min(scratch.len());
        let n = read_tcp_permitted(stream, &mut scratch[..to_read], remaining, permit).await?;
        buf.extend_from_slice(&scratch[..n]);
    }

    if !vc500w_is_frame_separator(buf[header_end]) {
        return Err(ChannelError::Io("设备响应格式异常".into()));
    }
    if !buf[total_needed..]
        .iter()
        .all(|b| vc500w_is_frame_separator(*b))
    {
        return Err(ChannelError::Io("设备响应长度与正文不符".into()));
    }
    Ok(buf[header_end + 1..total_needed].to_vec())
}

async fn fetch_config_tcp(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    ip: Ipv4Addr,
    port: u16,
    connect_timeout: Duration,
    io_timeout: Duration,
) -> ChannelResult<(Vec<u8>, Vc500wRawConfig)> {
    let mut stream = connect_tcp_bound(lease, ip, port, connect_timeout, permit).await?;
    write_tcp_all_flushed(&mut stream, VC500W_REQUEST_CONFIG_XML, io_timeout, permit).await?;
    let body = read_framed_xml_tcp(&mut stream, io_timeout, permit).await?;
    drop(stream);
    let cfg = parse_vc500w_config_summary(&body)
        .map_err(|_| ChannelError::Io("设备配置响应无效".into()))?;
    Ok((body, cfg))
}

async fn fetch_status_tcp(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    ip: Ipv4Addr,
    port: u16,
    connect_timeout: Duration,
    io_timeout: Duration,
) -> ChannelResult<(Vec<u8>, Vc500wRawStatus)> {
    let mut stream = connect_tcp_bound(lease, ip, port, connect_timeout, permit).await?;
    write_tcp_all_flushed(&mut stream, VC500W_REQUEST_STATUS_XML, io_timeout, permit).await?;
    let body = read_framed_xml_tcp(&mut stream, io_timeout, permit).await?;
    drop(stream);
    let status = parse_vc500w_status_summary(&body)
        .map_err(|_| ChannelError::Io("设备状态响应无效".into()))?;
    Ok((body, status))
}

async fn resolve_vc500w_target_and_config(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    connect_timeout: Duration,
    io_timeout: Duration,
) -> ChannelResult<(Ipv4Addr, Vec<u8>, Vc500wRawConfig)> {
    permit.check().map_err(|_| ChannelError::Detached)?;
    let candidates = lease.candidate_printer_ips(Some(fallback_ip.unwrap_or(VC500W_FALLBACK_IP)));
    let port = resolve_tcp_port(lease, tcp_port);
    let mut last_err = ChannelError::Detached;
    for ip in candidates {
        permit.check().map_err(|_| ChannelError::Detached)?;
        match fetch_config_tcp(lease, permit, ip, port, connect_timeout, io_timeout).await {
            Ok((xml, cfg)) => return Ok((ip, xml, cfg)),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

/// Read-only Brother VC-500W Wi-Fi Direct probe returning `(DeviceProbeResult, serial_number)`.
pub(crate) async fn probe_brother_vc500w_wifi(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    device_key: &str,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    io_timeout: Duration,
) -> (DeviceProbeResult, Option<String>) {
    if let Err(err) = permit.check() {
        return (
            probe_err(device_key, err.to_error_code(), err.to_string()),
            None,
        );
    }
    let connect_timeout = io_timeout.min(VC500W_CONNECT_TIMEOUT);
    let port = resolve_tcp_port(lease, tcp_port);
    let (ip, config_xml, cfg) = match resolve_vc500w_target_and_config(
        lease,
        permit,
        fallback_ip,
        tcp_port,
        connect_timeout,
        io_timeout,
    )
    .await
    {
        Ok(v) => v,
        Err(err) => {
            return (
                probe_err(device_key, err.to_error_code(), err.to_string()),
                None,
            );
        }
    };
    if !vc500w_matches_model_name(&cfg.model_name) {
        return (
            probe_err(
                device_key,
                ErrorCode::DeviceNotWhitelisted,
                "设备型号不在白名单内",
            ),
            None,
        );
    }
    let (status_xml, _st) =
        match fetch_status_tcp(lease, permit, ip, port, connect_timeout, io_timeout).await {
            Ok(res) => res,
            Err(err) => {
                return (
                    probe_err(device_key, err.to_error_code(), err.to_string()),
                    None,
                );
            }
        };
    let combined = encode_vc500w_probe_payload(&config_xml, &status_xml);
    (
        DeviceProbeResult {
            device_key: device_key.to_owned(),
            ok: true,
            error_code: None,
            error_message: None,
            raw_status_b64: Some(encode_b64(&combined)),
            raw_media_chip_b64: None,
            status_format: Some(RawStatusFormat::BrotherVc500wXml),
            model_hint: Some("VC-500W".to_owned()),
            series_code: None,
            model_code: None,
            editor_lite: false,
            observed_at: unix_now(),
        },
        cfg.serial_number,
    )
}

fn validate_vc500w_plan(
    plan: &BrotherVc500wUsbPlan,
    total_pages: usize,
    payload_len: usize,
    expected_media: &Option<ExpectedMedia>,
) -> Result<(), (ErrorCode, &'static str)> {
    if plan.dispatches.is_empty() || plan.dispatches.len() != total_pages {
        return Err((ErrorCode::InvalidRequest, "打印计划与总张数不符"));
    }
    for item in &plan.dispatches {
        for r in [item.xml_command, item.raw_rgb] {
            if r.len == 0
                || r.offset
                    .checked_add(r.len)
                    .is_none_or(|end| end > payload_len)
            {
                return Err((ErrorCode::PayloadInvalid, "打印数据范围无效"));
            }
        }
    }
    if matches!(
        expected_media,
        Some(
            ExpectedMedia::Brother(_)
                | ExpectedMedia::Epson(_)
                | ExpectedMedia::BrotherQl(_)
                | ExpectedMedia::BrotherQl2(_)
                | ExpectedMedia::BrotherTdRj(_)
        )
    ) {
        return Err((ErrorCode::InvalidRequest, "期望耗材格式不符"));
    }
    Ok(())
}

/// Executes a Brother VC-500W Wi-Fi Direct print job over short-lived NIC-bound TCP 9100 links.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_vc500w_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    dispatch: &JobDispatch,
    plan: &BrotherVc500wUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(dispatch, false, err.to_error_code(), err.to_string(), None);
    }
    if let Err((code, msg)) = validate_vc500w_plan(
        plan,
        dispatch.total_pages,
        payload.len(),
        &dispatch.expected_media,
    ) {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }

    let ack_timeout = Duration::from_millis(plan.read_ack_timeout_ms.max(100));
    let data_ack_timeout = Duration::from_millis(plan.data_ack_timeout_ms.max(100));
    let write_timeout = Duration::from_millis(plan.write_timeout_ms.max(100));
    let completion_timeout = Duration::from_millis(plan.completion_timeout_ms.max(100));
    let connect_timeout = ack_timeout.min(VC500W_CONNECT_TIMEOUT);
    let eff_tcp_port = if tcp_port == 0 {
        VC500W_DEFAULT_TCP_PORT
    } else {
        tcp_port
    };
    let port = resolve_tcp_port(lease, eff_tcp_port);

    // 1. Pre-start `/config.xml` and `/status.xml` verification (short-lived TCP connections).
    let (target_ip, config_xml, cfg) = match resolve_vc500w_target_and_config(
        lease,
        permit,
        fallback_ip,
        eff_tcp_port,
        connect_timeout,
        ack_timeout,
    )
    .await
    {
        Ok(v) => v,
        Err(err) => {
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return job_pre_start_err(
                dispatch,
                err == ChannelError::Busy,
                err.to_error_code(),
                err.to_string(),
                None,
            );
        }
    };
    if !vc500w_matches_model_name(&cfg.model_name) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备型号与所选机型不符",
            None,
        );
    }
    let (status_xml, pre_status) = match fetch_status_tcp(
        lease,
        permit,
        target_ip,
        port,
        connect_timeout,
        ack_timeout,
    )
    .await
    {
        Ok(res) => res,
        Err(err) => {
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return job_pre_start_err(
                dispatch,
                err == ChannelError::Busy,
                err.to_error_code(),
                err.to_string(),
                None,
            );
        }
    };
    let pre_combined = encode_vc500w_probe_payload(&config_xml, &status_xml);

    if !pre_status.is_ready_to_print() {
        let busy = pre_status.is_recoverable_busy();
        let code = if busy {
            ErrorCode::DeviceBusyExternal
        } else {
            ErrorCode::DeviceErrorState
        };
        return job_pre_start_err(
            dispatch,
            busy,
            code,
            pre_status.short_error(),
            Some(&pre_combined),
        );
    }
    let Some(loaded_cassette) = cfg.cassette_type.as_deref() else {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceErrorState,
            "未装标签卷",
            Some(&pre_combined),
        );
    };
    if let Some(ExpectedMedia::BrotherVc500w(expected)) = &dispatch.expected_media
        && loaded_cassette != expected.cassette_type
    {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::MediaChanged,
            "装载耗材已变化",
            Some(&pre_combined),
        );
    }

    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::PreCheckPassed,
        0,
        0,
        Some(&pre_combined),
        None,
    );

    // 2. Persist irreversible write-started marker BEFORE `<print>` leaves the host.
    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(
            dispatch,
            false,
            err.to_error_code(),
            err.to_string(),
            Some(&pre_combined),
        );
    }
    let total_pages = plan.dispatches.len();
    if let Err(err) = manager.journal().mark_writing_started(
        &dispatch.job_id,
        dispatch.transport,
        &dispatch.device_key,
        total_pages,
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InternalError,
            err.to_string(),
            Some(&pre_combined),
        );
    }
    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::WritingStarted,
        0,
        1,
        None,
        None,
    );

    let mut confirmed_pages = 0usize;
    let mut last_status_xml = status_xml;
    let chunk_size = plan.chunk_size.max(64);

    // 3. Per-label short-lived TCP 9100 `<print>` + RGB24 + 2nd ACK, then short-lived status polls.
    for (idx, item) in plan.dispatches.iter().enumerate() {
        let transmitted = idx + 1;
        let xml_bytes =
            &payload[item.xml_command.offset..item.xml_command.offset + item.xml_command.len];
        let rgb_bytes = &payload[item.raw_rgb.offset..item.raw_rgb.offset + item.raw_rgb.len];

        let mut accepted_stream: Option<TcpStream> = None;
        let mut last_ack_err: Option<(ErrorCode, String, bool)> = None;
        for attempt in 0..=plan.busy_send_retries {
            let mut stream =
                match connect_tcp_bound(lease, target_ip, port, connect_timeout, permit).await {
                    Ok(s) => s,
                    Err(err) => {
                        last_ack_err = Some((
                            err.to_error_code(),
                            err.to_string(),
                            matches!(err, ChannelError::Detached | ChannelError::Timeout),
                        ));
                        break;
                    }
                };
            if let Err(err) =
                write_tcp_all_flushed(&mut stream, xml_bytes, write_timeout, permit).await
            {
                last_ack_err = Some((
                    err.to_error_code(),
                    format!("第 {transmitted}/{total_pages} 张指令发送失败"),
                    matches!(err, ChannelError::Detached | ChannelError::Timeout),
                ));
                break;
            }
            match read_ack_tcp(&mut stream, ack_timeout, permit).await {
                Ok(ack) if ack.is_ready() => {
                    accepted_stream = Some(stream);
                    break;
                }
                Ok(ack) if ack.is_busy() && attempt < plan.busy_send_retries => {
                    drop(stream);
                    if let Err(err) = permit
                        .sleep_guarded(manager.config().vc500w_busy_retry_delay)
                        .await
                    {
                        last_ack_err = Some((ErrorCode::DeviceDetached, err.to_string(), true));
                        break;
                    }
                }
                Ok(ack) => {
                    let code = if ack.is_busy() {
                        ErrorCode::DeviceBusyExternal
                    } else {
                        ErrorCode::DeviceErrorState
                    };
                    last_ack_err = Some((code, ack.short_error().to_owned(), false));
                    break;
                }
                Err(err) => {
                    last_ack_err = Some((
                        err.to_error_code(),
                        err.to_string(),
                        matches!(err, ChannelError::Detached | ChannelError::Timeout),
                    ));
                    break;
                }
            }
        }

        let Some(mut stream) = accepted_stream else {
            let (code, msg, broken) = last_ack_err.unwrap_or((
                ErrorCode::DeviceErrorState,
                "设备拒绝打印请求".into(),
                false,
            ));
            if broken {
                *link_broken = true;
            }
            return job_uncertain(
                dispatch,
                confirmed_pages,
                transmitted,
                code,
                msg,
                Some(&last_status_xml),
            );
        };

        for chunk in rgb_bytes.chunks(chunk_size) {
            if let Err(err) = write_tcp_all_flushed(&mut stream, chunk, write_timeout, permit).await
            {
                if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    err.to_error_code(),
                    format!("第 {transmitted}/{total_pages} 张发送失败"),
                    Some(&last_status_xml),
                );
            }
        }

        match read_ack_tcp(&mut stream, data_ack_timeout, permit).await {
            Ok(ack) if ack.is_ready() => {}
            Ok(ack) => {
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    ErrorCode::DeviceErrorState,
                    ack.short_error(),
                    Some(&last_status_xml),
                );
            }
            Err(err) => {
                if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    err.to_error_code(),
                    err.to_string(),
                    Some(&last_status_xml),
                );
            }
        }
        // Close the print TCP connection immediately before polling `/status.xml`.
        drop(stream);

        let deadline = Instant::now() + completion_timeout;
        let mut saw_active = false;
        loop {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    ErrorCode::DeviceTimeout,
                    "等待打印完成超时",
                    Some(&last_status_xml),
                );
            };
            if remaining.is_zero() {
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    ErrorCode::DeviceTimeout,
                    "等待打印完成超时",
                    Some(&last_status_xml),
                );
            }
            let poll_timeout = ack_timeout.min(remaining);
            let (xml, st) = match fetch_status_tcp(
                lease,
                permit,
                target_ip,
                port,
                connect_timeout.min(remaining),
                poll_timeout,
            )
            .await
            {
                Ok(res) => res,
                Err(err) => {
                    if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                        *link_broken = true;
                    }
                    return job_uncertain(
                        dispatch,
                        confirmed_pages,
                        transmitted,
                        err.to_error_code(),
                        err.to_string(),
                        Some(&last_status_xml),
                    );
                }
            };
            last_status_xml = xml;

            if st.is_mid_print_error() {
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    ErrorCode::DeviceErrorState,
                    st.short_error(),
                    Some(&last_status_xml),
                );
            }
            if st.is_returned_ready_for_print() {
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    ErrorCode::DeviceErrorState,
                    "未收到打印完成确认",
                    Some(&last_status_xml),
                );
            }
            if st.is_active_printing() {
                if !saw_active {
                    saw_active = true;
                    emit_progress(
                        manager,
                        progress_tx,
                        dispatch,
                        JobPhase::WaitingHardware,
                        confirmed_pages,
                        transmitted,
                        Some(&last_status_xml),
                        None,
                    );
                }
            } else if saw_active && st.is_completed_stage() {
                confirmed_pages = transmitted;
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::PageConfirmed,
                    confirmed_pages,
                    transmitted,
                    Some(&last_status_xml),
                    None,
                );
                break;
            }

            let sleep_for = manager.config().vc500w_poll_interval.min(
                deadline
                    .checked_duration_since(Instant::now())
                    .unwrap_or(Duration::ZERO),
            );
            if !sleep_for.is_zero()
                && let Err(err) = permit.sleep_guarded(sleep_for).await
            {
                *link_broken = true;
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    ErrorCode::DeviceDetached,
                    format!("无线直连许可已撤销，请核对已出纸张数：{err}"),
                    Some(&last_status_xml),
                );
            }
        }
    }

    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::Completed,
        busy: false,
        confirmed_pages,
        transmitted_pages: Some(total_pages),
        total_pages,
        error_code: None,
        message: None,
        final_raw_status_b64: Some(encode_b64(&last_status_xml)),
    }
}
