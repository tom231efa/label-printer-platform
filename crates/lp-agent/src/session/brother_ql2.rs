//! Transport-independent Brother next-generation QL2 (`brother_ql2` / `ql2-bson`) session built on
//! [`ByteChannel`].
//!
//! Currently wired for USB (`BrotherQl2UsbPlan`):
//! - Read-only probe: 32-byte `ESC i S` status + best-effort DC1 media-chip query
//!   (`1B 69 11 49 4C 00 00 00` -> 5-byte DC1 header `49 4C <res> <len_u16_le>` + BSON payload).
//! - Print session: pre-start status/media/capability check (0 bytes written -> `PreStartFailed`),
//!   write-journal durability boundary, 10 KiB Bulk-OUT chunked transmission, bidirectional
//!   notification completion (`PhaseChange(0x01, 0x0000|0x0014)` -> `PrintingCompleted(0x01)` ->
//!   `PhaseChange(0x00, 0x0000)`), and strict rule against sending `ESC i S` mid-print.
//! - Cancel: `661 * 0x00 + 1B 69 18`.

use crate::{
    channel::{ByteChannel, ChannelError, ChannelResult, UsbByteChannel, write_all},
    identify::refine_brother_by_status,
    session::{
        DeviceManager, DeviceSlot,
        brother_common::{
            BrotherFrameReader, CHANNEL_READ_SIZE, FRAME_LEN, query_status_readonly,
            validate_brother_pages, write_chunked,
        },
        cancel_err, emit_progress, encode_b64, job_pre_start_err, job_uncertain, map_usb_error,
        probe_err,
    },
    state::unix_now,
    usb::{UsbDeviceHandle, UsbError},
};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    AgentCatalog, BrotherNotifyMode, BrotherQl2UsbPlan, BrotherRawStatus, ByteRange,
    DeviceCancelResult, DeviceProbeResult, ErrorCode, ExpectedMedia, JobDispatch, JobOutcome,
    JobPhase, JobProgress, JobResult, QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_DC1_HEADER_LEN,
    QL2_MEDIA_CHIP_REQUEST, QL2_SERIES_CODE, RawStatusFormat, parse_brother_status,
    parse_ql2_dc1_header, ql2_cancel_command,
};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

const MAX_NOTIFICATION_FRAMES_PER_PAGE: usize = 1_024;
const MAX_CHIP_TIMEOUT: Duration = Duration::from_secs(10);

/// Transport-independent execution parameters for a Brother QL2 (`ql2-bson`) print job.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BrotherQl2JobParams<'a> {
    pub(crate) pages: &'a [ByteRange],
    pub(crate) chunk_size: usize,
    pub(crate) notify_mode: BrotherNotifyMode,
    pub(crate) status_timeout_ms: u64,
    pub(crate) write_timeout_ms: u64,
    pub(crate) print_timeout_ms: u64,
}

impl<'a> From<&'a BrotherQl2UsbPlan> for BrotherQl2JobParams<'a> {
    fn from(plan: &'a BrotherQl2UsbPlan) -> Self {
        Self {
            pages: &plan.pages,
            chunk_size: plan.chunk_size,
            notify_mode: plan.notify_mode,
            status_timeout_ms: plan.status_timeout_ms,
            write_timeout_ms: plan.write_timeout_ms,
            print_timeout_ms: plan.print_timeout_ms,
        }
    }
}

/// Probes a Brother QL2 USB printer: 32-byte `ESC i S` status plus best-effort DC1 media-chip read.
pub(crate) async fn probe_brother_ql2(
    handle: &mut dyn UsbDeviceHandle,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let device_key = handle.summary().device_key.clone();
    let mut channel = UsbByteChannel::new(handle);
    probe_brother_ql2_channel(
        &mut channel,
        &device_key,
        catalog,
        slot,
        timeout,
        drain_timeout,
    )
    .await
}

