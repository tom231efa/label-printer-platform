//! Wi-Fi Direct credential management, scan, host assessment, and disconnect RPC handlers.

#[path = "wifi_rpc_control.rs"]
mod control;
#[path = "wifi_rpc_helpers.rs"]
mod helpers;

pub(crate) use control::{clear_wifi_credential, disconnect_wifi, set_wifi_credential};

use self::helpers::log_assessment_change;
use crate::{
    agent_warn,
    identify_wifi::diagnose_wifi_ap,
    session::DeviceManager,
    wifi::{PrimaryUplinkKind, WifiError, uplink::WifiHostAssessment},
};
use lp_agent_proto::{
    ErrorCode, ReportedDevice, TransportKind, WifiDirectHostStatus, WifiScanRequest, WifiScanResult,
};
use std::collections::HashSet;

/// Synchronizes `WifiDiscoveryState` from the authoritative permit snapshot (accounting for TTL
/// expiry) without invoking a fresh OS `inspect_host` call.
pub(crate) fn sync_wifi_state_from_permit(manager: &DeviceManager) -> Option<WifiHostAssessment> {
    if !manager.has_wifi_direct() {
        return None;
    }
    let now = tokio::time::Instant::now();
    let snap = manager.wifi_pool().permit_snapshot();
    let assessment = if snap.is_fresh_at(now)
        && let Some(a) = snap.assessment.clone()
    {
        a
    } else {
        let status = snap.effective_host_status_at(now);
        WifiHostAssessment {
            primary_uplink: match status {
                WifiDirectHostStatus::WirelessUplinkDisabled => PrimaryUplinkKind::Wireless,
                _ => PrimaryUplinkKind::Unknown,
            },
            host_status: status,
            interfaces: Vec::new(),
            eligible_nic_ids: Vec::new(),
            scan_restricted_by_location: status == WifiDirectHostStatus::LocationPermissionDenied,
        }
    };
    let disabled = matches!(
        assessment.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled | WifiDirectHostStatus::UplinkUnknown
    );
    let mut state = manager
        .wifi_state()
        .lock()
        .expect("wifi state lock poisoned");
    log_assessment_change(state.last_assessment().as_ref(), &assessment);
    if disabled {
        state.clear_scan_visibility_for_disabled_uplink();
    }
    state.set_assessment(assessment.clone());
    Some(assessment)
}

/// Refreshes host Wi-Fi Direct assessment (without invoking scans) and updates the single
/// authoritative permit. On any inspect error, timeout, or non-wired uplink, the permit is
/// immediately revoked (never reusing a stale `Ready`), managed links are torn down, and scan
/// visibility is cleared.
pub(crate) async fn assess_wifi_host(manager: &DeviceManager) -> Option<WifiHostAssessment> {
    if !manager.has_wifi_direct() {
        return None;
    }
    match manager.wifi_pool().assess_host().await {
        Ok(assessment) => {
            let disabled = matches!(
                assessment.host_status,
                WifiDirectHostStatus::WirelessUplinkDisabled | WifiDirectHostStatus::UplinkUnknown
            );
            {
                let mut state = manager
                    .wifi_state()
                    .lock()
                    .expect("wifi state lock poisoned");
                log_assessment_change(state.last_assessment().as_ref(), &assessment);
                if disabled {
                    state.clear_scan_visibility_for_disabled_uplink();
                }
                state.set_assessment(assessment.clone());
            }
            Some(assessment)
        }
        Err(err) => {
            agent_warn!("wifi", "评估无线直连网卡状态失败，已撤销许可 reason={err}");
            // `pool.assess_host()` already revoked the permit and triggered teardown. Never reuse
            // a stale `Ready` assessment on timeout, IO failure, or incomplete response.
            let status = err
                .to_host_status()
                .unwrap_or(WifiDirectHostStatus::UplinkUnknown);
            let primary_uplink = match status {
                WifiDirectHostStatus::WirelessUplinkDisabled => PrimaryUplinkKind::Wireless,
                _ => PrimaryUplinkKind::Unknown,
            };
            let assessment = WifiHostAssessment {
                primary_uplink,
                host_status: status,
                interfaces: Vec::new(),
                eligible_nic_ids: Vec::new(),
                scan_restricted_by_location: status
                    == WifiDirectHostStatus::LocationPermissionDenied,
            };
            let mut state = manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned");
            log_assessment_change(state.last_assessment().as_ref(), &assessment);
            state.clear_scan_visibility_for_disabled_uplink();
            state.set_assessment(assessment.clone());
            Some(assessment)
        }
    }
}

