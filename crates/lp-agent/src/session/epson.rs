//! Epson LabelWorks USB session logic: EP0 out-of-band status/ownership/soft-reset,
//! read-only probe, and chunked Bulk-OUT print job execution (`PageCounter` & `StatusMotionOnly`).

use crate::{
    identify::IdentifiedDevice,
    session::{
        DeviceManager, SessionConfig, emit_progress, encode_b64,
        epson_common::{
            EpsonGroupCompletion, same_epson_media, validate_epson_groups, validate_epson_pre_start,
        },
        job_pre_start_err, job_uncertain, map_usb_error, probe_err,
    },
    state::unix_now,
    usb::{ControlRequest, UsbDeviceHandle, UsbError, UsbResult, bulk_write_all},
};
use lp_agent_proto::{
    DeviceProbeResult, EpsonEp0Recipient, EpsonRawStatus, EpsonStatusLayoutKind, EpsonUsbPlan,
    ErrorCode, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
    parse_epson_status_by_len,
};
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

const CONTROL_IO_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) async fn read_epson_status(
    handle: &mut dyn UsbDeviceHandle,
    status_length: u8,
    recipient: EpsonEp0Recipient,
    timeout: Duration,
) -> Result<(Vec<u8>, EpsonRawStatus), (ErrorCode, String)> {
    let raw = handle
        .control_transfer(
            ControlRequest::EpsonVendorGet {
                request: 0x01,
                value: 0,
                length: u16::from(status_length),
                recipient,
            },
            timeout,
        )
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()))?;
    let parsed = parse_epson_status_by_len(status_length, &raw)
        .map_err(|e| (ErrorCode::DeviceIoError, e.to_string()))?;
    Ok((raw, parsed))
}

pub(super) async fn epson_ownership(
    handle: &mut dyn UsbDeviceHandle,
    cmd: u8,
    recipient: EpsonEp0Recipient,
    timeout: Duration,
) -> Result<(), (ErrorCode, String, bool)> {
    let reply = handle
        .control_transfer(
            ControlRequest::EpsonVendorGet {
                request: cmd,
                value: 0,
                length: 3,
                recipient,
            },
            timeout,
        )
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string(), e == UsbError::Busy))?;
    if reply.len() < 2 {
        return Err((ErrorCode::DeviceIoError, "占锁响应长度异常".into(), false));
    }
    if reply[1] != 0 {
        return Err((ErrorCode::DeviceBusyExternal, "设备正被占用".into(), true));
    }
    Ok(())
}

pub(super) async fn soft_reset_and_wait_port(
    handle: &mut dyn UsbDeviceHandle,
    port_ready_timeout: Duration,
    poll_interval: Duration,
) -> UsbResult<()> {
    handle
        .control_transfer(ControlRequest::PrinterSoftReset, CONTROL_IO_TIMEOUT)
        .await?;
    let deadline = Instant::now() + port_ready_timeout;
    loop {
        let status = handle
            .control_transfer(ControlRequest::PrinterGetPortStatus, CONTROL_IO_TIMEOUT)
            .await?;
        if status.first().is_some_and(|b| b & 0x10 != 0) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(UsbError::Timeout);
        }
        tokio::time::sleep(poll_interval).await;
    }
}

pub(crate) async fn probe_epson(
    handle: &mut dyn UsbDeviceHandle,
    device_key: &str,
    status_length: u8,
    model_hint: Option<String>,
    recipient: EpsonEp0Recipient,
    timeout: Duration,
) -> DeviceProbeResult {
    let Some(layout) = EpsonStatusLayoutKind::from_length(status_length) else {
        return probe_err(device_key, ErrorCode::InvalidRequest, "不支持该状态长度");
    };
    let (raw, _status) = match read_epson_status(handle, status_length, recipient, timeout).await {
        Ok(res) => res,
        Err((code, msg)) => return probe_err(device_key, code, msg),
    };
    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(encode_b64(&raw)),
        raw_media_chip_b64: None,
        status_format: Some(layout.raw_format()),
        model_hint,
        series_code: None,
        model_code: None,
        editor_lite: false,
        observed_at: unix_now(),
    }
}

