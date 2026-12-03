//! USB device lookup, probing, print job dispatch, maintenance operations, and raw debug I/O
//! extracted from [`super::DeviceManager`].

use crate::{
    identify::IdentifiedDevice,
    session::{
        DeviceManager, DeviceSlot, brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj,
        brother_vc500w, cancel_err, epson, epson_ops, job_pre_start_err, map_usb_error, probe_err,
        settings_err, tape_feed_err,
    },
    state::unix_now,
    usb::{UsbError, UsbResult, bulk_write_all},
};
use lp_agent_proto::{
    DeviceCancelRequest, DeviceCancelResult, DeviceProbeRequest, DeviceProbeResult,
    DeviceSettingsRequest, DeviceSettingsResult, DeviceTapeFeedRequest, DeviceTapeFeedResult,
    ErrorCode, JobDispatch, JobProgress, JobResult, QL2_SERIES_CODE, SwitchEditorLiteRequest,
    SwitchEditorLiteResult, TransportKind, TransportPlan, VENDOR_BROTHER, VENDOR_EPSON,
    VENDOR_KSUN,
};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::sync::mpsc;

const DEFAULT_EDITOR_LITE_TIMEOUT: Duration = Duration::from_secs(10);
const RAW_DEBUG_CHUNK_SIZE: usize = 8192;

pub(crate) async fn find_whitelisted(
    manager: &DeviceManager,
    device_key: &str,
) -> Result<IdentifiedDevice, (ErrorCode, String)> {
    let devices = manager
        .list_devices()
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()))?;
    let dev = devices
        .into_iter()
        .find(|d| d.summary.device_key == device_key)
        .ok_or_else(|| (ErrorCode::DeviceNotFound, "未找到已识别设备".to_owned()))?;
    manager.check_reported_device_identity("usb", &dev.to_reported_device(true))?;
    Ok(dev)
}