/// Probes a Brother QL2 device over any [`ByteChannel`].
pub(crate) async fn probe_brother_ql2_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let (frame, status) = match query_status_readonly(channel, slot, timeout, drain_timeout).await {
        Ok(res) => res,
        Err(err) => return probe_err(device_key, err.to_error_code(), err.to_string()),
    };

    if status.series_code == QL2_SERIES_CODE && status.country_code != 0x30 {
        return probe_err(device_key, ErrorCode::DeviceIoError, "设备状态数据无效");
    }

    let Some(model) = refine_brother_by_status(catalog, status.series_code, status.model_code)
    else {
        return DeviceProbeResult {
            device_key: device_key.to_owned(),
            ok: false,
            error_code: Some(ErrorCode::DeviceNotWhitelisted),
            error_message: Some("设备型号不在白名单内".into()),
            raw_status_b64: Some(encode_b64(&frame)),
            raw_media_chip_b64: None,
            status_format: Some(RawStatusFormat::Brother32b),
            model_hint: None,
            series_code: Some(status.series_code),
            model_code: Some(status.model_code),
            editor_lite: false,
            observed_at: unix_now(),
        };
    };

    let raw_media_chip_b64 = if should_query_media_chip(&status) {
        let chip_timeout = timeout.min(MAX_CHIP_TIMEOUT);
        query_media_chip_readonly(channel, chip_timeout)
            .await
            .ok()
            .flatten()
            .map(|bytes| encode_b64(&bytes))
    } else {
        None
    };

    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(encode_b64(&frame)),
        raw_media_chip_b64,
        status_format: Some(RawStatusFormat::Brother32b),
        model_hint: Some(model.model),
        series_code: Some(status.series_code),
        model_code: Some(status.model_code),
        editor_lite: false,
        observed_at: unix_now(),
    }
}

/// Validates QL2 `country_code` and attaches a best-effort DC1 media-chip frame to a successful
/// generic Brother USB probe whose 32-byte status turned out to have `series_code == 0x44`.
pub(crate) async fn attach_media_chip_to_probe(
    handle: &mut dyn UsbDeviceHandle,
    res: &mut DeviceProbeResult,
    timeout: Duration,
) {
    let mut channel = UsbByteChannel::new(handle);
    attach_media_chip_to_probe_channel(&mut channel, res, timeout).await;
}

/// Channel-independent version of [`attach_media_chip_to_probe`] for USB and Bluetooth Classic.
pub(crate) async fn attach_media_chip_to_probe_channel(
    channel: &mut dyn ByteChannel,
    res: &mut DeviceProbeResult,
    timeout: Duration,
) {
    if !res.ok || res.series_code != Some(QL2_SERIES_CODE) || res.raw_media_chip_b64.is_some() {
        return;
    }
    let Some(raw) = res
        .raw_status_b64
        .as_deref()
        .and_then(|b64| BASE64.decode(b64).ok())
    else {
        return;
    };
    let Ok(status) = parse_brother_status(&raw) else {
        return;
    };
    if status.country_code != 0x30 {
        *res = probe_err(
            &res.device_key,
            ErrorCode::DeviceIoError,
            "设备状态数据无效",
        );
        return;
    }
    if !should_query_media_chip(&status) {
        return;
    }
    let chip_timeout = timeout.min(MAX_CHIP_TIMEOUT);
    if let Ok(Some(bytes)) = query_media_chip_readonly(channel, chip_timeout).await {
        res.raw_media_chip_b64 = Some(encode_b64(&bytes));
    }
}

const fn should_query_media_chip(status: &BrotherRawStatus) -> bool {
    status.series_code == QL2_SERIES_CODE
        && status.media_type != 0x00
        && !status.has_ql2_fatal_error()
        && !status.is_ql2_busy()
}

