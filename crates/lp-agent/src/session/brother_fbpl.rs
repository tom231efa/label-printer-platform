//! Transport-independent Brother Series `0x43` FBPL (`brother_fbpl` / `fbpl-series43`) session
//! built on [`ByteChannel`].
//!
//! Uses `<ESC>!S` (`1B 21 53`) 8-byte extended status framing for read-only probing, pre-print
//! readiness verification, and post-send active->idle completion polling, plus `~!T\r\n` for
//! read-only model inquiry when the printer is ready. Currently wired for USB (`BrotherFbplUsbPlan`).

use crate::{
    channel::{ByteChannel, ChannelError, ChannelResult, UsbByteChannel, write_all},
    identify::{IdentifiedDevice, refine_brother_fbpl_by_model_str},
    session::{
        DeviceManager,
        brother_common::{CHANNEL_READ_SIZE, validate_optional_range, write_chunked},
        emit_progress, encode_b64, job_pre_start_err, job_uncertain, map_usb_error, probe_err,
    },
    state::unix_now,
    usb::{UsbDeviceHandle, UsbError},
};
use lp_agent_proto::{
    AgentCatalog, BrotherFbplUsbPlan, ByteRange, DeviceProbeResult, ErrorCode,
    FBPL_EXTENDED_STATUS_LEN, FbplExtendedRawStatus, FbplMessageState, IdentificationConfidence,
    JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult, MAX_FBPL_MODEL_REPLY_BYTES,
    RawStatusFormat, parse_fbpl_extended_status, parse_fbpl_model_reply,
};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

const CMD_STATUS_EXTENDED: [u8; 3] = [0x1B, 0x21, 0x53];
const CMD_MODEL_INQUIRY: &[u8] = b"~!T\r\n";
const MAX_STALE_DRAIN_READS: usize = 8;

/// Transport-independent execution parameters for a Brother FBPL print job.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BrotherFbplJobParams {
    pub(crate) data: Option<ByteRange>,
    pub(crate) chunk_size: usize,
    pub(crate) verify_model_on_precheck: bool,
    pub(crate) status_timeout_ms: u64,
    pub(crate) write_timeout_ms: u64,
    pub(crate) completion_timeout_ms: u64,
}

impl From<&BrotherFbplUsbPlan> for BrotherFbplJobParams {
    fn from(plan: &BrotherFbplUsbPlan) -> Self {
        Self {
            data: plan.data,
            chunk_size: plan.chunk_size,
            verify_model_on_precheck: plan.verify_model_on_precheck,
            status_timeout_ms: plan.status_timeout_ms,
            write_timeout_ms: plan.write_timeout_ms,
            completion_timeout_ms: plan.completion_timeout_ms,
        }
    }
}

/// Buffered reader for 8-byte FBPL `<ESC>!S` status frames (`<STX>[b1..b4]<ETX><CR><LF>`) over
/// any [`ByteChannel`], handling split reads, coalesced frames, and leading dirty bytes.
struct FbplFrameReader {
    buf: Vec<u8>,
}

impl FbplFrameReader {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(CHANNEL_READ_SIZE),
        }
    }

    async fn drain_stale(&mut self, channel: &mut dyn ByteChannel, drain_timeout: Duration) {
        self.buf.clear();
        if drain_timeout.is_zero() {
            return;
        }
        for _ in 0..MAX_STALE_DRAIN_READS {
            match channel.read(CHANNEL_READ_SIZE, drain_timeout).await {
                Ok(chunk) if !chunk.is_empty() => continue,
                Ok(_) | Err(ChannelError::Timeout) => break,
                Err(_) => break,
            }
        }
    }

    async fn next_frame(
        &mut self,
        channel: &mut dyn ByteChannel,
        deadline: Instant,
    ) -> ChannelResult<([u8; FBPL_EXTENDED_STATUS_LEN], FbplExtendedRawStatus)> {
        loop {
            if let Some(frame) = self.extract_frame() {
                return Ok(frame);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            if remaining.is_zero() {
                return Err(ChannelError::Timeout);
            }
            let chunk = channel.read(CHANNEL_READ_SIZE, remaining).await?;
            if !chunk.is_empty() {
                self.buf.extend_from_slice(&chunk);
            }
        }
    }

    fn extract_frame(&mut self) -> Option<([u8; FBPL_EXTENDED_STATUS_LEN], FbplExtendedRawStatus)> {
        while self.buf.len() >= FBPL_EXTENDED_STATUS_LEN {
            if self.buf[0] == 0x02 {
                let candidate: [u8; FBPL_EXTENDED_STATUS_LEN] =
                    self.buf[..FBPL_EXTENDED_STATUS_LEN].try_into().ok()?;
                if let Ok(parsed) = parse_fbpl_extended_status(&candidate) {
                    self.buf.drain(..FBPL_EXTENDED_STATUS_LEN);
                    return Some((candidate, parsed));
                }
            }
            if let Some(next_pos) = self.buf[1..].iter().position(|&b| b == 0x02) {
                self.buf.drain(..=next_pos);
            } else {
                self.buf.clear();
                return None;
            }
        }
        None
    }
}

