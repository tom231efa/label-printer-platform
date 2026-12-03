//! Wi-Fi Direct (SoftAP) session orchestration: discovery state cache, read-only probing
//! (`no_connect` support), print dispatch across all 6 families, and maintenance operations.

#[path = "wifi_rpc.rs"]
mod rpc;
#[path = "wifi_state.rs"]
mod state;

pub(crate) use rpc::{
    assess_wifi_host, clear_wifi_credential, disconnect_wifi, list_wifi_devices,
    list_wifi_devices_unfiltered, scan_wifi_direct, set_wifi_credential,
    sync_wifi_state_from_permit,
};
pub(crate) use state::{LiveWifiVerificationProof, WifiDiscoveryState};
use state::{extract_bssid_from_key, identity_from_identified};

use crate::{
    identify_wifi::{IdentifiedWifiDevice, build_custom_wifi_device},
    session::{
        DeviceManager, DeviceSlot, PrintingFlagGuard, cancel_err, job_pre_start_err, probe_err,
        settings_err, tape_feed_err, wifi_brother, wifi_epson,
        wifi_identity_commit::{
            WifiIdentityCommitRequest, check_existing_wifi_anchors_for_setup,
            commit_verified_wifi_identity,
        },
        wifi_vc500w,
    },
    wifi::{
        WifiError, WifiLease,
        permit::WifiPermitLease,
        pool::{WifiAcquirePurpose, WifiAcquireRequest},
    },
};
use lp_agent_proto::{
    AgentCatalog, DEFAULT_WIFI_DIRECT_TCP_PORT, DeviceCancelRequest, DeviceCancelResult,
    DeviceProbeRequest, DeviceProbeResult, DeviceSettingsRequest, DeviceSettingsResult,
    DeviceTapeFeedRequest, DeviceTapeFeedResult, ErrorCode, JobDispatch, JobProgress, JobResult,
    ScannedWifiAp, TransportKind, TransportPlan, WifiDirectNetProtocol, WifiSecurityKind,
};
use std::{net::Ipv4Addr, time::Duration};
use tokio::sync::mpsc;