/// Sends `1B 69 11 49 4C 00 00 00` and reads the complete DC1 + BSON response frame (`49 4C
/// <00|01> <len_u16_le> + <len>` bytes), handling split USB reads and resynchronizing past any
/// stray prefix bytes. Returns `Ok(None)` when the printer reports DC1 error (`0x01`).
pub(crate) async fn query_media_chip_readonly(
    channel: &mut dyn ByteChannel,
    timeout: Duration,
) -> ChannelResult<Option<Vec<u8>>> {
    let deadline = Instant::now() + timeout;
    write_all(channel, &QL2_MEDIA_CHIP_REQUEST, timeout).await?;

    let mut buf = Vec::with_capacity(256);
    loop {
        if let Some(outcome) = extract_dc1_frame(&mut buf) {
            return Ok(outcome);
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        let chunk = channel.read(CHANNEL_READ_SIZE, remaining).await?;
        if !chunk.is_empty() {
            buf.extend_from_slice(&chunk);
            if buf.len() > 8192 {
                return Err(ChannelError::Io("耗材芯片响应异常".into()));
            }
        }
    }
}

fn extract_dc1_frame(buf: &mut Vec<u8>) -> Option<Option<Vec<u8>>> {
    loop {
        if buf.len() < 2 {
            return None;
        }
        if buf[0] != QL2_DC1_CMD1 || buf[1] != QL2_DC1_CMD2 {
            if let Some(pos) = buf[1..]
                .windows(2)
                .position(|w| w[0] == QL2_DC1_CMD1 && w[1] == QL2_DC1_CMD2)
            {
                buf.drain(..=pos);
            } else if *buf.last().unwrap_or(&0) == QL2_DC1_CMD1 {
                let keep = buf.len() - 1;
                buf.drain(..keep);
                return None;
            } else {
                buf.clear();
                return None;
            }
        }
        if buf.len() < QL2_DC1_HEADER_LEN {
            return None;
        }
        match parse_ql2_dc1_header(&buf[..QL2_DC1_HEADER_LEN]) {
            Ok(hdr) => {
                let total = QL2_DC1_HEADER_LEN + usize::from(hdr.payload_len);
                if buf.len() < total {
                    return None;
                }
                let frame: Vec<u8> = buf.drain(..total).collect();
                if hdr.ok && hdr.payload_len > 0 {
                    return Some(Some(frame));
                }
                return Some(None);
            }
            Err(_) => {
                buf.drain(..1);
            }
        }
    }
}

/// Sends the official QL2 cancel sequence (`661 * 0x00 + 1B 69 18`) over USB and unconditionally
/// closes the exclusive handle afterwards.
pub(crate) async fn cancel_brother_ql2_usb(
    manager: &DeviceManager,
    device_key: &str,
    timeout: Duration,
) -> DeviceCancelResult {
    let mut handle = match manager.backend().open_exclusive(device_key).await {
        Ok(h) => h,
        Err(err) => return cancel_err(device_key, map_usb_error(&err), err.to_string()),
    };
    let result = {
        let mut channel = UsbByteChannel::new(handle.as_mut());
        cancel_brother_ql2_channel(&mut channel, device_key, timeout).await
    };
    let _ = handle.close().await;
    result
}

/// Sends the official QL2 cancel sequence (`661 * 0x00 + 1B 69 18`) over an open [`ByteChannel`].
pub(crate) async fn cancel_brother_ql2_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    timeout: Duration,
) -> DeviceCancelResult {
    let cmd = ql2_cancel_command();
    match write_all(channel, &cmd, timeout).await {
        Ok(()) => DeviceCancelResult {
            device_key: device_key.to_owned(),
            ok: true,
            error_code: None,
            error_message: None,
        },
        Err(err) => cancel_err(device_key, err.to_error_code(), err.to_string()),
    }
}

/// Opens an exclusive USB handle for a Brother QL2 printer, runs the job on [`ByteChannel`], and
/// unconditionally closes the handle upon completion or failure.
pub(crate) async fn execute_brother_ql2_usb_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    plan: &BrotherQl2UsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let params = BrotherQl2JobParams::from(plan);
    if let Err((code, msg)) =
        validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if matches!(
        &dispatch.expected_media,
        Some(
            ExpectedMedia::Brother(_)
                | ExpectedMedia::Epson(_)
                | ExpectedMedia::BrotherQl(_)
                | ExpectedMedia::BrotherTdRj(_)
                | ExpectedMedia::BrotherVc500w(_)
        )
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "期望耗材格式不符",
            None,
        );
    }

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

    let result = {
        let mut channel = UsbByteChannel::new(handle.as_mut());
        execute_brother_ql2_job_on_channel(
            manager,
            &mut channel,
            slot,
            catalog,
            dispatch,
            params,
            payload,
            progress_tx,
        )
        .await
    };
    let _ = handle.close().await;
    result
}

