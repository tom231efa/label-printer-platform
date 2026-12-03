//! Discovery cache, scan-visibility debounce, secret-store hydration, and host-assessment state
//! for Wi-Fi Direct printers managed by [`crate::session::DeviceManager`].

#[path = "wifi_manager.rs"]
mod manager;
#[path = "wifi_scan_match.rs"]
mod scan_match;

use crate::{
    identify_wifi::{
        IdentifiedWifiDevice, WifiScanDebounce, build_custom_wifi_device, identify_wifi_by_ssid,
    },
    wifi::{
        UplinkHint,
        pool::WifiConnectionPool,
        secrets::{PersistedWifiDeviceRecord, WifiDeviceIdentity},
        uplink::{WifiHostAssessment, reported_adapter_id_for_device},
    },
};
use lp_agent_proto::{
    AgentCatalog, IdentificationConfidence, ReportedDevice, ScannedWifiAp, WifiSecurityKind,
};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
};

/// Unforgeable runtime evidence that a Wi-Fi Direct printer completed a live connection +
/// protocol probe + identity-anchor verification in the CURRENT agent run.
///
/// Only live verification paths (`wifi_verify`, `wifi_rpc_control` with `verify=true`, and
/// `wifi_ops::probe_wifi_device`) may construct this token after a passing live probe and
/// authoritative identity commit; scan-only or hydration paths can never mint it.
#[derive(Debug, Clone)]
pub(crate) struct LiveWifiVerificationProof {
    device_key: String,
    ssid: String,
    verified_bssid: Option<String>,
}

impl LiveWifiVerificationProof {
    pub(crate) fn from_verified_live_probe(
        device_key: impl Into<String>,
        ssid: impl Into<String>,
        verified_bssid: Option<String>,
    ) -> Self {
        Self {
            device_key: device_key.into(),
            ssid: ssid.into(),
            verified_bssid,
        }
    }

    pub(super) fn device_key(&self) -> &str {
        &self.device_key
    }

    pub(super) fn ssid(&self) -> &str {
        &self.ssid
    }

    pub(super) fn verified_bssid(&self) -> Option<&str> {
        self.verified_bssid.as_deref()
    }
}

#[derive(Debug, Clone)]
struct TrackedWifiDevice {
    identified: IdentifiedWifiDevice,
    present_in_scan: bool,
    /// True once explicitly registered/configured via `wifi.set_credential` or persisted in
    /// `WifiSecretStore` so direct connect works even when OS location privacy blocks scanning.
    registered: bool,
    /// True once a completed scan observed this device absent (evicted by debounce or absent
    /// while not visible), so a later location-permission denial preserves its offline state.
    observed_offline_by_scan: bool,
    /// Observed BSSIDs matching this entry's SSID when `identified.bssid` is still unbound; never
    /// persisted or trusted until live connect + protocol probe matches recorded anchors.
    pending_bssid_candidates: Vec<String>,
    /// Normalized 12-hex BSSIDs already rejected by live anchor verification so background
    /// auto-verification does not spin on a known impostor AP while still accepting new BSSIDs.
    rejected_bssid_candidates: HashSet<String>,
    /// True when the latest scan only provided name-only (`bssid == None`) evidence without a
    /// matching live verification in this run, OR observed candidate BSSIDs for an unbound entry;
    /// forces `Candidate` + `online = connected` until live verification succeeds in this run.
    awaiting_live_verification: bool,
    /// True when the latest scan saw a name-only (`bssid == None`) AP matching this entry that
    /// still awaits live verification in this run (and has not been rejected on anchor mismatch).
    pending_name_only_verification: bool,
    /// True after a name-only (`bssid == None`) live verification attempt failed anchor matching
    /// so background auto-verification does not spin on a known name-only impostor AP.
    rejected_name_only_verification: bool,
    /// SSID verified via live connect + protocol probe in the CURRENT agent run (minted only via
    /// [`LiveWifiVerificationProof`]; cleared on process restart, offline eviction, or mismatch).
    live_verified_ssid: Option<String>,
}