pub(crate) async fn probe_usb(
    manager: &DeviceManager,
    req: &DeviceProbeRequest,
) -> DeviceProbeResult {
    let slot = manager.slot_for(TransportKind::Usb, &req.device_key);
    if slot.busy_printing.load(Ordering::Acquire) {
        return probe_err(
            &req.device_key,
            ErrorCode::DeviceBusyPrinting,
            "设备正在打印",
        );
    }
    let Ok(_guard) = slot.lock.try_lock() else {
        let code = if slot.busy_printing.load(Ordering::Acquire) {
            ErrorCode::DeviceBusyPrinting
        } else {
            ErrorCode::DeviceBusyExternal
        };
        let msg = if code == ErrorCode::DeviceBusyPrinting {
            "设备正在打印"
        } else {
            "设备忙碌"
        };
        return probe_err(&req.device_key, code, msg);
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency(TransportKind::Usb, &req.device_key)
    else {
        return probe_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };

    let dev = match find_whitelisted(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return probe_err(&req.device_key, code, msg),
    };
    if dev.editor_lite {
        return DeviceProbeResult {
            device_key: req.device_key.clone(),
            ok: false,
            error_code: Some(ErrorCode::EditorLiteActive),
            error_message: Some("设备处于精简模式".into()),
            raw_status_b64: None,
            raw_media_chip_b64: None,
            status_format: None,
            model_hint: dev.catalog_model.as_ref().map(|m| m.model.clone()),
            series_code: None,
            model_code: None,
            editor_lite: true,
            observed_at: unix_now(),
        };
    }

    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(manager.config().default_probe_timeout);
    let mut handle = match manager.backend().open_exclusive(&req.device_key).await {
        Ok(h) => h,
        Err(err) => return probe_err(&req.device_key, map_usb_error(&err), err.to_string()),
    };

    let catalog = manager.catalog().current();
    let result = match dev.summary.vid {
        VENDOR_BROTHER
            if dev.adapter == "brother_vc500w"
                || req.adapter.as_deref() == Some("brother_vc500w") =>
        {
            brother_vc500w::probe_brother_vc500w(
                handle.as_mut(),
                timeout,
                manager.config().brother_stale_drain_timeout,
            )
            .await
        }
        VENDOR_BROTHER
            if dev.adapter == "brother_fbpl" || req.adapter.as_deref() == Some("brother_fbpl") =>
        {
            let model_hint = dev
                .catalog_model
                .as_ref()
                .map(|m| m.model.clone())
                .or_else(|| req.model.clone());
            brother_fbpl::probe_brother_fbpl(
                handle.as_mut(),
                &catalog,
                model_hint,
                timeout,
                manager.config().brother_stale_drain_timeout,
            )
            .await
        }
        VENDOR_BROTHER
            if dev.adapter == "brother_ql2" || req.adapter.as_deref() == Some("brother_ql2") =>
        {
            brother_ql2::probe_brother_ql2(
                handle.as_mut(),
                &catalog,
                &slot,
                timeout,
                manager.config().brother_stale_drain_timeout,
            )
            .await
        }
        VENDOR_BROTHER => {
            let mut res = brother::probe_brother(
                handle.as_mut(),
                &catalog,
                &slot,
                timeout,
                manager.config().brother_stale_drain_timeout,
            )
            .await;
            if res.ok && res.series_code == Some(QL2_SERIES_CODE) {
                brother_ql2::attach_media_chip_to_probe(handle.as_mut(), &mut res, timeout).await;
            }
            res
        }
        VENDOR_EPSON | VENDOR_KSUN => {
            let status_len = dev
                .catalog_model
                .as_ref()
                .and_then(|m| m.usb.as_ref())
                .and_then(|u| u.status_length)
                .unwrap_or(78);
            let model_hint = dev
                .catalog_model
                .as_ref()
                .map(|m| m.model.clone())
                .or_else(|| req.model.clone());
            epson::probe_epson(
                handle.as_mut(),
                &req.device_key,
                status_len,
                model_hint,
                manager.config().default_ep0_recipient,
                timeout,
            )
            .await
        }
        _ => probe_err(
            &req.device_key,
            ErrorCode::DeviceNotWhitelisted,
            "设备不在白名单内",
        ),
    };
    let _ = handle.close().await;
    result
}

pub(crate) async fn execute_usb_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    dispatch: &JobDispatch,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let dev = match find_whitelisted(manager, &dispatch.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return job_pre_start_err(dispatch, false, code, msg, None),
    };
    if dev.editor_lite {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::EditorLiteActive,
            "设备处于精简模式",
            None,
        );
    }

    let catalog = manager.catalog().current();
    match &dispatch.transport_plan {
        TransportPlan::BrotherUsb(plan) if dev.summary.vid == VENDOR_BROTHER => {
            brother::execute_brother_job(
                manager,
                slot,
                &catalog,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherQlUsb(plan) if dev.summary.vid == VENDOR_BROTHER => {
            brother_ql::execute_brother_ql_usb_job(
                manager,
                slot,
                &catalog,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherQl2Usb(plan) if dev.summary.vid == VENDOR_BROTHER => {
            brother_ql2::execute_brother_ql2_usb_job(
                manager,
                slot,
                &catalog,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherTdRjUsb(plan) if dev.summary.vid == VENDOR_BROTHER => {
            brother_tdrj::execute_brother_tdrj_usb_job(
                manager,
                slot,
                &catalog,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherFbplUsb(plan) if dev.summary.vid == VENDOR_BROTHER => {
            brother_fbpl::execute_brother_fbpl_usb_job(
                manager,
                &dev,
                &catalog,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherVc500wUsb(plan) if dev.summary.vid == VENDOR_BROTHER => {
            brother_vc500w::execute_brother_vc500w_usb_job(
                manager,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::EpsonUsb(plan) if matches!(dev.summary.vid, VENDOR_EPSON | VENDOR_KSUN) => {
            epson::execute_epson_job(manager, &dev, dispatch, plan, payload, progress_tx).await
        }
        TransportPlan::BrotherUsb(_)
        | TransportPlan::BrotherQlUsb(_)
        | TransportPlan::BrotherQl2Usb(_)
        | TransportPlan::BrotherTdRjUsb(_)
        | TransportPlan::BrotherFbplUsb(_)
        | TransportPlan::BrotherVc500wUsb(_)
        | TransportPlan::EpsonUsb(_) => job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备厂商与任务不符",
            None,
        ),
        TransportPlan::BrotherBtClassic(_)
        | TransportPlan::EpsonBtClassic(_)
        | TransportPlan::BrotherBle(_)
        | TransportPlan::EpsonBle(_)
        | TransportPlan::BrotherQlBtClassic(_)
        | TransportPlan::BrotherQl2BtClassic(_)
        | TransportPlan::BrotherTdRjBtClassic(_)
        | TransportPlan::BrotherFbplBtClassic(_)
        | TransportPlan::BrotherWifiDirect(_)
        | TransportPlan::BrotherQlWifiDirect(_)
        | TransportPlan::BrotherQl2WifiDirect(_)
        | TransportPlan::BrotherTdRjWifiDirect(_)
        | TransportPlan::BrotherVc500wWifiDirect(_)
        | TransportPlan::EpsonWifiDirect(_) => job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "传输计划与 USB 设备不匹配",
            None,
        ),
    }
}

pub(crate) async fn tape_feed(
    manager: &DeviceManager,
    req: &DeviceTapeFeedRequest,
) -> DeviceTapeFeedResult {
    if req.transport != TransportKind::Usb {
        let msg = match req.transport {
            TransportKind::BtClassic => "经典蓝牙暂不支持进带指令",
            _ => "当前传输暂不支持进带指令",
        };
        return tape_feed_err(&req.device_key, ErrorCode::UnsupportedOperation, msg);
    }
    let slot = manager.slot_for(TransportKind::Usb, &req.device_key);
    let Ok(_guard) = slot.lock.try_lock() else {
        let code = if slot.busy_printing.load(Ordering::Acquire) {
            ErrorCode::DeviceBusyPrinting
        } else {
            ErrorCode::DeviceBusyExternal
        };
        return tape_feed_err(&req.device_key, code, "设备忙碌");
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency(TransportKind::Usb, &req.device_key)
    else {
        return tape_feed_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };
    let dev = match find_whitelisted(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return tape_feed_err(&req.device_key, code, msg),
    };
    if !matches!(dev.summary.vid, VENDOR_EPSON | VENDOR_KSUN) {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该设备不支持进带指令",
        );
    }
    let _write_guard = manager.enter_write_activity();
    epson_ops::execute_tape_feed(manager, req).await
}

pub(crate) async fn device_settings(
    manager: &DeviceManager,
    req: &DeviceSettingsRequest,
) -> DeviceSettingsResult {
    if req.transport != TransportKind::Usb {
        let msg = match req.transport {
            TransportKind::BtClassic => "经典蓝牙暂不支持设备设置",
            _ => "当前传输暂不支持设备设置",
        };
        return settings_err(&req.device_key, ErrorCode::UnsupportedOperation, msg);
    }
    let slot = manager.slot_for(TransportKind::Usb, &req.device_key);
    let Ok(_guard) = slot.lock.try_lock() else {
        let code = if slot.busy_printing.load(Ordering::Acquire) {
            ErrorCode::DeviceBusyPrinting
        } else {
            ErrorCode::DeviceBusyExternal
        };
        return settings_err(&req.device_key, code, "设备忙碌");
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency(TransportKind::Usb, &req.device_key)
    else {
        return settings_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };
    let dev = match find_whitelisted(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return settings_err(&req.device_key, code, msg),
    };
    if !matches!(dev.summary.vid, VENDOR_EPSON | VENDOR_KSUN) {
        return settings_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该设备不支持设备设置",
        );
    }
    if let Some(model) = &dev.catalog_model
        && let Some(usb) = &model.usb
        && !usb.supports_device_settings
    {
        return settings_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该机型不支持设备设置",
        );
    }
    let _write_guard = manager.enter_write_activity();
    epson_ops::execute_device_settings(manager, req).await
}

pub(crate) async fn switch_editor_lite(
    manager: &DeviceManager,
    req: &SwitchEditorLiteRequest,
) -> SwitchEditorLiteResult {
    let slot = manager.slot_for(TransportKind::Usb, &req.device_key);
    let Ok(_guard) = slot.lock.try_lock() else {
        return SwitchEditorLiteResult {
            device_key: req.device_key.clone(),
            ok: false,
            new_device_key: None,
            error_code: Some(ErrorCode::DeviceBusyExternal),
            error_message: Some("设备忙碌".into()),
        };
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency(TransportKind::Usb, &req.device_key)
    else {
        return SwitchEditorLiteResult {
            device_key: req.device_key.clone(),
            ok: false,
            new_device_key: None,
            error_code: Some(ErrorCode::AgentBusy),
            error_message: Some("代理繁忙".into()),
        };
    };
    let dev = match find_whitelisted(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => {
            return SwitchEditorLiteResult {
                device_key: req.device_key.clone(),
                ok: false,
                new_device_key: None,
                error_code: Some(code),
                error_message: Some(msg),
            };
        }
    };
    if !dev.editor_lite || dev.summary.vid != VENDOR_BROTHER {
        return SwitchEditorLiteResult {
            device_key: req.device_key.clone(),
            ok: false,
            new_device_key: None,
            error_code: Some(ErrorCode::UnsupportedOperation),
            error_message: Some("设备未处于精简模式".into()),
        };
    }
    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(DEFAULT_EDITOR_LITE_TIMEOUT);
    let _write_guard = manager.enter_write_activity();
    match manager
        .backend()
        .switch_editor_lite(&req.device_key, timeout)
        .await
    {
        Ok(new_key) => SwitchEditorLiteResult {
            device_key: req.device_key.clone(),
            ok: true,
            new_device_key: new_key,
            error_code: None,
            error_message: None,
        },
        Err(err) => SwitchEditorLiteResult {
            device_key: req.device_key.clone(),
            ok: false,
            new_device_key: None,
            error_code: Some(map_usb_error(&err)),
            error_message: Some(err.to_string()),
        },
    }
}

pub(crate) async fn cancel_device(
    manager: &DeviceManager,
    req: &DeviceCancelRequest,
) -> DeviceCancelResult {
    if req.transport != TransportKind::Usb {
        return cancel_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "当前传输暂不支持取消指令",
        );
    }
    let slot = manager.slot_for(TransportKind::Usb, &req.device_key);
    let Ok(_guard) = slot.lock.try_lock() else {
        let (code, msg) = if slot.busy_printing.load(Ordering::Acquire) {
            (ErrorCode::DeviceBusyPrinting, "设备正在打印")
        } else {
            (ErrorCode::DeviceBusyExternal, "设备忙碌")
        };
        return cancel_err(&req.device_key, code, msg);
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency(TransportKind::Usb, &req.device_key)
    else {
        return cancel_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };
    let dev = match find_whitelisted(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return cancel_err(&req.device_key, code, msg),
    };
    if dev.editor_lite {
        return cancel_err(
            &req.device_key,
            ErrorCode::EditorLiteActive,
            "设备处于精简模式",
        );
    }
    let is_ql2 = dev.summary.vid == VENDOR_BROTHER
        && (dev.adapter == "brother_ql2"
            || (dev.catalog_model.is_none() && req.adapter.as_deref() == Some("brother_ql2")));
    if !is_ql2 {
        return cancel_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该设备不支持取消指令",
        );
    }
    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(manager.config().default_probe_timeout);
    let _write_guard = manager.enter_write_activity();
    brother_ql2::cancel_brother_ql2_usb(manager, &req.device_key, timeout).await
}

pub(crate) async fn send_raw_usb_debug(
    manager: &DeviceManager,
    device_key: &str,
    data: &[u8],
    timeout: Duration,
) -> UsbResult<usize> {
    let dev = manager
        .list_devices()
        .await?
        .into_iter()
        .find(|d| d.summary.device_key == device_key)
        .ok_or(UsbError::NotFound)?;
    if dev.editor_lite {
        return Err(UsbError::Unsupported("设备处于精简模式"));
    }
    let mut handle = manager.backend().open_exclusive(device_key).await?;
    let mut res = Ok(());
    for chunk in data.chunks(RAW_DEBUG_CHUNK_SIZE) {
        if let Err(err) = bulk_write_all(handle.as_mut(), chunk, timeout).await {
            res = Err(err);
            break;
        }
    }
    let _ = handle.close().await;
    res?;
    Ok(data.len())
}