/// Executes a Brother QL2 (`ql2-bson`) print job over an open [`ByteChannel`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_ql2_job_on_channel(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    params: BrotherQl2JobParams<'_>,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let status_timeout = Duration::from_millis(params.status_timeout_ms.max(100));
    let write_timeout = Duration::from_millis(params.write_timeout_ms.max(100));
    let print_timeout = Duration::from_millis(params.print_timeout_ms.max(100));
    let drain_timeout = manager.config().brother_stale_drain_timeout;

    // 1. Pre-start hardware status, loaded roll, and Mode 9 / two-color check (0 print bytes written).
    let (pre_frame, pre_status) =
        match query_status_readonly(channel, slot, status_timeout, drain_timeout).await {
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

    if let Err((busy, code, msg)) = validate_ql2_pre_start(&pre_status, catalog, dispatch) {
        return job_pre_start_err(dispatch, busy, code, msg, Some(&pre_frame));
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

    // 2. Persist irreversible write-started marker BEFORE byte 0 reaches the printer.
    if let Err(err) = manager.journal().mark_writing_started(
        &dispatch.job_id,
        dispatch.transport,
        &dispatch.device_key,
        dispatch.total_pages,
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
        1,
        None,
        None,
    );

    let mut reader = BrotherFrameReader::new();
    let mut confirmed_pages: usize = 0;
    let mut last_frame: Option<[u8; FRAME_LEN]> = Some(pre_frame);

    // 3. Per-page 10 KiB chunked transmit + bidirectional automatic notifications.
    // Strict QL2 rule: never send `ESC i S` after writing print data begins.
    let total_pages = params.pages.len();
    for (idx, range) in params.pages.iter().enumerate() {
        let transmitted = idx + 1;
        let page_bytes = &payload[range.offset..range.offset + range.len];
        if let Err(err) = write_chunked(channel, page_bytes, params.chunk_size, write_timeout).await
        {
            return job_uncertain(
                dispatch,
                confirmed_pages,
                transmitted,
                err.to_error_code(),
                format!("第 {transmitted}/{total_pages} 张发送失败"),
                last_frame.as_ref().map(|f| f.as_slice()),
            );
        }

        let is_last_page = transmitted == total_pages;
        match wait_ql2_page_notifications(
            manager,
            channel,
            &mut reader,
            dispatch,
            pre_status.model_code,
            params.notify_mode,
            is_last_page,
            print_timeout,
            confirmed_pages,
            transmitted,
            progress_tx,
        )
        .await
        {
            Ok((frame, done_status)) => {
                if !pre_status.same_ql2_media(&done_status) {
                    let (code, msg) = if done_status.media_type == 0x00 {
                        (ErrorCode::DeviceErrorState, "未装标签卷")
                    } else {
                        (ErrorCode::MediaChanged, "装载耗材已变化")
                    };
                    return job_uncertain(
                        dispatch,
                        confirmed_pages,
                        transmitted,
                        code,
                        msg,
                        Some(&frame),
                    );
                }
                confirmed_pages = transmitted;
                last_frame = Some(frame);
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::PageConfirmed,
                    confirmed_pages,
                    transmitted,
                    Some(&frame),
                    None,
                );
            }
            Err((code, msg, observed)) => {
                if let Some(frame) = observed {
                    last_frame = Some(frame);
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    code,
                    msg,
                    last_frame.as_ref().map(|f| f.as_slice()),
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
        final_raw_status_b64: last_frame.as_ref().map(|f| encode_b64(f)),
    }
}

fn validate_ql2_pre_start(
    status: &BrotherRawStatus,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
) -> Result<(), (bool, ErrorCode, &'static str)> {
    if status.series_code != QL2_SERIES_CODE {
        return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符"));
    }
    if status.country_code != 0x30 {
        return Err((false, ErrorCode::DeviceIoError, "设备状态数据无效"));
    }
    match refine_brother_by_status(catalog, status.series_code, status.model_code) {
        Some(model)
            if model.adapter == "brother_ql2"
                && model.model.eq_ignore_ascii_case(&dispatch.model) => {}
        _ => return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符")),
    }
    if status.has_ql2_fatal_error() {
        return Err((
            false,
            ErrorCode::DeviceErrorState,
            ql2_pre_start_error_msg(status),
        ));
    }
    if status.is_ql2_busy() {
        return Err((true, ErrorCode::DeviceBusyExternal, "设备忙碌"));
    }
    if status.media_type == 0x00 {
        return Err((false, ErrorCode::DeviceErrorState, "未装标签卷"));
    }
    if status.ql2_media_kind().is_none() {
        return Err((false, ErrorCode::DeviceErrorState, "未识别标签卷"));
    }
    if let Some(ExpectedMedia::BrotherQl2(expected)) = &dispatch.expected_media {
        if !status.matches_expected_ql2_roll(expected) {
            return Err((false, ErrorCode::MediaChanged, "装载耗材已变化"));
        }
        if expected.require_two_color
            && status.text_color != 0x00
            && !status.ql2_is_two_color_roll()
        {
            return Err((false, ErrorCode::MediaChanged, "未装黑红卷"));
        }
        if let Some(expected_color) = expected.expected_color_mode_code
            && status.text_color != expected_color
        {
            let msg = if expected.require_two_color && !status.ql2_is_two_color_roll() {
                "未装黑红卷"
            } else {
                "装载耗材已变化"
            };
            return Err((false, ErrorCode::MediaChanged, msg));
        }
        if expected.require_mode9 && !status.ql2_supports_mode9() {
            return Err((false, ErrorCode::DeviceErrorState, "设备不支持当前压缩模式"));
        }
    }
    Ok(())
}

fn ql2_pre_start_error_msg(status: &BrotherRawStatus) -> &'static str {
    if status.error_2 & 0x10 != 0 || status.notification_number == 0x01 {
        "舱盖未关"
    } else if status.error_1 & 0x01 != 0 {
        "未装标签卷"
    } else if status.error_1 & 0x02 != 0 {
        "标签已用完"
    } else if status.error_1 & 0x04 != 0 {
        "切刀故障"
    } else if status.error_1 & 0x20 != 0 || status.state_type == 0x04 {
        "设备已关机"
    } else if status.state_type == 0x03 {
        "设备离线"
    } else if status.error_2 & 0x01 != 0 {
        "请更换标签卷"
    } else if status.error_2 & 0x20 != 0 {
        "打印头过热"
    } else if status.error_2 & 0x40 != 0 {
        "无法进纸或无纸"
    } else if status.extended_error == 0x23 {
        "耗材不支持黑红"
    } else if status.extended_error == 0x24 {
        "耗材不支持黑白"
    } else if status.extended_error == 0x21 {
        "不支持该标签卷"
    } else if status.extended_error == 0x26 {
        "进纸异常或卡纸"
    } else {
        "设备处于异常状态"
    }
}

#[allow(clippy::too_many_arguments)]
async fn wait_ql2_page_notifications(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    reader: &mut BrotherFrameReader,
    dispatch: &JobDispatch,
    expected_model_code: u8,
    notify_mode: BrotherNotifyMode,
    is_last_page: bool,
    timeout: Duration,
    confirmed_pages: usize,
    transmitted_pages: usize,
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> Result<([u8; FRAME_LEN], BrotherRawStatus), (ErrorCode, String, Option<[u8; FRAME_LEN]>)> {
    let deadline = Instant::now() + timeout;
    let mut saw_printing = false;
    let mut saw_completed = false;
    let mut last_frame: Option<[u8; FRAME_LEN]> = None;

    for _ in 0..MAX_NOTIFICATION_FRAMES_PER_PAGE {
        let (frame, status) = reader
            .next_frame(channel, deadline)
            .await
            .map_err(|err| (err.to_error_code(), err.to_string(), last_frame))?;
        last_frame = Some(frame);

        if status.series_code != QL2_SERIES_CODE || status.model_code != expected_model_code {
            return Err((
                ErrorCode::ModelMismatch,
                "打印期间设备型号变化".into(),
                Some(frame),
            ));
        }
        if status.country_code != 0x30 {
            return Err((
                ErrorCode::DeviceIoError,
                "设备状态数据无效".into(),
                Some(frame),
            ));
        }
        if status.has_ql2_mid_print_error() {
            let msg = if status.error_2 & 0x10 != 0 || status.notification_number == 0x01 {
                "打印期间舱盖打开"
            } else if status.state_type == 0x04 || status.error_1 & 0x20 != 0 {
                "打印期间设备关机"
            } else if status.state_type == 0x03 {
                "打印期间设备离线"
            } else {
                "打印期间设备报错"
            };
            return Err((ErrorCode::DeviceErrorState, msg.into(), Some(frame)));
        }

        match status.state_type {
            0x00 => {
                // Stale query reply; ignore and keep waiting for automatic notifications.
            }
            0x05 => match status.notification_number {
                0x00 | 0x02 => {}
                0x03..=0x07 | 0x0B | 0x0C => {
                    emit_progress(
                        manager,
                        progress_tx,
                        dispatch,
                        JobPhase::WaitingHardware,
                        confirmed_pages,
                        transmitted_pages,
                        Some(&frame),
                        None,
                    );
                }
                _ => {
                    return Err((
                        ErrorCode::DeviceErrorState,
                        "打印期间设备报错".into(),
                        Some(frame),
                    ));
                }
            },
            0x06 => match (status.phase_type, status.phase_number) {
                (0x01, 0x0000) | (0x01, 0x0014) => {
                    saw_printing = true;
                }
                (0x00, 0x0000) => {
                    let done = match notify_mode {
                        BrotherNotifyMode::ThreeFramePerPage => saw_completed,
                        BrotherNotifyMode::LastPageCompleted => {
                            if is_last_page {
                                saw_completed
                            } else {
                                saw_completed || saw_printing
                            }
                        }
                    };
                    if done {
                        return Ok((frame, status));
                    }
                }
                _ => {
                    return Err((ErrorCode::DeviceIoError, "设备状态异常".into(), Some(frame)));
                }
            },
            0x01 => {
                saw_completed = true;
                if notify_mode == BrotherNotifyMode::LastPageCompleted && !is_last_page {
                    return Ok((frame, status));
                }
            }
            _ => {
                return Err((ErrorCode::DeviceIoError, "设备状态异常".into(), Some(frame)));
            }
        }
    }

    Err((
        ErrorCode::DeviceTimeout,
        "未收到打印完成确认".into(),
        last_frame,
    ))
}