async fn query_extended_status(
    channel: &mut dyn ByteChannel,
    reader: &mut FbplFrameReader,
    timeout: Duration,
    drain_timeout: Duration,
) -> ChannelResult<([u8; FBPL_EXTENDED_STATUS_LEN], FbplExtendedRawStatus)> {
    if !drain_timeout.is_zero() {
        reader.drain_stale(channel, drain_timeout).await;
    }
    let deadline = Instant::now() + timeout;
    write_all(channel, &CMD_STATUS_EXTENDED, timeout).await?;
    reader.next_frame(channel, deadline).await
}

async fn query_model_name(
    channel: &mut dyn ByteChannel,
    timeout: Duration,
) -> ChannelResult<Option<String>> {
    let deadline = Instant::now() + timeout;
    write_all(channel, CMD_MODEL_INQUIRY, timeout).await?;
    let mut raw = Vec::with_capacity(64);
    while raw.len() < MAX_FBPL_MODEL_REPLY_BYTES {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let chunk = match channel.read(CHANNEL_READ_SIZE, remaining).await {
            Ok(c) => c,
            Err(ChannelError::Timeout) if !raw.is_empty() => break,
            Err(err) => return Err(err),
        };
        if chunk.is_empty() {
            if !raw.is_empty() {
                break;
            }
            continue;
        }
        for &byte in &chunk {
            if byte == b'\r' || byte == b'\n' {
                if !raw.is_empty() {
                    return Ok(parse_fbpl_model_reply(&raw));
                }
                continue;
            }
            raw.push(byte);
            if raw.len() >= MAX_FBPL_MODEL_REPLY_BYTES {
                break;
            }
        }
    }
    Ok(parse_fbpl_model_reply(&raw))
}

/// Probes a Brother FBPL device over any [`ByteChannel`] using `<ESC>!S` and optional `~!T\r\n`
/// when the printer is ready.
pub(crate) async fn probe_brother_fbpl_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    catalog: &AgentCatalog,
    fallback_model_hint: Option<String>,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let mut reader = FbplFrameReader::new();
    let (frame, status) =
        match query_extended_status(channel, &mut reader, timeout, drain_timeout).await {
            Ok(res) => res,
            Err(err) => return probe_err(device_key, err.to_error_code(), err.to_string()),
        };

    let mut model_hint = fallback_model_hint;
    if status.can_print() {
        let model_timeout = timeout.min(Duration::from_secs(2));
        if let Ok(Some(reported)) = query_model_name(channel, model_timeout).await {
            if let Some(matched) = refine_brother_fbpl_by_model_str(catalog, &reported) {
                model_hint = Some(matched.model);
            } else {
                return DeviceProbeResult {
                    device_key: device_key.to_owned(),
                    ok: false,
                    error_code: Some(ErrorCode::DeviceNotWhitelisted),
                    error_message: Some("设备型号不在白名单内".into()),
                    raw_status_b64: Some(encode_b64(&frame)),
                    raw_media_chip_b64: None,
                    status_format: Some(RawStatusFormat::BrotherFbpl8b),
                    model_hint: None,
                    series_code: None,
                    model_code: None,
                    editor_lite: false,
                    observed_at: unix_now(),
                };
            }
        }
    }

    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(encode_b64(&frame)),
        raw_media_chip_b64: None,
        status_format: Some(RawStatusFormat::BrotherFbpl8b),
        model_hint,
        series_code: None,
        model_code: None,
        editor_lite: false,
        observed_at: unix_now(),
    }
}