/// Executes a read-only Wi-Fi Direct probe, honoring `req.no_connect` for background polling.
pub(crate) async fn probe_wifi(
    manager: &DeviceManager,
    req: &DeviceProbeRequest,
) -> DeviceProbeResult {
    if !manager.has_wifi_direct() {
        return probe_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "当前系统暂不支持无线直连",
        );
    }

    let slot = manager.slot_for(TransportKind::WifiDirect, &req.device_key);
    let Ok(_lock_guard) = slot.lock.try_lock() else {
        return probe_err(
            &req.device_key,
            ErrorCode::DeviceBusyPrinting,
            "设备正在打印",
        );
    };

    let catalog = manager.catalog().current();
    let Some(dev) = resolve_known_wifi_device(
        manager,
        &catalog,
        &req.device_key,
        req.adapter.as_deref(),
        req.model.as_deref(),
    ) else {
        return probe_err(
            &req.device_key,
            ErrorCode::DeviceNotFound,
            "未找到无线直连设备",
        );
    };

    let purpose = if req.no_connect {
        WifiAcquirePurpose::BackgroundPoll
    } else {
        WifiAcquirePurpose::InteractiveOp
    };

    let mut guard = match manager
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: &req.device_key,
            ssid: &dev.ssid,
            bssid: dev.bssid.as_deref(),
            security: dev.security,
            catalog_rule: dev.wifi_rule(),
            explicit_passphrase: None,
            purpose,
            connect_timeout: None,
        })
        .await
    {
        Ok(g) => g,
        Err(WifiError::NotConnected) if req.no_connect => {
            return probe_err(
                &req.device_key,
                ErrorCode::DeviceNotFound,
                "设备当前未建立无线直连",
            );
        }
        Err(err) => return probe_err(&req.device_key, err.to_error_code(), err.to_string()),
    };

    let lease_bssid = guard.lease().bssid.clone();
    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(manager.config().default_probe_timeout);
    let (res, serial) = run_protocol_probe_on_lease(
        manager,
        guard.lease(),
        guard.permit(),
        &dev,
        &catalog,
        &slot,
        None,
        timeout,
    )
    .await;

    let verify_permit = guard.permit().clone();
    let pre_check_mismatch = if res.ok {
        let mut pre_id = identity_from_identified(&dev);
        if pre_id.bssid.is_none() {
            pre_id.bssid = lease_bssid.clone();
        }
        if let Some(ref hint) = res.model_hint {
            pre_id.model = Some(hint.clone());
        }
        pre_id.serial = serial.clone();
        pre_id.confirmed = true;
        check_existing_wifi_anchors_for_setup(manager, &req.device_key, &dev.ssid, &pre_id).is_err()
    } else {
        false
    };
    if verify_permit.check().is_err()
        || pre_check_mismatch
        || (!res.ok && res.error_code == Some(ErrorCode::DeviceDetached))
    {
        guard.mark_link_broken();
    }
    guard.finish().await;

    if verify_permit.check().is_err() {
        return probe_err(
            &req.device_key,
            ErrorCode::DeviceDetached,
            "无线直连许可已撤销，已中止设备探测",
        );
    }

    if res.ok {
        let mut prospective = dev.clone();
        if prospective.bssid.is_none() && lease_bssid.is_some() {
            prospective.bssid = lease_bssid.clone();
        }
        let mut prospective_identity = identity_from_identified(&prospective);
        if let Some(hint) = res.model_hint.clone() {
            prospective_identity.model = Some(hint);
        }
        prospective_identity.serial = serial.clone();
        prospective_identity.confirmed = true;

        if let Err((code, msg)) = commit_verified_wifi_identity(
            manager,
            WifiIdentityCommitRequest {
                device_key: &req.device_key,
                ssid: &prospective.ssid,
                passphrase: None,
                identity: prospective_identity,
                only_if_secret_present: true,
                require_serial_proof_for_new_bssid: true,
            },
        ) {
            if code == ErrorCode::ModelMismatch {
                let _ = manager
                    .wifi_pool()
                    .disconnect(Some(&req.device_key), None)
                    .await;
                manager
                    .wifi_state()
                    .lock()
                    .expect("wifi state lock poisoned")
                    .downgrade_to_unconfirmed(&req.device_key);
            }
            return probe_err(&req.device_key, code, msg);
        }

        let mut state = manager
            .wifi_state()
            .lock()
            .expect("wifi state lock poisoned");
        let _ = state.apply_confirmed_identity(
            &req.device_key,
            &catalog,
            res.model_hint.as_deref(),
            serial,
        );
        state.record_live_verification(LiveWifiVerificationProof::from_verified_live_probe(
            &req.device_key,
            &prospective.ssid,
            lease_bssid,
        ));
    }

    res
}

