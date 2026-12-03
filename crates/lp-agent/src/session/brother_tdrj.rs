//! Transport-independent Brother TD / RJ (`brother_tdrj` / `td-g-2000`, `td-g-modern`, `rj-g`)
//! session built on [`ByteChannel`].
//!
//! Currently wired for USB (`BrotherTdRjUsbPlan`); channel-independent execution keeps the path
//! open for future Bluetooth Classic SPP support.

use crate::{
    channel::{ByteChannel, ChannelError, UsbByteChannel},
    identify::refine_brother_by_status,
    session::{
        DeviceManager, DeviceSlot,
        brother_common::{
            BrotherFrameReader, FRAME_LEN, query_status_readonly, send_optional_pre_commands,
            send_optional_trailer, validate_brother_pages, validate_optional_range, write_chunked,
        },
        emit_progress, encode_b64, job_pre_start_err, job_uncertain, map_usb_error,
    },
    usb::UsbError,
};
use lp_agent_proto::{
    AgentCatalog, BrotherNotifyMode, BrotherRawStatus, BrotherTdRjUsbPlan, ByteRange, ErrorCode,
    ExpectedMedia, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

const TD_SERIES_CODE: u8 = 0x35;
const RJ_SERIES_CODE: u8 = 0x37;

/// Transport-independent execution parameters for a Brother TD / RJ raster print job.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BrotherTdRjJobParams<'a> {
    pub(crate) pages: &'a [ByteRange],
    pub(crate) job_trailer: Option<ByteRange>,
    pub(crate) chunk_size: usize,
    pub(crate) send_auto_status_enable: bool,
    pub(crate) switch_to_mode_byte: Option<u8>,
    pub(crate) restore_mode_byte: Option<u8>,
    pub(crate) notify_mode: BrotherNotifyMode,
    pub(crate) status_timeout_ms: u64,
    pub(crate) print_timeout_ms: u64,
}

impl<'a> From<&'a BrotherTdRjUsbPlan> for BrotherTdRjJobParams<'a> {
    fn from(plan: &'a BrotherTdRjUsbPlan) -> Self {
        Self {
            pages: &plan.pages,
            job_trailer: plan.job_trailer,
            chunk_size: plan.chunk_size,
            send_auto_status_enable: plan.send_auto_status_enable,
            switch_to_mode_byte: plan.switch_to_mode_byte,
            restore_mode_byte: plan.restore_mode_byte,
            notify_mode: plan.notify_mode,
            status_timeout_ms: plan.status_timeout_ms,
            print_timeout_ms: plan.print_timeout_ms,
        }
    }
}

