//! Bluetooth Classic (SPP / RFCOMM) probing, job execution, and raw debug I/O integrated into
//! [`super::DeviceManager`]. Discovery, caching, and RFCOMM security fallback live in
//! [`discovery`].

#[path = "bt_discovery.rs"]
mod discovery;
#[path = "bt_families.rs"]
mod families;

pub(crate) use discovery::{CachedBtIdentity, list_bt_devices, new_bt_cache};

use crate::{
    bt::BtConnectOptions,
    channel::{ChannelError, write_all},
    identify::{
        is_brother_bt_adapter, refine_brother_by_status, refine_brother_fbpl_bt_by_model_str,
    },
    session::{
        DeviceManager, DeviceSlot, brother, brother_fbpl, brother_ql2, cancel_err, epson_bt,
        job_pre_start_err, probe_err,
    },
};
use discovery::{
    connect_brother_bt, find_paired_bt_device, mark_epson_bt_reachable, mark_epson_bt_unavailable,
};
use lp_agent_proto::{
    DeviceCancelRequest, DeviceCancelResult, DeviceProbeRequest, DeviceProbeResult, ErrorCode,
    JobDispatch, JobProgress, JobResult, QL2_SERIES_CODE, TransportKind, TransportPlan,
};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::sync::mpsc;

const RAW_BT_DEBUG_CHUNK_SIZE: usize = 1_000;