/// Probes a Brother FBPL USB device over its Bulk endpoints.
pub(crate) async fn probe_brother_fbpl(
    handle: &mut dyn UsbDeviceHandle,
    catalog: &AgentCatalog,
    fallback_model_hint: Option<String>,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let device_key = handle.summary().device_key.clone();
    let mut channel = UsbByteChannel::new(handle);
    probe_brother_fbpl_channel(
        &mut channel,
        &device_key,
        catalog,
        fallback_model_hint,
        timeout,
        drain_timeout,
    )
    .await
}

/// Opens an exclusive USB handle for a Brother FBPL printer, runs the job on [`ByteChannel`], and
/// unconditionally closes the handle upon completion or failure.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_fbpl_usb_job(
    manager: &DeviceManager,
    dev: &IdentifiedDevice,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    plan: &BrotherFbplUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if dispatch.total_pages == 0 {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "打印张数无效",
            None,
        );
    }
    if payload.is_empty() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::PayloadInvalid,
            "打印数据为空",
            None,
        );
    }
    if let Err((code, msg)) = validate_optional_range(plan.data, payload.len()) {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if dispatch.expected_media.is_some() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "期望耗材格式不符",
            None,
        );
    }

    let usb_model_confirmed = if dev.confidence == IdentificationConfidence::Confirmed
        && let Some(model) = &dev.catalog_model
    {
        if model.adapter != "brother_fbpl" || !model.model.eq_ignore_ascii_case(&dispatch.model) {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::ModelMismatch,
                "设备型号与所选机型不符",
                None,
            );
        }
        true
    } else {
        false
    };

    let mut handle = match manager.backend().open_exclusive(&dispatch.device_key).await {
        Ok(h) => h,
        Err(err) => {
            return job_pre_start_err(
                dispatch,
                err == UsbError::Busy,
                map_usb_error(&err),
                err.to_string(),
                None,
            );
        }
    };

    let params = BrotherFbplJobParams::from(plan);
    let result = {
        let mut channel = UsbByteChannel::new(handle.as_mut());
        execute_brother_fbpl_job_on_channel(
            manager,
            &mut channel,
            catalog,
            dispatch,
            params,
            usb_model_confirmed,
            payload,
            progress_tx,
        )
        .await
    };
    let _ = handle.close().await;
    result
}

