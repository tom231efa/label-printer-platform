//! Bluetooth Low Energy (BLE GATT) probing, job execution, and raw debug I/O integrated into
//! [`super::DeviceManager`]. Discovery, bounded scan caching, and identity confirmation live in
//! [`discovery`].

#[path = "ble_discovery.rs"]
mod discovery;

pub(crate) use discovery::{
    BleScanState, CachedBleIdentity, list_ble_devices, new_ble_cache, new_ble_scan_state,
};

use crate::{
    ble::{
        BleError,
        brother_gatt::{BrotherBleChannel, BrotherBleGattConfig},
        epson_dsps::{EpsonDspsChannel, EpsonDspsConfig},
    },
    channel::{ByteChannel, ChannelError, write_all},
    identify::refine_brother_ble_by_status,
    identify_ble::{IdentifiedBleDevice, brother_ble_default_rule},
    session::{DeviceManager, DeviceSlot, brother, epson_bt, job_pre_start_err, probe_err},
};
use discovery::{find_ble_device, mark_epson_ble_reachable, mark_epson_ble_unavailable};
use lp_agent_proto::{
    AgentCatalog, DeviceProbeRequest, DeviceProbeResult, EpsonBtClassicPlan, EpsonBtStatusProtocol,
    ErrorCode, JobDispatch, JobProgress, JobResult, TransportKind, TransportPlan,
};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::sync::mpsc;

const RAW_BLE_DEBUG_CHUNK_SIZE: usize = 512;

fn build_brother_ble_config(
    manager: &DeviceManager,
    catalog: &AgentCatalog,
    dev: &IdentifiedBleDevice,
    mtu_override: Option<u16>,
    connect_timeout: Duration,
) -> Result<BrotherBleGattConfig, (ErrorCode, String)> {
    let rule = dev
        .ble_rule()
        .or_else(|| brother_ble_default_rule(catalog))
        .ok_or_else(|| {
            (
                ErrorCode::UnsupportedOperation,
                "目录缺少 Brother BLE 服务配置".into(),
            )
        })?;
    let mut cfg = BrotherBleGattConfig::from_rule(rule).with_connect_timeout(connect_timeout);
    if let Some(mtu) = mtu_override {
        cfg.mtu_request = mtu;
    }
    if manager.config().ble_fast_protocol {
        cfg = cfg.fast_for_tests();
    }
    Ok(cfg)
}

fn build_epson_dsps_config(
    manager: &DeviceManager,
    dev: &IdentifiedBleDevice,
    mtu_override: Option<u16>,
    speed_override: Option<u8>,
    connect_timeout: Duration,
) -> Result<EpsonDspsConfig, (ErrorCode, String)> {
    let rule = dev.ble_rule().ok_or_else(|| {
        (
            ErrorCode::UnsupportedOperation,
            "机型缺少 Epson BLE 服务配置".into(),
        )
    })?;
    let mut cfg =
        EpsonDspsConfig::from_rule(rule).map_err(|e| (e.to_error_code(), e.to_string()))?;
    cfg.connect_timeout = connect_timeout;
    if let Some(mtu) = mtu_override {
        cfg = cfg.with_mtu_request(mtu);
    }
    if let Some(speed) = speed_override {
        cfg = cfg.with_speed_type(speed);
    }
    if manager.config().ble_fast_protocol {
        cfg = cfg.fast_for_tests();
    }
    Ok(cfg)
}