/// Executes a read-only status probe on a paired Bluetooth Classic printer.
pub(crate) async fn probe_bt(
    manager: &DeviceManager,
    req: &DeviceProbeRequest,
) -> DeviceProbeResult {
    let slot = manager.slot_for(TransportKind::BtClassic, &req.device_key);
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

    let dev = match find_paired_bt_device(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return probe_err(&req.device_key, code, msg),
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency_for_adapter(
        TransportKind::BtClassic,
        dev.summary.adapter_id.as_deref(),
    ) else {
        return probe_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };

    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(manager.config().default_probe_timeout);
    let connect_timeout = manager
        .config()
        .bt_connect_timeout
        .min(timeout.max(Duration::from_secs(2)));
    let connect_res = if is_brother_bt_adapter(&dev.adapter) {
        connect_brother_bt(manager, &dev, connect_timeout, dev.catalog_model.is_none()).await
    } else {
        let opts = BtConnectOptions {
            insecure_rfcomm: dev.insecure_rfcomm,
            connect_timeout,
        };
        manager
            .bt_backend()
            .connect(&dev.summary.device_key, opts)
            .await
    };
    let mut channel = match connect_res {
        Ok(ch) => ch,
        Err(err) => {
            if dev.adapter == "epson_labelworks" && err != ChannelError::Busy {
                mark_epson_bt_unavailable(manager, &dev.summary.device_key);
            }
            return probe_err(&req.device_key, err.to_error_code(), err.to_string());
        }
    };

    let catalog = manager.catalog().current_for_discovery();
    let effective_adapter = if dev.adapter == "brother_fbpl"
        || (dev.catalog_model.is_none() && req.adapter.as_deref() == Some("brother_fbpl"))
    {
        "brother_fbpl"
    } else if dev.adapter == "brother_ql2"
        || (dev.catalog_model.is_none() && req.adapter.as_deref() == Some("brother_ql2"))
    {
        "brother_ql2"
    } else {
        dev.adapter.as_str()
    };
    let result = match effective_adapter {
        "brother_fbpl" => {
            let model_hint = dev
                .catalog_model
                .as_ref()
                .map(|m| m.model.clone())
                .or_else(|| {
                    dev.summary
                        .name
                        .as_deref()
                        .and_then(|name| refine_brother_fbpl_bt_by_model_str(&catalog, name))
                        .map(|m| m.model)
                })
                .or_else(|| req.model.clone());
            let res = brother_fbpl::probe_brother_fbpl_channel(
                channel.as_mut(),
                &dev.summary.device_key,
                &catalog,
                model_hint,
                timeout,
                manager.config().bt_status_drain_timeout,
            )
            .await;
            if res.ok
                && let Some(model) = res
                    .model_hint
                    .as_deref()
                    .and_then(|hint| refine_brother_fbpl_bt_by_model_str(&catalog, hint))
            {
                manager
                    .bt_cache()
                    .lock()
                    .expect("bt identity cache lock poisoned")
                    .insert(
                        dev.summary.device_key.clone(),
                        CachedBtIdentity::Confirmed(Box::new(model)),
                    );
            }
            res
        }
        "brother_ql2" => {
            let res = brother_ql2::probe_brother_ql2_channel(
                channel.as_mut(),
                &dev.summary.device_key,
                &catalog,
                &slot,
                timeout,
                manager.config().bt_status_drain_timeout,
            )
            .await;
            update_brother_cache_from_probe(manager, &dev.summary.device_key, &catalog, &res);
            res
        }
        "brother_raster" | "brother_ql" | "brother_tdrj" => {
            let mut res = brother::probe_brother_channel(
                channel.as_mut(),
                &dev.summary.device_key,
                &catalog,
                &slot,
                timeout,
                manager.config().bt_status_drain_timeout,
            )
            .await;
            if res.ok && res.series_code == Some(QL2_SERIES_CODE) {
                brother_ql2::attach_media_chip_to_probe_channel(
                    channel.as_mut(),
                    &mut res,
                    timeout,
                )
                .await;
            }
            update_brother_cache_from_probe(manager, &dev.summary.device_key, &catalog, &res);
            res
        }
        "epson_labelworks" => {
            let Some(protocol) = dev.epson_status_protocol() else {
                let _ = channel.close().await;
                return probe_err(
                    &req.device_key,
                    ErrorCode::UnsupportedOperation,
                    "机型缺少蓝牙状态协议配置",
                );
            };
            let model_hint = dev
                .catalog_model
                .as_ref()
                .map(|m| m.model.clone())
                .or_else(|| req.model.clone());
            let res = epson_bt::probe_epson_bt_channel(
                channel.as_mut(),
                &dev.summary.device_key,
                protocol,
                model_hint,
                timeout,
                manager.config().bt_status_drain_timeout,
            )
            .await;
            update_epson_cache_from_probe(manager, &dev.summary.device_key, &res);
            res
        }
        _ => probe_err(
            &req.device_key,
            ErrorCode::DeviceNotWhitelisted,
            "设备不在白名单内",
        ),
    };

    let _ = channel.close().await;
    result
}

fn update_epson_cache_from_probe(
    manager: &DeviceManager,
    device_key: &str,
    res: &DeviceProbeResult,
) {
    if res.ok {
        mark_epson_bt_reachable(manager, device_key);
    } else if matches!(
        res.error_code,
        Some(
            ErrorCode::DeviceDetached
                | ErrorCode::DeviceTimeout
                | ErrorCode::DeviceNotFound
                | ErrorCode::DeviceIoError
        )
    ) {
        mark_epson_bt_unavailable(manager, device_key);
    }
}

fn update_brother_cache_from_probe(
    manager: &DeviceManager,
    device_key: &str,
    catalog: &lp_agent_proto::AgentCatalog,
    res: &DeviceProbeResult,
) {
    if let (Some(series), Some(model_code)) = (res.series_code, res.model_code) {
        let entry = match refine_brother_by_status(catalog, series, model_code) {
            Some(model) if model.bluetooth_classic.is_some() => {
                CachedBtIdentity::Confirmed(Box::new(model))
            }
            _ => CachedBtIdentity::Rejected {
                series_code: series,
                model_code,
            },
        };
        manager
            .bt_cache()
            .lock()
            .expect("bt identity cache lock poisoned")
            .insert(device_key.to_owned(), entry);
    }
}

/// Executes a print job dispatched to a paired Bluetooth Classic printer.
pub(crate) async fn execute_bt_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    dispatch: &JobDispatch,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let dev = match find_paired_bt_device(manager, &dispatch.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return job_pre_start_err(dispatch, false, code, msg, None),
    };

    let catalog = manager.catalog().current_for_discovery();
    match &dispatch.transport_plan {
        TransportPlan::BrotherBtClassic(plan) => {
            if dev.adapter != "brother_raster" {
                return job_pre_start_err(
                    dispatch,
                    false,
                    ErrorCode::ModelMismatch,
                    "设备厂商与任务不符",
                    None,
                );
            }
            let params = brother::BrotherJobParams::from(plan);
            if let Err((code, msg)) =
                brother::validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
            {
                return job_pre_start_err(dispatch, false, code, msg, None);
            }
            let opts = BtConnectOptions {
                insecure_rfcomm: if dev.catalog_model.is_some() {
                    dev.insecure_rfcomm
                } else {
                    plan.insecure_rfcomm
                },
                connect_timeout: manager.config().bt_connect_timeout,
            };
            let mut channel = match manager
                .bt_backend()
                .connect(&dev.summary.device_key, opts)
                .await
            {
                Ok(ch) => ch,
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
            let result = brother::execute_brother_job_on_channel(
                manager,
                channel.as_mut(),
                slot,
                &catalog,
                dispatch,
                params,
                payload,
                progress_tx,
            )
            .await;
            let _ = channel.close().await;
            result
        }
        TransportPlan::EpsonBtClassic(plan) => {
            if dev.adapter != "epson_labelworks" {
                return job_pre_start_err(
                    dispatch,
                    false,
                    ErrorCode::ModelMismatch,
                    "设备厂商与任务不符",
                    None,
                );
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
            let opts = BtConnectOptions {
                insecure_rfcomm: false,
                connect_timeout: manager.config().bt_connect_timeout,
            };
            let mut channel = match manager
                .bt_backend()
                .connect(&dev.summary.device_key, opts)
                .await
            {
                Ok(ch) => {
                    mark_epson_bt_reachable(manager, &dev.summary.device_key);
                    ch
                }
                Err(err) => {
                    if err != ChannelError::Busy {
                        mark_epson_bt_unavailable(manager, &dev.summary.device_key);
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
            let result = epson_bt::execute_epson_bt_job_on_channel(
                manager,
                channel.as_mut(),
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await;
            let _ = channel.close().await;
            result
        }
        TransportPlan::BrotherQlBtClassic(plan) => {
            families::execute_brother_ql_bt_job(
                manager,
                slot,
                &catalog,
                &dev,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherQl2BtClassic(plan) => {
            families::execute_brother_ql2_bt_job(
                manager,
                slot,
                &catalog,
                &dev,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherTdRjBtClassic(plan) => {
            families::execute_brother_tdrj_bt_job(
                manager,
                slot,
                &catalog,
                &dev,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherFbplBtClassic(plan) => {
            families::execute_brother_fbpl_bt_job(
                manager,
                &catalog,
                &dev,
                dispatch,
                plan,
                payload,
                progress_tx,
            )
            .await
        }
        TransportPlan::BrotherUsb(_)
        | TransportPlan::EpsonUsb(_)
        | TransportPlan::BrotherBle(_)
        | TransportPlan::EpsonBle(_)
        | TransportPlan::BrotherQlUsb(_)
        | TransportPlan::BrotherQl2Usb(_)
        | TransportPlan::BrotherTdRjUsb(_)
        | TransportPlan::BrotherFbplUsb(_)
        | TransportPlan::BrotherVc500wUsb(_)
        | TransportPlan::BrotherWifiDirect(_)
        | TransportPlan::BrotherQlWifiDirect(_)
        | TransportPlan::BrotherQl2WifiDirect(_)
        | TransportPlan::BrotherTdRjWifiDirect(_)
        | TransportPlan::BrotherVc500wWifiDirect(_)
        | TransportPlan::EpsonWifiDirect(_) => job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "传输计划与蓝牙设备不匹配",
            None,
        ),
    }
}

/// Sends a device cancel command over Bluetooth Classic (currently Brother QL2 `ESC i CAN`).
pub(crate) async fn cancel_bt(
    manager: &DeviceManager,
    req: &DeviceCancelRequest,
) -> DeviceCancelResult {
    let slot = manager.slot_for(TransportKind::BtClassic, &req.device_key);
    let Ok(_guard) = slot.lock.try_lock() else {
        let (code, msg) = if slot.busy_printing.load(Ordering::Acquire) {
            (ErrorCode::DeviceBusyPrinting, "设备正在打印")
        } else {
            (ErrorCode::DeviceBusyExternal, "设备忙碌")
        };
        return cancel_err(&req.device_key, code, msg);
    };
    let dev = match find_paired_bt_device(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return cancel_err(&req.device_key, code, msg),
    };
    let is_ql2 = dev.adapter == "brother_ql2"
        || (dev.catalog_model.is_none()
            && is_brother_bt_adapter(&dev.adapter)
            && req.adapter.as_deref() == Some("brother_ql2"));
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
    let connect_timeout = manager
        .config()
        .bt_connect_timeout
        .min(timeout.max(Duration::from_secs(2)));
    let _write_guard = manager.enter_write_activity();
    let mut channel =
        match connect_brother_bt(manager, &dev, connect_timeout, dev.catalog_model.is_none()).await
        {
            Ok(ch) => ch,
            Err(err) => return cancel_err(&req.device_key, err.to_error_code(), err.to_string()),
        };
    let res =
        brother_ql2::cancel_brother_ql2_channel(channel.as_mut(), &req.device_key, timeout).await;
    let _ = channel.close().await;
    res
}

/// Local CLI debugging helper: sends raw bytes verbatim to a paired Bluetooth Classic printer.
pub(crate) async fn send_raw_bt_debug(
    manager: &DeviceManager,
    device_key: &str,
    data: &[u8],
    timeout: Duration,
) -> Result<usize, ChannelError> {
    let dev =
        find_paired_bt_device(manager, device_key)
            .await
            .map_err(|(code, msg)| match code {
                ErrorCode::DeviceNotFound => ChannelError::NotFound,
                ErrorCode::UnsupportedOperation => {
                    ChannelError::Unsupported("当前系统不支持经典蓝牙")
                }
                _ => ChannelError::Io(msg),
            })?;
    let mut channel = if is_brother_bt_adapter(&dev.adapter) {
        connect_brother_bt(
            manager,
            &dev,
            manager.config().bt_connect_timeout,
            dev.catalog_model.is_none(),
        )
        .await?
    } else {
        let opts = BtConnectOptions {
            insecure_rfcomm: dev.insecure_rfcomm,
            connect_timeout: manager.config().bt_connect_timeout,
        };
        manager
            .bt_backend()
            .connect(&dev.summary.device_key, opts)
            .await?
    };
    let mut res = Ok(());
    for chunk in data.chunks(RAW_BT_DEBUG_CHUNK_SIZE) {
        if let Err(err) = write_all(channel.as_mut(), chunk, timeout).await {
            res = Err(err);
            break;
        }
    }
    let _ = channel.close().await;
    res?;
    Ok(data.len())
}