/// Executes a dispatched print job over Wi-Fi Direct for all 6 supported printer families.
pub(crate) async fn execute_wifi_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    dispatch: &JobDispatch,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if !manager.has_wifi_direct() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::UnsupportedOperation,
            "当前系统暂不支持无线直连",
            None,
        );
    }

    if !matches!(
        dispatch.transport_plan,
        TransportPlan::BrotherWifiDirect(_)
            | TransportPlan::BrotherQlWifiDirect(_)
            | TransportPlan::BrotherQl2WifiDirect(_)
            | TransportPlan::BrotherTdRjWifiDirect(_)
            | TransportPlan::BrotherVc500wWifiDirect(_)
            | TransportPlan::EpsonWifiDirect(_)
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "传输计划与无线直连通道不匹配",
            None,
        );
    }

    let catalog = manager.catalog().current();
    let Some(dev) = resolve_known_wifi_device(
        manager,
        &catalog,
        &dispatch.device_key,
        Some(&dispatch.adapter),
        Some(&dispatch.model),
    ) else {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceNotFound,
            "未找到无线直连设备",
            None,
        );
    };

    let mut guard = match manager
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: &dispatch.device_key,
            ssid: &dev.ssid,
            bssid: dev.bssid.as_deref(),
            security: dev.security,
            catalog_rule: dev.wifi_rule(),
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::PrintJob,
            connect_timeout: None,
        })
        .await
    {
        Ok(g) => g,
        Err(err) => {
            let busy = matches!(err, WifiError::NicBusy(_) | WifiError::DeviceBusyPrinting);
            return job_pre_start_err(dispatch, busy, err.to_error_code(), err.to_string(), None);
        }
    };

    let fallback_ip = dev.wifi_rule().and_then(|r| r.fallback_ipv4());
    let rule_tcp_port = dev
        .wifi_rule()
        .map(|r| r.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    let mut link_broken = false;

    let result = match &dispatch.transport_plan {
        TransportPlan::BrotherWifiDirect(plan) => {
            wifi_brother::execute_brother_pt_wifi_job(
                manager,
                guard.lease(),
                guard.permit(),
                slot,
                &catalog,
                fallback_ip,
                dispatch,
                plan,
                payload,
                progress_tx,
                &mut link_broken,
            )
            .await
        }
        TransportPlan::BrotherQlWifiDirect(plan) => {
            wifi_brother::execute_brother_ql_wifi_job(
                manager,
                guard.lease(),
                guard.permit(),
                slot,
                &catalog,
                fallback_ip,
                dispatch,
                plan,
                payload,
                progress_tx,
                &mut link_broken,
            )
            .await
        }
        TransportPlan::BrotherQl2WifiDirect(plan) => {
            wifi_brother::execute_brother_ql2_wifi_job(
                manager,
                guard.lease(),
                guard.permit(),
                slot,
                &catalog,
                fallback_ip,
                dispatch,
                plan,
                payload,
                progress_tx,
                &mut link_broken,
            )
            .await
        }
        TransportPlan::BrotherTdRjWifiDirect(plan) => {
            wifi_brother::execute_brother_tdrj_wifi_job(
                manager,
                guard.lease(),
                guard.permit(),
                slot,
                &catalog,
                fallback_ip,
                dispatch,
                plan,
                payload,
                progress_tx,
                &mut link_broken,
            )
            .await
        }
        TransportPlan::BrotherVc500wWifiDirect(plan) => {
            wifi_vc500w::execute_brother_vc500w_wifi_job(
                manager,
                guard.lease(),
                guard.permit(),
                fallback_ip,
                rule_tcp_port,
                dispatch,
                plan,
                payload,
                progress_tx,
                &mut link_broken,
            )
            .await
        }
        TransportPlan::EpsonWifiDirect(plan) => {
            wifi_epson::execute_epson_wifi_job(
                manager,
                guard.lease(),
                guard.permit(),
                &catalog,
                fallback_ip,
                dispatch,
                plan,
                payload,
                progress_tx,
                &mut link_broken,
            )
            .await
        }
        _ => unreachable!("checked above"),
    };

    if link_broken {
        guard.mark_link_broken();
    }
    guard.finish().await;
    result
}

/// Executes an Epson Wi-Fi Direct tape feed / feed-and-cut maintenance request.
pub(crate) async fn tape_feed_wifi(
    manager: &DeviceManager,
    req: &DeviceTapeFeedRequest,
) -> DeviceTapeFeedResult {
    if !manager.has_wifi_direct() {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "当前系统暂不支持无线直连",
        );
    }
    let slot = manager.slot_for(TransportKind::WifiDirect, &req.device_key);
    let Ok(_lock_guard) = slot.lock.try_lock() else {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::DeviceBusyPrinting,
            "设备正在执行其他任务",
        );
    };
    let Some(_conc_permit) =
        manager.try_acquire_concurrency(TransportKind::WifiDirect, &req.device_key)
    else {
        return tape_feed_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };
    let _printing = PrintingFlagGuard::new(slot.clone());
    let _write = manager.enter_write_activity();

    let catalog = manager.catalog().current();
    let model_hint = (!req.model.trim().is_empty()).then_some(req.model.as_str());
    let Some(dev) = resolve_known_wifi_device(manager, &catalog, &req.device_key, None, model_hint)
    else {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::DeviceNotFound,
            "未找到无线直连设备",
        );
    };
    if dev.adapter != "epson_labelworks" {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该设备不支持进带操作",
        );
    }

    let mut guard = match manager
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: &req.device_key,
            ssid: &dev.ssid,
            bssid: dev.bssid.as_deref(),
            security: dev.security,
            catalog_rule: dev.wifi_rule(),
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: None,
        })
        .await
    {
        Ok(g) => g,
        Err(err) => return tape_feed_err(&req.device_key, err.to_error_code(), err.to_string()),
    };

    let fallback_ip = dev.wifi_rule().and_then(|r| r.fallback_ipv4());
    let tcp_port = dev
        .wifi_rule()
        .map(|r| r.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    let mut link_broken = false;
    let res = wifi_epson::execute_epson_tape_feed_wifi(
        manager,
        guard.lease(),
        guard.permit(),
        fallback_ip,
        tcp_port,
        req,
        &mut link_broken,
    )
    .await;
    if link_broken {
        guard.mark_link_broken();
    }
    guard.finish().await;
    res
}

