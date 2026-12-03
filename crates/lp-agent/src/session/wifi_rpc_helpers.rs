//! Helper utilities for Wi-Fi Direct RPC handlers (`wifi_rpc.rs`): assessment change logging
//! and candidate device construction/hydration from scanned/persisted identity.

use crate::{
    agent_info, agent_warn,
    identify_wifi::{IdentifiedWifiDevice, build_custom_wifi_device, identify_wifi_by_ssid},
    session::{DeviceManager, wifi_ops::extract_bssid_from_key},
    wifi::uplink::WifiHostAssessment,
};
use lp_agent_proto::{
    AgentCatalog, ErrorCode, ScannedWifiAp, WifiDirectHostStatus, WifiSecurityKind,
    WifiSetCredentialRequest,
};

pub(super) fn log_assessment_change(prev: Option<&WifiHostAssessment>, next: &WifiHostAssessment) {
    let changed = prev.is_none_or(|p| {
        p.primary_uplink != next.primary_uplink || p.host_status != next.host_status
    });
    if !changed {
        return;
    }
    let prev_desc = prev
        .map(|p| format!("{:?}/{:?}", p.primary_uplink, p.host_status))
        .unwrap_or_else(|| "none".into());
    if matches!(
        next.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled | WifiDirectHostStatus::UplinkUnknown
    ) {
        agent_warn!(
            "wifi",
            "无线直连状态变更 prev={} primary_uplink={:?} host_status={:?} action=disabled",
            prev_desc,
            next.primary_uplink,
            next.host_status
        );
    } else {
        agent_info!(
            "wifi",
            "无线直连状态判定 prev={} primary_uplink={:?} host_status={:?} eligible_nics={}",
            prev_desc,
            next.primary_uplink,
            next.host_status,
            next.eligible_nic_ids.len()
        );
    }
}

pub(super) fn build_or_update_candidate_device(
    manager: &DeviceManager,
    catalog: &AgentCatalog,
    req: &WifiSetCredentialRequest,
    security: WifiSecurityKind,
) -> Result<IdentifiedWifiDevice, (ErrorCode, String)> {
    let device_key = req.device_key.trim();
    let ssid = req.ssid.as_str();
    let existing = manager
        .wifi_state()
        .lock()
        .expect("wifi state lock poisoned")
        .get_identified(device_key);

    let bssid = existing
        .as_ref()
        .and_then(|e| e.bssid.clone())
        .or_else(|| extract_bssid_from_key(device_key));
    let effective_security = if security == WifiSecurityKind::Unknown {
        existing
            .as_ref()
            .map(|e| e.security)
            .unwrap_or(WifiSecurityKind::Unknown)
    } else {
        security
    };

    let mut dev = if let Ok(matched) =
        identify_wifi_by_ssid(catalog, ssid, bssid.as_deref(), effective_security)
    {
        if let Some(req_adapter) = req
            .adapter
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && !matched.adapter.is_empty()
            && matched.adapter != req_adapter
        {
            return Err((ErrorCode::ModelMismatch, "设备身份与记录不符".into()));
        }
        if let Some(req_model) = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(ref matched_model) = matched.catalog_model
            && !matched_model.model.eq_ignore_ascii_case(req_model)
        {
            return Err((ErrorCode::ModelMismatch, "设备身份与记录不符".into()));
        }
        matched
    } else {
        let ap = ScannedWifiAp {
            ssid: ssid.to_owned(),
            bssid: bssid.clone(),
            signal_percent: existing.as_ref().and_then(|e| e.signal_percent),
            security: effective_security,
        };
        if let Some(custom) = build_custom_wifi_device(
            catalog,
            &ap,
            req.adapter
                .as_deref()
                .or_else(|| existing.as_ref().map(|e| e.adapter.as_str())),
            req.model.as_deref().or_else(|| {
                existing
                    .as_ref()
                    .and_then(|e| e.catalog_model.as_ref().map(|m| m.model.as_str()))
            }),
        ) {
            custom
        } else {
            return Err((
                ErrorCode::DeviceNotWhitelisted,
                "未匹配无线直连机型白名单，请指定机型或驱动族".into(),
            ));
        }
    };

    dev.device_key = device_key.to_owned();
    if let Some(prev) = existing {
        if dev.signal_percent.is_none() {
            dev.signal_percent = prev.signal_percent;
        }
        if dev.bssid.is_none() {
            dev.bssid = prev.bssid;
        }
        if prev.ssid == dev.ssid && prev.serial.is_some() {
            dev.serial = prev.serial;
        }
    }
    Ok(dev)
}