/// Runtime Wi-Fi Direct discovery, confirmation, and debounce state owned by
/// [`crate::session::DeviceManager`].
pub(crate) struct WifiDiscoveryState {
    devices: HashMap<String, TrackedWifiDevice>,
    debounce: WifiScanDebounce,
    last_assessment: Option<WifiHostAssessment>,
    startup_recovered: bool,
    last_ws_added_ip: Option<Ipv4Addr>,
    last_ws_added_v6: Option<Ipv6Addr>,
    last_ws_local_ip_set: bool,
}

impl WifiDiscoveryState {
    pub(crate) fn new(offline_miss_threshold: u32) -> Self {
        Self {
            devices: HashMap::new(),
            debounce: WifiScanDebounce::new(offline_miss_threshold),
            last_assessment: None,
            startup_recovered: false,
            last_ws_added_ip: None,
            last_ws_added_v6: None,
            last_ws_local_ip_set: false,
        }
    }

    pub(super) fn reset_ws_uplink_tracking(&mut self) {
        self.last_ws_added_ip = None;
        self.last_ws_added_v6 = None;
        self.last_ws_local_ip_set = false;
    }

    pub(super) fn apply_ws_uplink_addrs(
        &mut self,
        hint: &mut UplinkHint,
        platform_local_addr: Option<SocketAddr>,
        platform_peer_addr: Option<SocketAddr>,
    ) {
        crate::wifi::uplink::apply_ws_uplink_addrs(
            hint,
            &mut self.last_ws_added_ip,
            &mut self.last_ws_added_v6,
            &mut self.last_ws_local_ip_set,
            platform_local_addr,
            platform_peer_addr,
        );
    }

    /// Re-evaluates tracked devices against a refreshed catalog without needlessly downgrading
    /// confirmed devices whose model remains present in the new catalog.
    pub(crate) fn refresh_for_catalog(&mut self, catalog: &AgentCatalog) {
        for entry in self.devices.values_mut() {
            if entry.identified.confidence == IdentificationConfidence::Confirmed
                && let Some(ref confirmed_model) = entry.identified.catalog_model
                && let Some(fresh_model) = catalog
                    .models
                    .iter()
                    .find(|m| {
                        m.wifi_direct.is_some()
                            && m.model.eq_ignore_ascii_case(&confirmed_model.model)
                    })
                    .cloned()
            {
                let serial = entry.identified.serial.clone();
                entry.identified = entry
                    .identified
                    .clone()
                    .with_confirmed_model(fresh_model, serial);
                continue;
            }

            let prev = entry.identified.clone();
            if !prev.custom_ssid
                && let Ok(mut fresh) =
                    identify_wifi_by_ssid(catalog, &prev.ssid, prev.bssid.as_deref(), prev.security)
            {
                fresh.device_key = prev.device_key;
                fresh.signal_percent = prev.signal_percent;
                fresh.serial = prev.serial;
                fresh.bssid = prev.bssid;
                entry.identified = fresh;
                continue;
            }

            if prev.custom_ssid
                && let Some(ref wanted_model) = prev.catalog_model
                && let Some(fresh_model) = catalog
                    .models
                    .iter()
                    .find(|m| {
                        m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(&wanted_model.model)
                    })
                    .cloned()
            {
                entry.identified.manufacturer = fresh_model.manufacturer.clone();
                entry.identified.adapter = fresh_model.adapter.clone();
                entry.identified.rule = fresh_model.wifi_direct.clone();
                entry.identified.catalog_model = Some(fresh_model);
                entry.identified.confidence = IdentificationConfidence::Candidate;
                continue;
            }

            entry.identified.confidence = IdentificationConfidence::Candidate;
            entry.identified.catalog_model = None;
            entry.identified.rule = None;
            entry.identified.candidate_models.clear();
        }
    }

