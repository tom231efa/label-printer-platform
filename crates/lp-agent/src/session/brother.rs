//! Transport-independent Brother P-touch (`brother_raster`) session logic shared by USB,
//! Bluetooth Classic (SPP), BLE, and Wi-Fi Direct TCP two-way fallback: read-only `ESC i S`
//! probing and bidirectional per-page job execution consuming automatic 32-byte status
//! notifications.

use crate::{
    channel::{ByteChannel, ChannelError, UsbByteChannel},
    identify::refine_brother_by_status,
    session::{
        DeviceManager, DeviceSlot,
        brother_common::{
            BrotherFrameReader, FRAME_LEN, brother_job_is_pvc_tube, check_brother_pt_completion,
            probe_brother_32b_channel, send_optional_pre_commands, send_optional_trailer,
            write_chunked,
        },
        emit_progress, encode_b64, job_pre_start_err, job_uncertain, map_usb_error,
    },
    usb::{UsbDeviceHandle, UsbError},
};
use lp_agent_proto::{
    AgentCatalog, BrotherBlePlan, BrotherBtClassicPlan, BrotherNotifyMode, BrotherRawStatus,
    BrotherUsbPlan, ByteRange, DeviceProbeResult, ErrorCode, ExpectedMedia, JobDispatch,
    JobOutcome, JobPhase, JobProgress, JobResult, TransportKind,
};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

pub(crate) use crate::session::brother_common::{query_status_readonly, validate_brother_pages};

/// Transport-independent execution parameters for a Brother P-touch raster print job.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BrotherJobParams<'a> {
    pub(crate) pages: &'a [ByteRange],
    pub(crate) chunk_size: usize,
    pub(crate) send_auto_status_enable: bool,
    pub(crate) switch_to_mode_byte: Option<u8>,
    pub(crate) restore_mode_byte: Option<u8>,
    pub(crate) notify_mode: BrotherNotifyMode,
    pub(crate) status_timeout_ms: u64,
    pub(crate) print_timeout_ms: u64,
    pub(crate) post_connect_delay: Duration,
    pub(crate) pre_close_delay: Duration,
    /// Optional bounded grace window after receiving `PrintingCompleted (0x01)` to consume a
    /// trailing `PhaseChange (0x06, Waiting)` frame when present while still allowing 2-frame
    /// network peers (`0x06` + `0x01`, matching LAN direct) to complete without timing out.
    pub(crate) trailing_waiting_grace: Option<Duration>,
}

impl<'a> From<&'a BrotherUsbPlan> for BrotherJobParams<'a> {
    fn from(plan: &'a BrotherUsbPlan) -> Self {
        Self {
            pages: &plan.pages,
            chunk_size: plan.chunk_size,
            send_auto_status_enable: plan.send_auto_status_enable,
            switch_to_mode_byte: plan.switch_to_mode_byte,
            restore_mode_byte: plan.restore_mode_byte,
            notify_mode: plan.notify_mode,
            status_timeout_ms: plan.status_timeout_ms,
            print_timeout_ms: plan.print_timeout_ms,
            post_connect_delay: Duration::ZERO,
            pre_close_delay: Duration::ZERO,
            trailing_waiting_grace: None,
        }
    }
}

impl<'a> From<&'a BrotherBtClassicPlan> for BrotherJobParams<'a> {
    fn from(plan: &'a BrotherBtClassicPlan) -> Self {
        Self {
            pages: &plan.pages,
            chunk_size: plan.chunk_size,
            send_auto_status_enable: plan.send_auto_status_enable,
            switch_to_mode_byte: plan.switch_to_mode_byte,
            restore_mode_byte: plan.restore_mode_byte,
            notify_mode: plan.notify_mode,
            status_timeout_ms: plan.status_timeout_ms,
            print_timeout_ms: plan.print_timeout_ms,
            post_connect_delay: Duration::from_millis(plan.post_connect_delay_ms),
            pre_close_delay: Duration::from_millis(plan.pre_close_delay_ms),
            trailing_waiting_grace: None,
        }
    }
}

impl<'a> From<&'a BrotherBlePlan> for BrotherJobParams<'a> {
    fn from(plan: &'a BrotherBlePlan) -> Self {
        Self {
            pages: &plan.pages,
            chunk_size: plan.chunk_size,
            send_auto_status_enable: plan.send_auto_status_enable,
            switch_to_mode_byte: plan.switch_to_mode_byte,
            restore_mode_byte: plan.restore_mode_byte,
            notify_mode: plan.notify_mode,
            status_timeout_ms: plan.status_timeout_ms,
            print_timeout_ms: plan.print_timeout_ms,
            post_connect_delay: Duration::ZERO,
            pre_close_delay: Duration::ZERO,
            trailing_waiting_grace: None,
        }
    }
}