/// Executes an Epson Wi-Fi Direct persistent device-settings read or write request.
pub(crate) async fn device_settings_wifi(
    manager: &DeviceManager,
    req: &DeviceSettingsRequest,
) -> DeviceSettingsResult {
    if !manager.has_wifi_direct() {
        return settings_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "当前系统暂不支持无线直连",
        );
    }
    let slot = manager.slot_for(TransportKind::WifiDirect, &req.device_key);
    let Ok(_lock_guard) = slot.lock.try_lock() else {
        return settings_err(
            &req.device_key,
            ErrorCode::DeviceBusyPrinting,
            "设备正在执行其他任务",
        );
    };
    let Some(_conc_permit) =
        manager.try_acquire_concurrency(TransportKind::WifiDirect, &req.device_key)
    else {
        return settings_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };
    let _printing = PrintingFlagGuard::new(slot.clone());
    let _write = manager.enter_write_activity();

    let catalog = manager.catalog().current();
    let model_hint = (!req.model.trim().is_empty()).then_some(req.model.as_str());
    let Some(dev) = resolve_known_wifi_device(manager, &catalog, &req.device_key, None, model_hint)
    else {
        return settings_err(
            &req.device_key,
            ErrorCode::DeviceNotFound,
            "未找到无线直连设备",
        );
    };
    if dev.adapter != "epson_labelworks" {
        return settings_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该设备不支持持久设置",
        );
    }

    let mut guard = match manager
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: &req.device_key,
            ssid: &dev.ssid,
            bssid: dev.bssid.as_deref(),
            security: dev.security,
            catalog_rule: dev.wifi_rule(),
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: None,
        })
        .await
    {
        Ok(g) => g,
        Err(err) => return settings_err(&req.device_key, err.to_error_code(), err.to_string()),
    };

    let fallback_ip = dev.wifi_rule().and_then(|r| r.fallback_ipv4());
    let tcp_port = dev
        .wifi_rule()
        .map(|r| r.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    let mut link_broken = false;
    let res = wifi_epson::execute_epson_settings_wifi(
        manager,
        guard.lease(),
        guard.permit(),
        fallback_ip,
        tcp_port,
        req,
        &mut link_broken,
    )
    .await;
    if link_broken {
        guard.mark_link_broken();
    }
    guard.finish().await;
    res
}

/// Sends a Wi-Fi Direct device cancel command (currently Brother QL2 `661 * 0x00 + ESC i CAN`).
pub(crate) async fn cancel_wifi(
    manager: &DeviceManager,
    req: &DeviceCancelRequest,
) -> DeviceCancelResult {
    if !manager.has_wifi_direct() {
        return cancel_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "当前系统暂不支持无线直连",
        );
    }
    let slot = manager.slot_for(TransportKind::WifiDirect, &req.device_key);
    let Ok(_lock_guard) = slot.lock.try_lock() else {
        return cancel_err(
            &req.device_key,
            ErrorCode::DeviceBusyPrinting,
            "设备正在执行其他任务",
        );
    };
    let Some(_conc_permit) =
        manager.try_acquire_concurrency(TransportKind::WifiDirect, &req.device_key)
    else {
        return cancel_err(&req.device_key, ErrorCode::AgentBusy, "代理繁忙");
    };
    let _printing = PrintingFlagGuard::new(slot.clone());
    let _write = manager.enter_write_activity();

    let catalog = manager.catalog().current();
    let Some(dev) = resolve_known_wifi_device(
        manager,
        &catalog,
        &req.device_key,
        req.adapter.as_deref(),
        req.model.as_deref(),
    ) else {
        return cancel_err(
            &req.device_key,
            ErrorCode::DeviceNotFound,
            "未找到无线直连设备",
        );
    };
    let is_ql2 = dev.adapter.eq_ignore_ascii_case("brother_ql2")
        || req
            .adapter
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case("brother_ql2"));
    if !is_ql2 {
        return cancel_err(
            &req.device_key,
            ErrorCode::UnsupportedOperation,
            "该设备不支持取消指令",
        );
    }

    let mut guard = match manager
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: &req.device_key,
            ssid: &dev.ssid,
            bssid: dev.bssid.as_deref(),
            security: dev.security,
            catalog_rule: dev.wifi_rule(),
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: None,
        })
        .await
    {
        Ok(g) => g,
        Err(err) => return cancel_err(&req.device_key, err.to_error_code(), err.to_string()),
    };

    let fallback_ip = dev.wifi_rule().and_then(|r| r.fallback_ipv4());
    let tcp_port = dev
        .wifi_rule()
        .map(|r| r.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);
    let timeout = req
        .timeout_ms
        .map(Duration::from_millis)
        .unwrap_or(manager.config().default_probe_timeout);
    let mut link_broken = false;
    let res = wifi_brother::cancel_brother_ql2_wifi(
        guard.lease(),
        guard.permit(),
        &req.device_key,
        fallback_ip,
        tcp_port,
        timeout,
        &mut link_broken,
    )
    .await;
    if link_broken {
        guard.mark_link_broken();
    }
    guard.finish().await;
    res
}