    pub(crate) fn last_assessment(&self) -> Option<WifiHostAssessment> {
        self.last_assessment.clone()
    }

    pub(crate) fn set_assessment(&mut self, assessment: WifiHostAssessment) {
        self.last_assessment = Some(assessment);
    }

    /// Marks all tracked Wi-Fi Direct devices offline and removes transient scan-only entries
    /// when the host uplink disables Wi-Fi Direct (pure WLAN or unknown uplink).
    pub(crate) fn clear_scan_visibility_for_disabled_uplink(&mut self) {
        self.devices.retain(|_, entry| entry.registered);
        for entry in self.devices.values_mut() {
            entry.present_in_scan = false;
            entry.observed_offline_by_scan = true;
            entry.pending_bssid_candidates.clear();
            entry.pending_name_only_verification = false;
            entry.live_verified_ssid = None;
        }
    }

    pub(crate) fn take_startup_recovery_needed(&mut self) -> bool {
        if self.startup_recovered {
            false
        } else {
            self.startup_recovered = true;
            true
        }
    }

    pub(super) fn rearm_startup_recovery(&mut self) {
        self.startup_recovered = false;
    }

    pub(crate) fn get_identified(&self, device_key: &str) -> Option<IdentifiedWifiDevice> {
        self.devices.get(device_key).map(|e| e.identified.clone())
    }

    pub(super) fn connected_keys(&self, pool: &WifiConnectionPool) -> Vec<String> {
        self.devices
            .keys()
            .filter(|k| pool.is_device_connected(k))
            .cloned()
            .collect()
    }

    pub(super) fn unmark_registered(&mut self, device_key: &str) {
        if let Some(entry) = self.devices.get_mut(device_key) {
            entry.registered = false;
            if !entry.present_in_scan {
                self.devices.remove(device_key);
            }
        }
    }

    pub(super) fn apply_scan_debounce(
        &mut self,
        seen_keys: &HashSet<String>,
        pool: &WifiConnectionPool,
    ) {
        let evicted = self.debounce.record_scan(seen_keys);
        for key in evicted {
            if let Some(entry) = self.devices.get_mut(&key) {
                entry.present_in_scan = false;
                entry.observed_offline_by_scan = true;
                entry.pending_bssid_candidates.clear();
                entry.awaiting_live_verification = false;
                entry.pending_name_only_verification = false;
                entry.rejected_name_only_verification = false;
                entry.live_verified_ssid = None;
                if !entry.registered && !pool.is_device_connected(&key) {
                    self.devices.remove(&key);
                }
            }
        }
        for (key, entry) in self.devices.iter_mut() {
            if seen_keys.contains(key) {
                entry.observed_offline_by_scan = false;
            } else if !entry.present_in_scan && !pool.is_device_connected(key) {
                entry.observed_offline_by_scan = true;
            }
        }
    }

    pub(super) fn hydrate_from_secrets(
        &mut self,
        pool: &WifiConnectionPool,
        catalog: &AgentCatalog,
    ) {
        for record in pool.secrets().list_persisted_devices() {
            if self.devices.contains_key(&record.device_key) {
                continue;
            }
            if let Some(dev) = hydrate_device_from_record(catalog, &record) {
                self.devices.insert(
                    record.device_key,
                    TrackedWifiDevice {
                        identified: dev,
                        present_in_scan: false,
                        registered: true,
                        observed_offline_by_scan: false,
                        pending_bssid_candidates: Vec::new(),
                        rejected_bssid_candidates: HashSet::new(),
                        awaiting_live_verification: false,
                        pending_name_only_verification: false,
                        rejected_name_only_verification: false,
                        live_verified_ssid: None,
                    },
                );
            }
        }
    }