/// Lists all currently tracked Wi-Fi Direct printers (scanned, registered, or actively connected)
/// without applying the local selection filter (used by local CLI / setup).
pub(crate) async fn list_wifi_devices_unfiltered(manager: &DeviceManager) -> Vec<ReportedDevice> {
    if !manager.has_wifi_direct() {
        return Vec::new();
    }
    let _ = manager.wifi_pool().reap_expired().await;
    let assessment = assess_wifi_host(manager).await;
    let scan_restricted = assessment
        .as_ref()
        .is_some_and(|a| a.scan_restricted_by_location);
    let eligible = assessment.map(|a| a.eligible_nic_ids).unwrap_or_default();
    let catalog = manager.catalog().current();
    let mut state = manager
        .wifi_state()
        .lock()
        .expect("wifi state lock poisoned");
    state.hydrate_from_secrets(manager.wifi_pool(), &catalog);
    state.build_reported_devices(manager.wifi_pool(), &eligible, scan_restricted)
}

/// Lists tracked Wi-Fi Direct printers permitted by the active device selection filter without
/// triggering a new OS scan.
pub(crate) async fn list_wifi_devices(manager: &DeviceManager) -> Vec<ReportedDevice> {
    if manager.is_selection_enforced() && !manager.should_run_bg_wifi_scan() {
        if !manager.is_selection_configured() {
            let _ = manager.filter_reported_devices(Vec::new());
        }
        return Vec::new();
    }
    let all = list_wifi_devices_unfiltered(manager).await;
    manager.filter_reported_devices(all)
}