/// Probes a Brother BLE device over an open GATT [`ByteChannel`].
pub(crate) async fn probe_brother_ble_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    probe_brother_32b_channel(
        channel,
        device_key,
        catalog,
        slot,
        TransportKind::Ble,
        timeout,
        drain_timeout,
    )
    .await
}

/// Probes a Brother Bluetooth Classic device over an open RFCOMM [`ByteChannel`].
pub(crate) async fn probe_brother_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    probe_brother_32b_channel(
        channel,
        device_key,
        catalog,
        slot,
        TransportKind::BtClassic,
        timeout,
        drain_timeout,
    )
    .await
}

/// Probes any 32-byte Brother USB device (`PT`, `QL`, `TD`, `RJ`) over its Bulk handle.
pub(crate) async fn probe_brother(
    handle: &mut dyn UsbDeviceHandle,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let device_key = handle.summary().device_key.clone();
    let mut channel = UsbByteChannel::new(handle);
    probe_brother_32b_channel(
        &mut channel,
        &device_key,
        catalog,
        slot,
        TransportKind::Usb,
        timeout,
        drain_timeout,
    )
    .await
}

pub(crate) async fn execute_brother_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    plan: &BrotherUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let params = BrotherJobParams::from(plan);
    if let Err((code, msg)) =
        validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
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
        execute_brother_job_on_channel(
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

/// Executes a Brother P-touch raster job over an already-opened [`ByteChannel`] (USB or Bluetooth
/// Classic).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_job_on_channel(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    params: BrotherJobParams<'_>,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let status_timeout = Duration::from_millis(params.status_timeout_ms.max(100));
    let print_timeout = Duration::from_millis(params.print_timeout_ms.max(100));
    let drain_timeout = manager.config().brother_stale_drain_timeout;

    if !params.post_connect_delay.is_zero() {
        tokio::time::sleep(params.post_connect_delay).await;
    }

    // 1. Pre-start hardware status check (0 print bytes written).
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

    match refine_brother_by_status(catalog, pre_status.series_code, pre_status.model_code) {
        Some(model)
            if model.adapter == "brother_raster"
                && model.model.eq_ignore_ascii_case(&dispatch.model) => {}
        _ => {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::ModelMismatch,
                "设备型号与所选机型不符",
                Some(&pre_frame),
            );
        }
    }

    if pre_status.has_error() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceErrorState,
            "设备处于异常状态",
            Some(&pre_frame),
        );
    }
    if pre_status.is_busy_phase() {
        return job_pre_start_err(
            dispatch,
            true,
            ErrorCode::DeviceBusyExternal,
            "设备忙碌",
            Some(&pre_frame),
        );
    }
    let is_pvc_tube_job = brother_job_is_pvc_tube(params.pages, payload);
    if let Some(msg) = pre_status.pt_media_precheck_error(is_pvc_tube_job) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceErrorState,
            msg,
            Some(&pre_frame),
        );
    }
    if let Some(ExpectedMedia::Brother(expected)) = &dispatch.expected_media
        && !pre_status.matches_expected_media(expected)
    {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::MediaChanged,
            "装载耗材已变化",
            Some(&pre_frame),
        );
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

    // 2. Persist irreversible write-started marker BEFORE byte 0 or mode mutation.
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

    if let Err((code, msg)) = send_optional_pre_commands(
        channel,
        params.switch_to_mode_byte,
        params.send_auto_status_enable,
        status_timeout,
    )
    .await
    {
        return job_uncertain(
            dispatch,
            0,
            1,
            code,
            msg,
            last_frame.as_ref().map(|f| f.as_slice()),
        );
    }

    // 3. Per-page transmit and bidirectional 3-frame completion confirmation.
    // Never send `ESC i S` while printing!
    let total_pages = params.pages.len();
    for (idx, range) in params.pages.iter().enumerate() {
        let transmitted = idx + 1;
        let page_bytes = &payload[range.offset..range.offset + range.len];
        if let Err(err) = write_chunked(channel, page_bytes, params.chunk_size, print_timeout).await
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
        match wait_brother_page_notifications(
            manager,
            channel,
            &mut reader,
            dispatch,
            &pre_status,
            params.notify_mode,
            is_last_page,
            print_timeout,
            params.trailing_waiting_grace,
            confirmed_pages,
            transmitted,
            progress_tx,
        )
        .await
        {
            Ok((frame, done_status)) => {
                if let Err((code, msg)) =
                    check_brother_pt_completion(&pre_status, &done_status, is_pvc_tube_job)
                {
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

    // 4. Optional post-job command mode restore (e.g. `ESC i a FF` or `ESC i a 03`).
    if let Err((code, msg)) =
        send_optional_trailer(channel, None, params.restore_mode_byte, status_timeout).await
    {
        return job_uncertain(
            dispatch,
            confirmed_pages,
            total_pages,
            code,
            msg,
            last_frame.as_ref().map(|f| f.as_slice()),
        );
    }

    if !params.pre_close_delay.is_zero() {
        tokio::time::sleep(params.pre_close_delay).await;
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

#[allow(clippy::too_many_arguments)]
async fn wait_brother_page_notifications(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    reader: &mut BrotherFrameReader,
    dispatch: &JobDispatch,
    pre_status: &BrotherRawStatus,
    notify_mode: BrotherNotifyMode,
    is_last_page: bool,
    timeout: Duration,
    trailing_waiting_grace: Option<Duration>,
    confirmed_pages: usize,
    transmitted_pages: usize,
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> Result<([u8; FRAME_LEN], BrotherRawStatus), (ErrorCode, String, Option<[u8; FRAME_LEN]>)> {
    let deadline = Instant::now() + timeout;
    let mut saw_printing = false;
    let mut saw_completed = false;
    let mut last_frame: Option<[u8; FRAME_LEN]> = None;

    for _ in 0..256 {
        let (frame, status) = reader
            .next_frame(channel, deadline)
            .await
            .map_err(|err| (err.to_error_code(), err.to_string(), last_frame))?;
        last_frame = Some(frame);

        if status.series_code != pre_status.series_code
            || status.model_code != pre_status.model_code
        {
            return Err((
                ErrorCode::ModelMismatch,
                "打印期间设备型号变化".into(),
                Some(frame),
            ));
        }
        if status.has_error() {
            let msg = if status.is_cover_open() {
                "打印期间舱盖打开"
            } else if status.state_type == 0x04 {
                "打印期间设备关机"
            } else {
                "打印期间设备报错"
            };
            return Err((ErrorCode::DeviceErrorState, msg.into(), Some(frame)));
        }

        match status.state_type {
            0x00 => {} // Stale status-request reply frame; ignore and continue waiting.
            0x05 => {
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
            0x06 => {
                if status.is_printing_phase() {
                    saw_printing = true;
                } else if status.is_waiting_phase() {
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
            }
            0x01 => {
                // Byte 10 of the starting status, not the job width: a dual-bay printer reports
                // its tape slot there while it prints a tube.
                if status.media_width_code != pre_status.media_width_code {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间带宽变化".into(),
                        Some(frame),
                    ));
                }
                saw_completed = true;
                if notify_mode == BrotherNotifyMode::LastPageCompleted && !is_last_page {
                    return Ok((frame, status));
                }
                if let Some(grace) = trailing_waiting_grace {
                    return await_optional_trailing_waiting_frame(
                        channel,
                        reader,
                        pre_status,
                        frame,
                        status,
                        (Instant::now() + grace).min(deadline),
                    )
                    .await;
                }
            }
            _ => {
                return Err((
                    ErrorCode::DeviceIoError,
                    format!("收到未知状态类型 0x{:02X}", status.state_type),
                    Some(frame),
                ));
            }
        }
    }

    Err((
        ErrorCode::DeviceTimeout,
        "未收到打印完成确认".into(),
        last_frame,
    ))
}

/// After `PrintingCompleted (0x01)` arrives on a two-way network link, briefly listens for an
/// optional trailing `PhaseChange (0x06, Waiting)` frame (catching any late fatal error or model
/// mismatch reported on the 3rd frame), while completing cleanly on timeout or peer EOF when a
/// 2-frame peer (`0x06` + `0x01`) omits the 3rd frame.
async fn await_optional_trailing_waiting_frame(
    channel: &mut dyn ByteChannel,
    reader: &mut BrotherFrameReader,
    pre_status: &BrotherRawStatus,
    completed_frame: [u8; FRAME_LEN],
    completed_status: BrotherRawStatus,
    grace_deadline: Instant,
) -> Result<([u8; FRAME_LEN], BrotherRawStatus), (ErrorCode, String, Option<[u8; FRAME_LEN]>)> {
    for _ in 0..8 {
        if Instant::now() >= grace_deadline {
            break;
        }
        match reader.next_frame(channel, grace_deadline).await {
            Ok((frame, status)) => {
                if status.series_code != pre_status.series_code
                    || status.model_code != pre_status.model_code
                {
                    return Err((
                        ErrorCode::ModelMismatch,
                        "打印期间设备型号变化".into(),
                        Some(frame),
                    ));
                }
                if status.has_error() {
                    let msg = if status.is_cover_open() {
                        "打印期间舱盖打开"
                    } else if status.state_type == 0x04 {
                        "打印期间设备关机"
                    } else {
                        "打印期间设备报错"
                    };
                    return Err((ErrorCode::DeviceErrorState, msg.into(), Some(frame)));
                }
                if status.state_type == 0x06 && status.is_waiting_phase() {
                    return Ok((frame, status));
                }
            }
            Err(ChannelError::Timeout | ChannelError::Detached) => break,
            Err(err) => {
                return Err((err.to_error_code(), err.to_string(), Some(completed_frame)));
            }
        }
    }
    Ok((completed_frame, completed_status))
}