    pub(crate) fn upsert_device(
        &mut self,
        mut dev: IdentifiedWifiDevice,
        from_scan: bool,
        mark_registered: bool,
    ) {
        let key = dev.device_key.clone();
        let scan_lacks_bssid =
            from_scan && scan_match::normalize_bssid_opt(dev.bssid.as_deref()).is_none();
        if let Some(existing) = self.devices.get_mut(&key) {
            let same_ssid = existing.identified.ssid == dev.ssid;
            let live_verified_here =
                existing.live_verified_ssid.as_deref() == Some(dev.ssid.as_str());
            let allow_inherit_confirmed = !scan_lacks_bssid || live_verified_here;
            if same_ssid
                && allow_inherit_confirmed
                && existing.identified.confidence == IdentificationConfidence::Confirmed
                && dev.confidence != IdentificationConfidence::Confirmed
            {
                dev.catalog_model = existing.identified.catalog_model.clone();
                dev.rule = existing.identified.rule.clone();
                dev.adapter = existing.identified.adapter.clone();
                dev.manufacturer = existing.identified.manufacturer.clone();
                dev.confidence = IdentificationConfidence::Confirmed;
                dev.candidate_models.clear();
            }
            if same_ssid && dev.serial.is_none() {
                dev.serial = existing.identified.serial.clone();
            }
            if dev.bssid.is_none() {
                dev.bssid = existing.identified.bssid.clone();
            }
            if dev.signal_percent.is_none() {
                dev.signal_percent = existing.identified.signal_percent;
            }
            if existing.identified.custom_ssid && same_ssid {
                dev.custom_ssid = true;
            }
            existing.identified = dev;
            if from_scan {
                existing.present_in_scan = true;
                existing.observed_offline_by_scan = false;
                if scan_lacks_bssid {
                    if live_verified_here {
                        existing.awaiting_live_verification = false;
                        existing.pending_name_only_verification = false;
                    } else {
                        existing.awaiting_live_verification = true;
                        if !existing.rejected_name_only_verification {
                            existing.pending_name_only_verification = true;
                        }
                    }
                }
            }
            if mark_registered {
                existing.registered = true;
            }
        } else {
            self.devices.insert(
                key,
                TrackedWifiDevice {
                    identified: dev,
                    present_in_scan: from_scan,
                    registered: mark_registered,
                    observed_offline_by_scan: false,
                    pending_bssid_candidates: Vec::new(),
                    rejected_bssid_candidates: HashSet::new(),
                    awaiting_live_verification: scan_lacks_bssid,
                    pending_name_only_verification: scan_lacks_bssid,
                    rejected_name_only_verification: false,
                    live_verified_ssid: None,
                },
            );
        }
    }

    pub(super) fn apply_confirmed_identity(
        &mut self,
        device_key: &str,
        catalog: &AgentCatalog,
        model_hint: Option<&str>,
        serial: Option<String>,
    ) -> Option<IdentifiedWifiDevice> {
        let entry = self.devices.get_mut(device_key)?;
        if let Some(hint) = model_hint
            && let Some(model) = catalog
                .models
                .iter()
                .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                .cloned()
        {
            entry.identified = entry.identified.clone().with_confirmed_model(model, serial);
            return Some(entry.identified.clone());
        }
        if let Some(sn) = serial.filter(|s| !s.trim().is_empty()) {
            entry.identified.serial = Some(sn.trim().to_owned());
        }
        Some(entry.identified.clone())
    }