/// Executes a Brother FBPL job over an open [`ByteChannel`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_fbpl_job_on_channel(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    params: BrotherFbplJobParams,
    usb_model_confirmed: bool,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let status_timeout = Duration::from_millis(params.status_timeout_ms.max(100));
    let write_timeout = Duration::from_millis(params.write_timeout_ms.max(100));
    let completion_timeout = Duration::from_millis(params.completion_timeout_ms.max(100));
    let drain_timeout = manager.config().brother_stale_drain_timeout;

    let mut reader = FbplFrameReader::new();

    // 1. Pre-start readiness check via `<ESC>!S` (0 print bytes written).
    let (pre_frame, pre_status) =
        match query_extended_status(channel, &mut reader, status_timeout, drain_timeout).await {
            Ok(res) => res,
            Err(err) => {
                return job_pre_start_err(
                    dispatch,
                    err == ChannelError::Busy,
                    err.to_error_code(),
                    err.to_string(),
                    None,
                );
            }
        };

    if !pre_status.can_print() {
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
            Some(&pre_frame),
        );
    }

    // Verify model via `~!T\r\n` when USB enumeration did not already confirm an exact FBPL model.
    if params.verify_model_on_precheck && !usb_model_confirmed {
        match query_model_name(channel, status_timeout.min(Duration::from_secs(2))).await {
            Ok(Some(reported)) => match refine_brother_fbpl_by_model_str(catalog, &reported) {
                Some(model) if model.model.eq_ignore_ascii_case(&dispatch.model) => {}
                _ => {
                    return job_pre_start_err(
                        dispatch,
                        false,
                        ErrorCode::ModelMismatch,
                        "设备型号与所选机型不符",
                        Some(&pre_frame),
                    );
                }
            },
            Ok(None) => {
                return job_pre_start_err(
                    dispatch,
                    false,
                    ErrorCode::ModelMismatch,
                    "无法确认设备型号",
                    Some(&pre_frame),
                );
            }
            Err(err) => {
                return job_pre_start_err(
                    dispatch,
                    err == ChannelError::Busy,
                    err.to_error_code(),
                    err.to_string(),
                    Some(&pre_frame),
                );
            }
        }
    }

    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::PreCheckPassed,
        0,
        0,
        Some(&pre_frame),
        None,
    );

    // 2. Persist irreversible write-started marker BEFORE byte 0 leaves the host.
    let total_pages = dispatch.total_pages;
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
            Some(&pre_frame),
        );
    }
    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::WritingStarted,
        0,
        total_pages,
        None,
        None,
    );

    // 3. Transmit the complete FBPL command/bitmap stream in chunks.
    let data_bytes = match params.data {
        Some(r) => &payload[r.offset..r.offset + r.len],
        None => payload,
    };
    if let Err(err) = write_chunked(channel, data_bytes, params.chunk_size, write_timeout).await {
        return job_uncertain(
            dispatch,
            0,
            total_pages,
            err.to_error_code(),
            "发送打印数据失败",
            Some(&pre_frame),
        );
    }

    // 4. Poll `<ESC>!S` until active processing transitions back to error-free Normal.
    let started = Instant::now();
    let deadline = started + completion_timeout;
    let mut saw_activity = false;
    let mut last_active_msg: Option<FbplMessageState> = None;
    let mut last_frame = pre_frame;

    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return job_uncertain(
                dispatch,
                0,
                total_pages,
                ErrorCode::DeviceTimeout,
                "等待打印完成超时",
                Some(&last_frame),
            );
        };
        if remaining.is_zero() {
            return job_uncertain(
                dispatch,
                0,
                total_pages,
                ErrorCode::DeviceTimeout,
                "等待打印完成超时",
                Some(&last_frame),
            );
        }

        let poll_timeout = status_timeout.min(remaining);
        let (frame, status) =
            match query_extended_status(channel, &mut reader, poll_timeout, Duration::ZERO).await {
                Ok(res) => res,
                Err(err) => {
                    return job_uncertain(
                        dispatch,
                        0,
                        total_pages,
                        err.to_error_code(),
                        err.to_string(),
                        Some(&last_frame),
                    );
                }
            };
        last_frame = frame;

        if status.is_mid_print_fault() {
            return job_uncertain(
                dispatch,
                0,
                total_pages,
                ErrorCode::DeviceErrorState,
                status.short_error(),
                Some(&frame),
            );
        }
        if status.is_active() {
            if !saw_activity || last_active_msg != Some(status.message) {
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::WaitingHardware,
                    0,
                    total_pages,
                    Some(&frame),
                    None,
                );
                last_active_msg = Some(status.message);
            }
            saw_activity = true;
        } else if saw_activity && status.can_print() {
            emit_progress(
                manager,
                progress_tx,
                dispatch,
                JobPhase::PageConfirmed,
                total_pages,
                total_pages,
                Some(&frame),
                None,
            );
            return JobResult {
                job_id: dispatch.job_id.clone(),
                device_key: dispatch.device_key.clone(),
                outcome: JobOutcome::Completed,
                busy: false,
                confirmed_pages: total_pages,
                transmitted_pages: Some(total_pages),
                total_pages,
                error_code: None,
                message: None,
                final_raw_status_b64: Some(encode_b64(&frame)),
            };
        }

        let quick = !saw_activity && started.elapsed() < manager.config().fbpl_poll_start_window;
        let delay = if quick {
            manager.config().fbpl_poll_start
        } else {
            manager.config().fbpl_poll_steady
        };
        let sleep_for = delay.min(
            deadline
                .checked_duration_since(Instant::now())
                .unwrap_or(Duration::ZERO),
        );
        if !sleep_for.is_zero() {
            tokio::time::sleep(sleep_for).await;
        }
    }
}