/// Opens an exclusive USB handle for a Brother TD / RJ printer, runs the job on [`ByteChannel`],
/// and unconditionally closes the handle upon completion or failure.
pub(crate) async fn execute_brother_tdrj_usb_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    plan: &BrotherTdRjUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let params = BrotherTdRjJobParams::from(plan);
    if let Err((code, msg)) =
        validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if let Err((code, msg)) = validate_optional_range(params.job_trailer, payload.len()) {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if matches!(
        &dispatch.expected_media,
        Some(
            ExpectedMedia::Brother(_)
                | ExpectedMedia::Epson(_)
                | ExpectedMedia::BrotherQl(_)
                | ExpectedMedia::BrotherQl2(_)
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
        execute_brother_tdrj_job_on_channel(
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

/// Executes a Brother TD / RJ print job over an open [`ByteChannel`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_tdrj_job_on_channel(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    params: BrotherTdRjJobParams<'_>,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let status_timeout = Duration::from_millis(params.status_timeout_ms.max(100));
    let print_timeout = Duration::from_millis(params.print_timeout_ms.max(100));
    let drain_timeout = manager.config().brother_stale_drain_timeout;

    // 1. Pre-start hardware status check (0 print bytes written).
    // TD / RJ printers have no physical roll sensor, so `media_type == 0x00` is normal/ready.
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

    if !matches!(pre_status.series_code, TD_SERIES_CODE | RJ_SERIES_CODE) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备型号与所选机型不符",
            Some(&pre_frame),
        );
    }
    let matched_model =
        match refine_brother_by_status(catalog, pre_status.series_code, pre_status.model_code) {
            Some(model)
                if model.adapter == "brother_tdrj"
                    && model.model.eq_ignore_ascii_case(&dispatch.model) =>
            {
                model
            }
            _ => {
                return job_pre_start_err(
                    dispatch,
                    false,
                    ErrorCode::ModelMismatch,
                    "设备型号与所选机型不符",
                    Some(&pre_frame),
                );
            }
        };

    let valid_country = pre_status.country_code == 0x30
        || (matched_model.protocol_family.as_deref() == Some("td-g-modern")
            && matches!(pre_status.country_code, 0x31 | 0x32));
    if !valid_country {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceIoError,
            "设备状态数据无效",
            Some(&pre_frame),
        );
    }

    if let Some(ExpectedMedia::BrotherTdRj(expected)) = &dispatch.expected_media
        && !pre_status.matches_expected_tdrj(expected)
    {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备型号与所选机型不符",
            Some(&pre_frame),
        );
    }

    if pre_status.has_tdrj_fatal_error() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceErrorState,
            tdrj_pre_start_error_msg(&pre_status),
            Some(&pre_frame),
        );
    }
    if pre_status.is_tdrj_busy() {
        return job_pre_start_err(
            dispatch,
            true,
            ErrorCode::DeviceBusyExternal,
            "设备忙碌",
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

    // 3. Per-page transmit and bidirectional completion confirmation.
    // Never send `ESC i S` while printing.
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
        match wait_tdrj_page_notifications(
            manager,
            channel,
            &mut reader,
            dispatch,
            pre_status.series_code,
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
            Ok((frame, _status)) => {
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

    // 4. Post-job mode restore trailer (e.g. `1B 69 61 FF` on `td-g-modern` and `rj-g`),
    // strictly after every page is confirmed complete.
    let trailer_slice = params
        .job_trailer
        .map(|r| &payload[r.offset..r.offset + r.len]);
    if let Err((code, msg)) = send_optional_trailer(
        channel,
        trailer_slice,
        params.restore_mode_byte,
        status_timeout,
    )
    .await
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

fn tdrj_pre_start_error_msg(status: &BrotherRawStatus) -> &'static str {
    if status.is_cover_open() {
        "舱盖未关"
    } else if status.error_1 & 0x01 != 0 {
        "未装耗材"
    } else if status.error_1 & 0x02 != 0 {
        "耗材已用尽"
    } else if status.error_1 & 0x04 != 0 {
        "切刀故障"
    } else if status.error_1 & 0x08 != 0 {
        "电池电量耗尽"
    } else if status.error_1 & 0x20 != 0 || status.state_type == 0x04 {
        "设备已关机"
    } else if status.error_2 & 0x20 != 0 {
        "打印头过热"
    } else if status.error_2 & 0x40 != 0 {
        "进纸失败或无纸"
    } else {
        "设备处于异常状态"
    }
}

#[allow(clippy::too_many_arguments)]
async fn wait_tdrj_page_notifications(
    manager: &DeviceManager,
    channel: &mut dyn ByteChannel,
    reader: &mut BrotherFrameReader,
    dispatch: &JobDispatch,
    expected_series_code: u8,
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

    for _ in 0..256 {
        let (frame, status) = reader
            .next_frame(channel, deadline)
            .await
            .map_err(|err| (err.to_error_code(), err.to_string(), last_frame))?;
        last_frame = Some(frame);

        if status.series_code != expected_series_code || status.model_code != expected_model_code {
            return Err((
                ErrorCode::ModelMismatch,
                "打印期间设备型号变化".into(),
                Some(frame),
            ));
        }
        if status.has_error() || status.notification_number == 0x01 {
            let msg = if status.is_cover_open() {
                "打印期间舱盖打开"
            } else if status.state_type == 0x04 || status.error_1 & 0x20 != 0 {
                "打印期间设备关机"
            } else {
                "打印期间设备报错"
            };
            return Err((ErrorCode::DeviceErrorState, msg.into(), Some(frame)));
        }
        if !matches!(
            status.notification_number,
            0x00 | 0x02 | 0x03 | 0x04 | 0x05 | 0x07
        ) {
            return Err((
                ErrorCode::DeviceErrorState,
                "打印期间设备报错".into(),
                Some(frame),
            ));
        }

        match status.state_type {
            0x00 => {
                // Stale reply frame; keep waiting for automatic notifications.
            }
            0x05 => {
                // Non-fatal notifications: cover closed (0x02), cooling (0x03/0x04),
                // waiting for peel/linerless cut (0x05), paused (0x07).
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
            0x06 => match (status.phase_type, status.phase_number) {
                (0x01, 0x0000) => {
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