pub(crate) async fn execute_epson_job(
    manager: &DeviceManager,
    dev: &IdentifiedDevice,
    dispatch: &JobDispatch,
    plan: &EpsonUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if EpsonStatusLayoutKind::from_length(plan.status_length).is_none() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "无效的状态长度配置",
            None,
        );
    }
    if let Err((code, msg)) =
        validate_epson_groups(&plan.groups, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if let Some(model) = &dev.catalog_model
        && !model.model.eq_ignore_ascii_case(&dispatch.model)
    {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备型号与所选机型不符",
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

    let result = execute_epson_job_open(
        manager,
        handle.as_mut(),
        dispatch,
        plan,
        payload,
        progress_tx,
    )
    .await;
    let _ = handle.close().await;
    result
}

async fn execute_epson_job_open(
    manager: &DeviceManager,
    handle: &mut dyn UsbDeviceHandle,
    dispatch: &JobDispatch,
    plan: &EpsonUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let cfg = manager.config();
    let recipient = plan.ep0_recipient.unwrap_or(cfg.default_ep0_recipient);
    let control_timeout = cfg.default_probe_timeout;

    let (pre_raw, pre_status) =
        match read_epson_status(handle, plan.status_length, recipient, control_timeout).await {
            Ok(res) => res,
            Err((code, msg)) => return job_pre_start_err(dispatch, false, code, msg, None),
        };
    if let Err((code, busy, msg)) =
        validate_epson_pre_start(&pre_status, dispatch.expected_media.as_ref())
    {
        return job_pre_start_err(dispatch, busy, code, msg, Some(&pre_raw));
    }

    // Ownership lock is used ONLY on 20B / 22B / 78B models; never sent on 8B / 12B models.
    let mut ownership_held = false;
    if plan.use_ownership_lock {
        if let Err((code, msg, busy)) =
            epson_ownership(handle, 0x02, recipient, control_timeout).await
        {
            return job_pre_start_err(dispatch, busy, code, msg, Some(&pre_raw));
        }
        ownership_held = true;
        if let Err((code, msg, busy)) =
            epson_ownership(handle, 0x04, recipient, control_timeout).await
        {
            let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
            return job_pre_start_err(dispatch, busy, code, msg, Some(&pre_raw));
        }
    }

    let port_timeout = Duration::from_millis(plan.port_ready_timeout_ms.max(50));
    if let Err(err) =
        soft_reset_and_wait_port(handle, port_timeout, cfg.epson_port_poll_interval).await
    {
        if ownership_held {
            let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
        }
        return job_pre_start_err(
            dispatch,
            false,
            map_usb_error(&err),
            err.to_string(),
            Some(&pre_raw),
        );
    }

    let (mut cur_raw, mut cur_status) =
        match read_epson_status(handle, plan.status_length, recipient, control_timeout).await {
            Ok(res) => res,
            Err((code, msg)) => {
                if ownership_held {
                    let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
                }
                return job_pre_start_err(dispatch, false, code, msg, Some(&pre_raw));
            }
        };
    if let Err((code, busy, msg)) =
        validate_epson_pre_start(&cur_status, dispatch.expected_media.as_ref())
    {
        if ownership_held {
            let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
        }
        return job_pre_start_err(dispatch, busy, code, msg, Some(&cur_raw));
    }

    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::PreCheckPassed,
        0,
        0,
        Some(&cur_raw),
        None,
    );

    if let Err(err) = manager.journal().mark_writing_started(
        &dispatch.job_id,
        dispatch.transport,
        &dispatch.device_key,
        dispatch.total_pages,
    ) {
        if ownership_held {
            let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
        }
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InternalError,
            err.to_string(),
            Some(&cur_raw),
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

    let chunk_size = plan.chunk_size.max(64);
    let completion_timeout = Duration::from_millis(plan.completion_timeout_ms.max(100));
    let mut confirmed_pages: usize = 0;

    for group in &plan.groups {
        let group_pages = usize::from(group.expected_pages);
        let transmitted = confirmed_pages + group_pages;
        let baseline_pp = cur_status.completed_pages.unwrap_or(0);
        let group_bytes = &payload[group.offset..group.offset + group.len];

        for chunk in group_bytes.chunks(chunk_size) {
            if let Err(err) = bulk_write_all(handle, chunk, completion_timeout).await {
                if ownership_held {
                    let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    map_usb_error(&err),
                    "发送打印数据失败",
                    Some(&cur_raw),
                );
            }
        }

        match wait_epson_group_completion(
            handle,
            cfg,
            plan,
            recipient,
            group.expected_pages,
            baseline_pp,
            &cur_status,
            completion_timeout,
        )
        .await
        {
            Ok((raw, status)) => {
                cur_raw = raw;
                cur_status = status;
                confirmed_pages += group_pages;
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::GroupConfirmed,
                    confirmed_pages,
                    transmitted,
                    Some(&cur_raw),
                    None,
                );
            }
            Err((code, msg, partial_confirmed, observed_raw)) => {
                if let Some(raw) = observed_raw {
                    cur_raw = raw;
                }
                if ownership_held {
                    let _ = epson_ownership(handle, 0x03, recipient, control_timeout).await;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages + partial_confirmed,
                    transmitted,
                    code,
                    msg,
                    Some(&cur_raw),
                );
            }
        }
    }

    if ownership_held
        && let Err((code, msg, _)) = epson_ownership(handle, 0x03, recipient, control_timeout).await
    {
        return job_uncertain(
            dispatch,
            confirmed_pages,
            dispatch.total_pages,
            code,
            format!("释放占锁失败：{msg}"),
            Some(&cur_raw),
        );
    }

    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::Completed,
        busy: false,
        confirmed_pages,
        transmitted_pages: Some(dispatch.total_pages),
        total_pages: dispatch.total_pages,
        error_code: None,
        message: None,
        final_raw_status_b64: Some(encode_b64(&cur_raw)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn wait_epson_group_completion(
    handle: &mut dyn UsbDeviceHandle,
    cfg: &SessionConfig,
    plan: &EpsonUsbPlan,
    recipient: EpsonEp0Recipient,
    expected_pages: u16,
    baseline_pp: u16,
    baseline_media: &EpsonRawStatus,
    timeout: Duration,
) -> Result<(Vec<u8>, EpsonRawStatus), (ErrorCode, String, usize, Option<Vec<u8>>)> {
    let started = Instant::now();
    let deadline = started + timeout;
    let mut tracker = EpsonGroupCompletion::new(plan.completion_mode, expected_pages, baseline_pp);
    let mut delay = cfg.epson_poll_steady;
    let mut prev_marker: Option<(u8, Option<u16>)> = None;
    let mut last_raw: Option<Vec<u8>> = None;

    loop {
        if Instant::now() >= deadline {
            return Err((
                ErrorCode::DeviceTimeout,
                "等待打印完成超时".into(),
                tracker.confirmed_pages(),
                last_raw,
            ));
        }

        let (raw, status) = read_epson_status(
            handle,
            plan.status_length,
            recipient,
            cfg.default_probe_timeout,
        )
        .await
        .map_err(|(code, msg)| (code, msg, tracker.confirmed_pages(), last_raw.clone()))?;
        last_raw = Some(raw.clone());

        match tracker.observe(&status) {
            Ok(true) => {
                if !same_epson_media(baseline_media, &status) {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间耗材变化".into(),
                        tracker.confirmed_pages(),
                        Some(raw),
                    ));
                }
                return Ok((raw, status));
            }
            Ok(false) => {
                if !same_epson_media(baseline_media, &status) {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间耗材变化".into(),
                        tracker.confirmed_pages(),
                        Some(raw),
                    ));
                }
            }
            Err((code, msg)) => {
                return Err((code, msg, tracker.confirmed_pages(), Some(raw)));
            }
        }

        let marker = (status.status, status.completed_pages);
        let sleep_dur = if !tracker.saw_motion && started.elapsed() < cfg.epson_poll_start_window {
            cfg.epson_poll_fast
        } else {
            delay = if prev_marker == Some(marker) {
                (delay * 2).min(cfg.epson_poll_max)
            } else {
                cfg.epson_poll_steady
            };
            delay
        };
        prev_marker = Some(marker);
        tokio::time::sleep(sleep_dur).await;
    }
}