/// Executes a strictly read-only status probe on a whitelisted BLE GATT printer.
pub(crate) async fn probe_ble(
    manager: &DeviceManager,
    req: &DeviceProbeRequest,
) -> DeviceProbeResult {
    let slot = manager.slot_for(TransportKind::Ble, &req.device_key);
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

    let dev = match find_ble_device(manager, &req.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return probe_err(&req.device_key, code, msg),
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency(TransportKind::Ble, &req.device_key)
    else {
        return probe_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };

    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(manager.config().default_probe_timeout);
    let connect_timeout = manager
        .config()
        .ble_connect_timeout
        .min(timeout.max(Duration::from_secs(2)));
    let catalog = manager.catalog().current_for_discovery();

    match dev.adapter.as_str() {
        "brother_raster" => {
            let cfg = match build_brother_ble_config(manager, &catalog, &dev, None, connect_timeout)
            {
                Ok(cfg) => cfg,
                Err((code, msg)) => return probe_err(&req.device_key, code, msg),
            };
            let mut channel = match BrotherBleChannel::open(
                manager.ble_backend().as_ref(),
                &dev.summary.device_key,
                cfg,
            )
            .await
            {
                Ok(ch) => ch,
                Err(err) => {
                    return probe_err(&req.device_key, err.to_error_code(), err.to_string());
                }
            };
            let res = brother::probe_brother_ble_channel(
                &mut channel,
                &dev.summary.device_key,
                &catalog,
                &slot,
                timeout,
                manager.config().bt_status_drain_timeout,
            )
            .await;
            let _ = channel.close().await;
            update_brother_ble_cache_from_probe(manager, &dev.summary.device_key, &catalog, &res);
            res
        }
        "epson_labelworks" => {
            let cfg = match build_epson_dsps_config(manager, &dev, None, None, connect_timeout) {
                Ok(cfg) => cfg,
                Err((code, msg)) => return probe_err(&req.device_key, code, msg),
            };
            let mut channel = match EpsonDspsChannel::open(
                manager.ble_backend().as_ref(),
                &dev.summary.device_key,
                cfg,
            )
            .await
            {
                Ok(ch) => ch,
                Err(err) => {
                    if err != BleError::Busy {
                        mark_epson_ble_unavailable(manager, &dev.summary.device_key);
                    }
                    return probe_err(&req.device_key, err.to_error_code(), err.to_string());
                }
            };
            let model_hint = dev
                .catalog_model
                .as_ref()
                .map(|m| m.model.clone())
                .or_else(|| req.model.clone());
            let res = epson_bt::probe_epson_bt_channel(
                &mut channel,
                &dev.summary.device_key,
                EpsonBtStatusProtocol::Gen2I,
                model_hint,
                timeout,
                manager.config().bt_status_drain_timeout,
            )
            .await;
            let _ = channel.close().await;
            update_epson_ble_cache_from_probe(manager, &dev.summary.device_key, &res);
            res
        }
        _ => probe_err(
            &req.device_key,
            ErrorCode::DeviceNotWhitelisted,
            "设备不在白名单内",
        ),
    }
}

fn update_epson_ble_cache_from_probe(
    manager: &DeviceManager,
    device_key: &str,
    res: &DeviceProbeResult,
) {
    if res.ok {
        mark_epson_ble_reachable(manager, device_key);
    } else if matches!(
        res.error_code,
        Some(
            ErrorCode::DeviceDetached
                | ErrorCode::DeviceTimeout
                | ErrorCode::DeviceNotFound
                | ErrorCode::DeviceIoError
        )
    ) {
        mark_epson_ble_unavailable(manager, device_key);
    }
}

fn update_brother_ble_cache_from_probe(
    manager: &DeviceManager,
    device_key: &str,
    catalog: &AgentCatalog,
    res: &DeviceProbeResult,
) {
    if let (Some(series), Some(model_code)) = (res.series_code, res.model_code) {
        let entry = match refine_brother_ble_by_status(catalog, series, model_code) {
            Some(model) => CachedBleIdentity::Confirmed(Box::new(model)),
            None => CachedBleIdentity::Rejected {
                series_code: series,
                model_code,
            },
        };
        manager
            .ble_cache()
            .lock()
            .expect("ble identity cache lock poisoned")
            .insert(device_key.to_owned(), entry);
    }
}

/// Executes a print job dispatched to a whitelisted BLE GATT printer.
pub(crate) async fn execute_ble_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    dispatch: &JobDispatch,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    let dev = match find_ble_device(manager, &dispatch.device_key).await {
        Ok(dev) => dev,
        Err((code, msg)) => return job_pre_start_err(dispatch, false, code, msg, None),
    };

    let catalog = manager.catalog().current_for_discovery();
    match &dispatch.transport_plan {
        TransportPlan::BrotherBle(plan) => {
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
            let cfg = match build_brother_ble_config(
                manager,
                &catalog,
                &dev,
                Some(plan.mtu_request),
                manager.config().ble_connect_timeout,
            ) {
                Ok(cfg) => cfg,
                Err((code, msg)) => return job_pre_start_err(dispatch, false, code, msg, None),
            };
            let mut channel = match BrotherBleChannel::open(
                manager.ble_backend().as_ref(),
                &dev.summary.device_key,
                cfg,
            )
            .await
            {
                Ok(ch) => ch,
                Err(err) => {
                    return job_pre_start_err(
                        dispatch,
                        err == BleError::Busy,
                        err.to_error_code(),
                        err.to_string(),
                        None,
                    );
                }
            };
            let result = brother::execute_brother_job_on_channel(
                manager,
                &mut channel,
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
        TransportPlan::EpsonBle(plan) => {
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
            let cfg = match build_epson_dsps_config(
                manager,
                &dev,
                Some(plan.mtu_request),
                Some(plan.speed_type),
                manager.config().ble_connect_timeout,
            ) {
                Ok(cfg) => cfg,
                Err((code, msg)) => return job_pre_start_err(dispatch, false, code, msg, None),
            };
            let mut channel = match EpsonDspsChannel::open(
                manager.ble_backend().as_ref(),
                &dev.summary.device_key,
                cfg,
            )
            .await
            {
                Ok(ch) => {
                    mark_epson_ble_reachable(manager, &dev.summary.device_key);
                    ch
                }
                Err(err) => {
                    if err != BleError::Busy {
                        mark_epson_ble_unavailable(manager, &dev.summary.device_key);
                    }
                    return job_pre_start_err(
                        dispatch,
                        err == BleError::Busy,
                        err.to_error_code(),
                        err.to_string(),
                        None,
                    );
                }
            };
            // Epson BLE speaks the identical Gen2 in-band `I` status framing (`@BDC ST2` with
            // 22-byte binary status payload) and never sends `!` soft reset.
            let inband_plan = EpsonBtClassicPlan {
                groups: plan.groups.clone(),
                chunk_size: plan.chunk_size,
                status_protocol: EpsonBtStatusProtocol::Gen2I,
                completion_mode: plan.completion_mode,
                post_connect_delay_ms: 0,
                pre_close_delay_ms: 0,
                status_timeout_ms: plan.status_timeout_ms,
                completion_timeout_ms: plan.completion_timeout_ms,
            };
            let result = epson_bt::execute_epson_bt_job_on_channel(
                manager,
                &mut channel,
                dispatch,
                &inband_plan,
                payload,
                progress_tx,
            )
            .await;
            let _ = channel.close().await;
            result
        }
        TransportPlan::BrotherUsb(_)
        | TransportPlan::EpsonUsb(_)
        | TransportPlan::BrotherBtClassic(_)
        | TransportPlan::EpsonBtClassic(_)
        | TransportPlan::BrotherQlUsb(_)
        | TransportPlan::BrotherQl2Usb(_)
        | TransportPlan::BrotherTdRjUsb(_)
        | TransportPlan::BrotherFbplUsb(_)
        | TransportPlan::BrotherQlBtClassic(_)
        | TransportPlan::BrotherQl2BtClassic(_)
        | TransportPlan::BrotherTdRjBtClassic(_)
        | TransportPlan::BrotherFbplBtClassic(_)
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
            "传输计划与低功耗蓝牙设备不匹配",
            None,
        ),
    }
}

/// Local CLI debugging helper: sends raw bytes verbatim to a whitelisted BLE GATT printer.
pub(crate) async fn send_raw_ble_debug(
    manager: &DeviceManager,
    device_key: &str,
    data: &[u8],
    timeout: Duration,
) -> Result<usize, ChannelError> {
    let dev = find_ble_device(manager, device_key)
        .await
        .map_err(|(code, msg)| match code {
            ErrorCode::DeviceNotFound => ChannelError::NotFound,
            ErrorCode::UnsupportedOperation => {
                ChannelError::Unsupported("当前系统暂不支持低功耗蓝牙")
            }
            _ => ChannelError::Io(msg),
        })?;
    let catalog = manager.catalog().current_for_discovery();
    let mut channel: Box<dyn ByteChannel> = match dev.adapter.as_str() {
        "brother_raster" => {
            let cfg = build_brother_ble_config(
                manager,
                &catalog,
                &dev,
                None,
                manager.config().ble_connect_timeout,
            )
            .map_err(|(_, msg)| ChannelError::Io(msg))?;
            Box::new(
                BrotherBleChannel::open(
                    manager.ble_backend().as_ref(),
                    &dev.summary.device_key,
                    cfg,
                )
                .await
                .map_err(|e| e.to_channel_error())?,
            )
        }
        "epson_labelworks" => {
            let cfg = build_epson_dsps_config(
                manager,
                &dev,
                None,
                None,
                manager.config().ble_connect_timeout,
            )
            .map_err(|(_, msg)| ChannelError::Io(msg))?;
            Box::new(
                EpsonDspsChannel::open(
                    manager.ble_backend().as_ref(),
                    &dev.summary.device_key,
                    cfg,
                )
                .await
                .map_err(|e| e.to_channel_error())?,
            )
        }
        _ => return Err(ChannelError::Io("设备不在白名单内".into())),
    };

    let mut res = Ok(());
    for chunk in data.chunks(RAW_BLE_DEBUG_CHUNK_SIZE) {
        if let Err(err) = write_all(channel.as_mut(), chunk, timeout).await {
            res = Err(err);
            break;
        }
    }
    let _ = channel.close().await;
    res?;
    Ok(data.len())
}