/// Executes a bounded Wi-Fi Direct scan (`wifi.scan` RPC or periodic 60 s background scan).
pub(crate) async fn scan_wifi_direct(
    manager: &DeviceManager,
    req: &WifiScanRequest,
) -> WifiScanResult {
    if !manager.has_wifi_direct() {
        return WifiScanResult {
            ok: false,
            devices: Vec::new(),
            unrecognized_ssids: Vec::new(),
            host_status: Some(WifiDirectHostStatus::Unsupported),
            error_code: Some(ErrorCode::UnsupportedOperation),
            error_message: Some("当前系统暂不支持无线直连".into()),
        };
    }

    if manager.is_selection_enforced() && !manager.should_run_bg_wifi_scan() {
        let assessment = assess_wifi_host(manager).await;
        if !manager.is_selection_configured() {
            let _ = manager.filter_reported_devices(Vec::new());
        }
        return WifiScanResult {
            ok: true,
            devices: Vec::new(),
            unrecognized_ssids: Vec::new(),
            host_status: assessment.map(|a| a.host_status),
            error_code: None,
            error_message: None,
        };
    }

    let pool = manager.wifi_pool();
    let _ = pool.reap_expired().await;
    let allow_unrecognized = req.include_unrecognized && !manager.is_selection_enforced();

    match pool.scan().await {
        Ok(outcome) => {
            let assessment = assess_wifi_host(manager).await;
            if let Err(err) = pool
                .verify_permit_generation(outcome.permit_generation, Some(&outcome.scanned_nic_id))
            {
                let host_status = err
                    .to_host_status()
                    .or_else(|| assessment.as_ref().map(|a| a.host_status));
                return WifiScanResult {
                    ok: false,
                    devices: Vec::new(),
                    unrecognized_ssids: Vec::new(),
                    host_status,
                    error_code: Some(err.to_error_code()),
                    error_message: Some(err.to_string()),
                };
            }
            let host_status = assessment
                .as_ref()
                .map(|a| a.host_status)
                .unwrap_or(outcome.host_status);
            let eligible = assessment
                .map(|a| a.eligible_nic_ids)
                .unwrap_or_else(|| vec![outcome.scanned_nic_id.clone()]);
            let catalog = manager.catalog().current();

            let mut unrecognized = Vec::new();
            let mut seen_keys = HashSet::new();
            let mut state = manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned");
            if let Err(err) = pool
                .verify_permit_generation(outcome.permit_generation, Some(&outcome.scanned_nic_id))
            {
                return WifiScanResult {
                    ok: false,
                    devices: Vec::new(),
                    unrecognized_ssids: Vec::new(),
                    host_status: err.to_host_status().or(Some(host_status)),
                    error_code: Some(err.to_error_code()),
                    error_message: Some(err.to_string()),
                };
            }
            state.hydrate_from_secrets(pool, &catalog);
            state.begin_scan_bssid_candidates();

            for ap in &outcome.aps {
                let diag_res = diagnose_wifi_ap(&catalog, ap);
                if let Some(matched) =
                    state.match_and_update_registered_for_scan(ap, diag_res.as_ref().ok(), |key| {
                        manager.is_device_selected(TransportKind::WifiDirect, key)
                    })
                {
                    seen_keys.insert(matched.matched_key);
                    continue;
                }
                match diag_res {
                    Ok(identified) => {
                        seen_keys.insert(identified.device_key.clone());
                        state.upsert_device(identified, true, false);
                    }
                    Err(_) => {
                        if allow_unrecognized && !ap.ssid.trim().is_empty() {
                            unrecognized.push(ap.clone());
                        }
                    }
                }
            }

            // Never debounce away a device that is currently associated on another NIC.
            let connected_keys = state.connected_keys(pool);
            for key in connected_keys {
                seen_keys.insert(key);
            }

            state.apply_scan_debounce(&seen_keys, pool);
            let devices = state.build_reported_devices(pool, &eligible, false);
            drop(state);
            let devices = manager.filter_reported_devices(devices);
            WifiScanResult {
                ok: true,
                devices,
                unrecognized_ssids: unrecognized,
                host_status: Some(host_status),
                error_code: None,
                error_message: None,
            }
        }
        Err(err) => {
            let mut assessment = assess_wifi_host(manager).await;
            if let Some(err_status) = err.to_host_status() {
                let updated = match assessment.take() {
                    Some(mut a) => {
                        a.host_status = err_status;
                        a.scan_restricted_by_location =
                            err_status == WifiDirectHostStatus::LocationPermissionDenied;
                        if !matches!(
                            err_status,
                            WifiDirectHostStatus::Ready
                                | WifiDirectHostStatus::LocationPermissionDenied
                                | WifiDirectHostStatus::PermissionDenied
                        ) {
                            a.eligible_nic_ids.clear();
                        }
                        a
                    }
                    None => WifiHostAssessment {
                        primary_uplink: match err_status {
                            WifiDirectHostStatus::WirelessUplinkDisabled => {
                                PrimaryUplinkKind::Wireless
                            }
                            WifiDirectHostStatus::UplinkUnknown
                            | WifiDirectHostStatus::Unsupported => PrimaryUplinkKind::Unknown,
                            _ => PrimaryUplinkKind::Wired,
                        },
                        host_status: err_status,
                        interfaces: Vec::new(),
                        eligible_nic_ids: Vec::new(),
                        scan_restricted_by_location: err_status
                            == WifiDirectHostStatus::LocationPermissionDenied,
                    },
                };
                manager
                    .wifi_state()
                    .lock()
                    .expect("wifi state lock poisoned")
                    .set_assessment(updated.clone());
                assessment = Some(updated);
            }
            let host_status = err
                .to_host_status()
                .or_else(|| assessment.as_ref().map(|a| a.host_status));
            let scan_restricted = matches!(err, WifiError::LocationPermissionDenied(_))
                || assessment
                    .as_ref()
                    .is_some_and(|a| a.scan_restricted_by_location);
            let eligible = assessment.map(|a| a.eligible_nic_ids).unwrap_or_default();
            let catalog = manager.catalog().current();
            let mut state = manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned");
            state.hydrate_from_secrets(pool, &catalog);
            let devices = state.build_reported_devices(pool, &eligible, scan_restricted);
            drop(state);
            let devices = manager.filter_reported_devices(devices);
            WifiScanResult {
                ok: false,
                devices,
                unrecognized_ssids: Vec::new(),
                host_status,
                error_code: Some(err.to_error_code()),
                error_message: Some(err.to_string()),
            }
        }
    }
}