    pub(super) fn build_reported_devices(
        &self,
        pool: &WifiConnectionPool,
        eligible_nic_ids: &[String],
        scan_restricted_by_location: bool,
    ) -> Vec<ReportedDevice> {
        let mut out = Vec::new();
        for entry in self.devices.values() {
            let connected_nic = pool.connected_nic_for_device(&entry.identified.device_key);
            let connected = connected_nic.is_some();
            let pending_live_check = entry.awaiting_live_verification;
            // Online reflects scan visibility or active connection; when OS location privacy blocks
            // scanning, preserve previous visibility (and keep never-scanned registered devices
            // usable via direct SSID connect) instead of forcing them offline. Never report an
            // unverified name-only (`bssid == None`) or unbound scan match as online or Confirmed
            // before live verification succeeds in the current run.
            let online = if pending_live_check {
                connected
            } else {
                entry.present_in_scan
                    || connected
                    || (scan_restricted_by_location
                        && entry.registered
                        && !entry.observed_offline_by_scan)
            };
            let adapter_id =
                reported_adapter_id_for_device(eligible_nic_ids, connected_nic.as_deref());
            let cred_state = pool.credential_state(
                &entry.identified.device_key,
                &entry.identified.ssid,
                entry.identified.wifi_rule(),
                entry.identified.security,
            );
            let mut reported = entry
                .identified
                .to_reported_device(online, connected, adapter_id, cred_state);
            if pending_live_check {
                reported.identification_confidence = IdentificationConfidence::Candidate;
                if entry.identified.bssid.is_none()
                    && let Some(ref mut wd) = reported.wifi_direct
                {
                    wd.bssid = None;
                }
            }
            out.push(reported);
        }
        out.sort_by(|a, b| a.device_key.cmp(&b.device_key));
        out
    }
}

pub(super) fn identity_from_identified(dev: &IdentifiedWifiDevice) -> WifiDeviceIdentity {
    WifiDeviceIdentity {
        adapter: Some(dev.adapter.clone()),
        model: dev.catalog_model.as_ref().map(|m| m.model.clone()),
        serial: dev.serial.clone(),
        custom_ssid: dev.custom_ssid,
        bssid: dev.bssid.clone(),
        security: Some(dev.security),
        confirmed: dev.confidence == IdentificationConfidence::Confirmed,
    }
}

fn hydrate_device_from_record(
    catalog: &AgentCatalog,
    record: &PersistedWifiDeviceRecord,
) -> Option<IdentifiedWifiDevice> {
    let id = &record.identity;
    let bssid = id
        .bssid
        .clone()
        .or_else(|| extract_bssid_from_key(&record.device_key));
    let security = id.security.unwrap_or(WifiSecurityKind::Wpa2Psk);

    // Prefer persisted identity metadata (required for custom SSIDs and Confirmed/serial recovery).
    if id.model.is_some() || id.adapter.is_some() {
        let ap = ScannedWifiAp {
            ssid: record.ssid.clone(),
            bssid: bssid.clone(),
            signal_percent: None,
            security,
        };
        if let Some(mut dev) =
            build_custom_wifi_device(catalog, &ap, id.adapter.as_deref(), id.model.as_deref())
        {
            dev.device_key = record.device_key.clone();
            dev.custom_ssid = id.custom_ssid;
            if let Some(rule) = dev.wifi_rule()
                && !rule.requires_passphrase()
            {
                dev.security = WifiSecurityKind::Open;
            }
            if id.confirmed
                && let Some(model) = dev.catalog_model.clone()
            {
                dev = dev.with_confirmed_model(model, id.serial.clone());
            } else if let Some(sn) = id
                .serial
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                dev.serial = Some(sn.to_owned());
            }
            return Some(dev);
        }
    }

    // Legacy v1 fallback: entries without persisted metadata match by standard SSID rules.
    let mut dev = identify_wifi_by_ssid(catalog, &record.ssid, bssid.as_deref(), security).ok()?;
    dev.device_key = record.device_key.clone();
    dev.custom_ssid = id.custom_ssid;
    if let Some(sn) = id
        .serial
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        dev.serial = Some(sn.to_owned());
    }
    if id.confirmed
        && let Some(model) = dev.catalog_model.clone()
    {
        let sn = dev.serial.clone();
        dev = dev.with_confirmed_model(model, sn);
    }
    Some(dev)
}

pub(super) fn extract_bssid_from_key(device_key: &str) -> Option<String> {
    if device_key.len() == 12 && device_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        let up = device_key.to_ascii_uppercase();
        let pairs: Vec<&str> = (0..6).map(|i| &up[i * 2..i * 2 + 2]).collect();
        return Some(pairs.join(":"));
    }
    None
}