fn resolve_known_wifi_device(
    manager: &DeviceManager,
    catalog: &AgentCatalog,
    device_key: &str,
    adapter_hint: Option<&str>,
    model_hint: Option<&str>,
) -> Option<IdentifiedWifiDevice> {
    let mut state = manager
        .wifi_state()
        .lock()
        .expect("wifi state lock poisoned");
    state.hydrate_from_secrets(manager.wifi_pool(), catalog);
    if let Some(identified) = state.get_identified(device_key) {
        return Some(identified);
    }
    if let Some(record) = manager
        .wifi_pool()
        .secrets()
        .list_persisted_devices()
        .into_iter()
        .find(|r| r.device_key == device_key)
    {
        let ap = ScannedWifiAp {
            ssid: record.ssid,
            bssid: record
                .identity
                .bssid
                .or_else(|| extract_bssid_from_key(device_key)),
            signal_percent: None,
            security: record
                .identity
                .security
                .unwrap_or(WifiSecurityKind::Wpa2Psk),
        };
        if let Some(mut custom) = build_custom_wifi_device(catalog, &ap, adapter_hint, model_hint) {
            custom.device_key = device_key.to_owned();
            if custom.serial.is_none() {
                custom.serial = record.identity.serial;
            }
            state.upsert_device(custom.clone(), false, true);
            return Some(custom);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_protocol_probe_on_lease(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    dev: &IdentifiedWifiDevice,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    epson_status_length: Option<u8>,
    timeout: Duration,
) -> (DeviceProbeResult, Option<String>) {
    if let Err(err) = permit.check() {
        return (
            probe_err(&dev.device_key, err.to_error_code(), err.to_string()),
            None,
        );
    }
    let protocol =
        dev.wifi_rule()
            .map(|r| r.protocol)
            .unwrap_or_else(|| match dev.adapter.as_str() {
                "brother_vc500w" => WifiDirectNetProtocol::BrotherVc500wTcp9100,
                "brother_ql2" => WifiDirectNetProtocol::BrotherQl2SnmpTcp9100,
                "epson_labelworks" => WifiDirectNetProtocol::EpsonTprtTcp9100,
                _ => WifiDirectNetProtocol::BrotherSnmpTcp9100,
            });
    let fallback_ip: Option<Ipv4Addr> = dev.wifi_rule().and_then(|r| r.fallback_ipv4());
    let tcp_port = dev
        .wifi_rule()
        .map(|r| r.tcp_port)
        .unwrap_or(DEFAULT_WIFI_DIRECT_TCP_PORT);

    match protocol {
        WifiDirectNetProtocol::BrotherSnmpTcp9100
        | WifiDirectNetProtocol::BrotherQl2SnmpTcp9100 => {
            wifi_brother::probe_brother_32b_wifi(
                lease,
                permit,
                &dev.device_key,
                catalog,
                slot,
                fallback_ip,
                tcp_port,
                true,
                protocol == WifiDirectNetProtocol::BrotherQl2SnmpTcp9100,
                timeout,
                manager.config().brother_stale_drain_timeout,
            )
            .await
        }
        WifiDirectNetProtocol::BrotherVc500wTcp9100 => {
            wifi_vc500w::probe_brother_vc500w_wifi(
                lease,
                permit,
                &dev.device_key,
                fallback_ip,
                tcp_port,
                timeout,
            )
            .await
        }
        WifiDirectNetProtocol::EpsonTprtTcp9100 => {
            let res = wifi_epson::probe_epson_wifi(
                lease,
                permit,
                &dev.device_key,
                catalog,
                fallback_ip,
                epson_status_length.or_else(|| dev.wifi_rule().and_then(|r| r.status_length)),
                timeout,
            )
            .await;
            (res, None)
        }
    }
}
