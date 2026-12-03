//! Table-driven SSID model identification, custom-SSID construction, scan-visibility debouncing,
//! and live protocol identity refinement for Wi-Fi Direct (SoftAP) printers.
//!
//! - All SSID prefix/token rules, documented default password policies, and protocol parameters
//!   come from the active [`AgentCatalog`] (`CatalogModel.wifi_direct`).
//! - Matching ranks all matching catalog rules by longest matched model token (with boundary
//!   alignment as tie-breaker) so more-specific models (`RJ-3050Ai`, `TD-4555DNWBF`, `TD-2350DFSA`)
//!   win over shorter prefixes (`RJ-3050`, `TD-4555DNWB`, `TD-2350D`), while genuine multi-DPI
//!   ties (`TD-2350D (203 dpi)` vs `TD-2350D (300 dpi)`) stay `Candidate` pending live status
//!   refinement.
//! - Direct identification by known SSID works identically without requiring Wi-Fi scanning.

use lp_agent_proto::{
    AgentCatalog, CatalogModel, CatalogWifiDirectRule, IdentificationConfidence, ReportedDevice,
    ScannedWifiAp, TransportKind, WifiCredentialState, WifiDirectDeviceMeta, WifiDirectNetProtocol,
    WifiSecurityKind, build_wifi_direct_device_key, vc500w_matches_model_name,
};
use std::{
    collections::{HashMap, HashSet},
    fmt,
};

/// Whitelisted (or administrator-authorized custom-SSID) Wi-Fi Direct printer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifiedWifiDevice {
    /// Stable URI-safe device key (normalized 12-hex BSSID when available, else `wd-<ssid>`).
    pub device_key: String,
    pub ssid: String,
    pub bssid: Option<String>,
    pub signal_percent: Option<u8>,
    pub security: WifiSecurityKind,
    pub manufacturer: String,
    pub adapter: String,
    /// Exact resolved catalog model, or `None` when multiple DPI variants share one SSID token
    /// (resolved via live protocol status after connecting).
    pub catalog_model: Option<CatalogModel>,
    /// Effective Wi-Fi Direct rule (from the matched model, or representative rule across tied
    /// DPI variants sharing protocol and default-password policy).
    pub rule: Option<CatalogWifiDirectRule>,
    /// Candidate models when SSID matching resulted in an exact-score tie (empty otherwise).
    pub candidate_models: Vec<CatalogModel>,
    pub confidence: IdentificationConfidence,
    /// True when this entry refers to an administrator-authorized custom/renamed SSID.
    pub custom_ssid: bool,
    /// Full hardware serial number once retrieved via live protocol probe (SNMP / VC-500W XML).
    pub serial: Option<String>,
}

impl IdentifiedWifiDevice {
    /// Converts this Wi-Fi Direct printer into a wire [`ReportedDevice`] snapshot.
    pub fn to_reported_device(
        &self,
        online: bool,
        connected: bool,
        adapter_id: Option<String>,
        credential_state: WifiCredentialState,
    ) -> ReportedDevice {
        ReportedDevice {
            device_key: self.device_key.clone(),
            transport: TransportKind::WifiDirect,
            online,
            vid: None,
            pid: None,
            ieee1284_mfg: None,
            ieee1284_mdl: None,
            serial: self.serial.clone(),
            port_path: None,
            adapter_id,
            location_warning: None,
            manufacturer: Some(self.manufacturer.clone()),
            model: self.catalog_model.as_ref().map(|m| m.model.clone()),
            adapter: Some(self.adapter.clone()),
            protocol_family: self
                .catalog_model
                .as_ref()
                .and_then(|m| m.protocol_family.clone()),
            editor_lite: false,
            identification_confidence: self.confidence,
            wifi_direct: Some(WifiDirectDeviceMeta {
                ssid: self.ssid.clone(),
                bssid: self.bssid.clone(),
                signal_percent: self.signal_percent,
                security: self.security,
                credential_state,
                connected,
                custom_ssid: self.custom_ssid,
            }),
        }
    }

    /// Promotes this device to `Confirmed` with the exact verified catalog model and optional full
    /// hardware serial number retrieved over the SoftAP network link.
    pub fn with_confirmed_model(mut self, model: CatalogModel, serial: Option<String>) -> Self {
        self.manufacturer = model.manufacturer.clone();
        self.adapter = model.adapter.clone();
        self.rule = model.wifi_direct.clone();
        self.catalog_model = Some(model);
        self.candidate_models.clear();
        self.confidence = IdentificationConfidence::Confirmed;
        if let Some(sn) = serial.filter(|s| !s.trim().is_empty()) {
            self.serial = Some(sn.trim().to_owned());
        }
        self
    }

    /// Returns the active [`CatalogWifiDirectRule`], if present.
    pub fn wifi_rule(&self) -> Option<&CatalogWifiDirectRule> {
        self.rule.as_ref().or_else(|| {
            self.catalog_model
                .as_ref()
                .and_then(|m| m.wifi_direct.as_ref())
        })
    }
}

/// Reason why a scanned Wi-Fi AP was excluded by the Wi-Fi Direct catalog whitelist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WifiIdentifyReject {
    EmptySsid,
    InvalidDeviceKey,
    SsidNotWhitelisted(String),
}

impl fmt::Display for WifiIdentifyReject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySsid => write!(f, "无线网络名称为空"),
            Self::InvalidDeviceKey => write!(f, "无法生成有效无线设备键"),
            Self::SsidNotWhitelisted(ssid) => write!(f, "无线网络 {ssid} 未匹配直连白名单"),
        }
    }
}

/// Returns all models in `catalog` that declare Wi-Fi Direct (SoftAP) support.
pub fn catalog_wifi_direct_models(catalog: &AgentCatalog) -> Vec<&CatalogModel> {
    catalog
        .models
        .iter()
        .filter(|m| m.wifi_direct.is_some())
        .collect()
}

/// Evaluates one scanned (or known) Wi-Fi AP against the active catalog's `wifi_direct` rules.
///
/// Scan-only matches always start at [`IdentificationConfidence::Candidate`] until verified over
/// the live SoftAP link via SNMP, VC-500W XML, or Epson TPRT.
pub fn diagnose_wifi_ap(
    catalog: &AgentCatalog,
    ap: &ScannedWifiAp,
) -> Result<IdentifiedWifiDevice, WifiIdentifyReject> {
    let raw_ssid = ap.ssid.as_str();
    let match_ssid = raw_ssid.trim();
    if match_ssid.is_empty() {
        return Err(WifiIdentifyReject::EmptySsid);
    }
    if raw_ssid.len() > 32 || raw_ssid.chars().any(char::is_control) {
        return Err(WifiIdentifyReject::InvalidDeviceKey);
    }
    let device_key = build_wifi_direct_device_key(ap.bssid.as_deref(), raw_ssid)
        .ok_or(WifiIdentifyReject::InvalidDeviceKey)?;

    let mut best_score: Option<(usize, bool)> = None;
    let mut best_models: Vec<&CatalogModel> = Vec::new();

    for entry in &catalog.models {
        let Some(rule) = &entry.wifi_direct else {
            continue;
        };
        if !rule.matches_ssid(match_ssid) {
            continue;
        }
        let score = ssid_match_specificity(rule, match_ssid);
        match best_score {
            None => {
                best_score = Some(score);
                best_models.push(entry);
            }
            Some(cur) if score > cur => {
                best_score = Some(score);
                best_models.clear();
                best_models.push(entry);
            }
            Some(cur) if score == cur => {
                best_models.push(entry);
            }
            Some(_) => {}
        }
    }

    match best_models.as_slice() {
        [] => Err(WifiIdentifyReject::SsidNotWhitelisted(raw_ssid.to_owned())),
        [single] => Ok(IdentifiedWifiDevice {
            device_key,
            ssid: raw_ssid.to_owned(),
            bssid: ap.bssid.clone(),
            signal_percent: ap.signal_percent,
            security: ap.security,
            manufacturer: single.manufacturer.clone(),
            adapter: single.adapter.clone(),
            catalog_model: Some((*single).clone()),
            rule: single.wifi_direct.clone(),
            candidate_models: Vec::new(),
            confidence: IdentificationConfidence::Candidate,
            custom_ssid: false,
            serial: None,
        }),
        tied => {
            let first = tied[0];
            Ok(IdentifiedWifiDevice {
                device_key,
                ssid: raw_ssid.to_owned(),
                bssid: ap.bssid.clone(),
                signal_percent: ap.signal_percent,
                security: ap.security,
                manufacturer: first.manufacturer.clone(),
                adapter: first.adapter.clone(),
                catalog_model: None,
                rule: first.wifi_direct.clone(),
                candidate_models: tied.iter().map(|m| (*m).clone()).collect(),
                confidence: IdentificationConfidence::Candidate,
                custom_ssid: false,
                serial: None,
            })
        }
    }
}

/// Evaluates one Wi-Fi AP against the active catalog, returning `None` if not whitelisted.
pub fn identify_wifi_ap(
    catalog: &AgentCatalog,
    ap: &ScannedWifiAp,
) -> Option<IdentifiedWifiDevice> {
    diagnose_wifi_ap(catalog, ap).ok()
}

/// Identifies a Wi-Fi Direct printer directly from a known SSID without performing an OS scan
/// (primary path when OS location privacy blocks Wi-Fi scanning).
pub fn identify_wifi_by_ssid(
    catalog: &AgentCatalog,
    ssid: &str,
    bssid: Option<&str>,
    security: WifiSecurityKind,
) -> Result<IdentifiedWifiDevice, WifiIdentifyReject> {
    let ap = ScannedWifiAp {
        ssid: ssid.to_owned(),
        bssid: bssid.map(str::to_owned),
        signal_percent: None,
        security,
    };
    diagnose_wifi_ap(catalog, &ap)
}

/// Builds a candidate [`IdentifiedWifiDevice`] for an administrator-authorized custom/renamed SSID
/// paired with an explicit catalog model (or adapter hint).
pub fn build_custom_wifi_device(
    catalog: &AgentCatalog,
    ap: &ScannedWifiAp,
    adapter_hint: Option<&str>,
    model_hint: Option<&str>,
) -> Option<IdentifiedWifiDevice> {
    let raw_ssid = ap.ssid.as_str();
    if raw_ssid.trim().is_empty() || raw_ssid.len() > 32 || raw_ssid.chars().any(char::is_control) {
        return None;
    }
    let device_key = build_wifi_direct_device_key(ap.bssid.as_deref(), raw_ssid)?;

    let matched = model_hint.and_then(|wanted| {
        let wanted = wanted.trim();
        catalog.models.iter().find(|entry| {
            entry.wifi_direct.is_some()
                && entry.model.eq_ignore_ascii_case(wanted)
                && adapter_hint.is_none_or(|ad| entry.adapter.eq_ignore_ascii_case(ad.trim()))
        })
    });

    if let Some(model) = matched {
        return Some(IdentifiedWifiDevice {
            device_key,
            ssid: raw_ssid.to_owned(),
            bssid: ap.bssid.clone(),
            signal_percent: ap.signal_percent,
            security: ap.security,
            manufacturer: model.manufacturer.clone(),
            adapter: model.adapter.clone(),
            catalog_model: Some(model.clone()),
            rule: model.wifi_direct.clone(),
            candidate_models: Vec::new(),
            confidence: IdentificationConfidence::Candidate,
            custom_ssid: true,
            serial: None,
        });
    }

    // Fallback: administrator gave only an adapter family; match any Wi-Fi Direct model of that
    // adapter so protocol framing is known while model awaits live probe confirmation.
    let adapter_name = adapter_hint?.trim();
    let sample = catalog.models.iter().find(|entry| {
        entry.wifi_direct.is_some() && entry.adapter.eq_ignore_ascii_case(adapter_name)
    })?;
    Some(IdentifiedWifiDevice {
        device_key,
        ssid: raw_ssid.to_owned(),
        bssid: ap.bssid.clone(),
        signal_percent: ap.signal_percent,
        security: ap.security,
        manufacturer: sample.manufacturer.clone(),
        adapter: sample.adapter.clone(),
        catalog_model: None,
        rule: None,
        candidate_models: Vec::new(),
        confidence: IdentificationConfidence::Candidate,
        custom_ssid: true,
        serial: None,
    })
}

/// Refines a Brother Wi-Fi Direct printer's model from the authoritative 32-byte status
/// `(series_code, model_code)` bytes (SNMP status OID or TCP 9100 `ESC i S`).
pub fn refine_wifi_brother_by_status(
    catalog: &AgentCatalog,
    series_code: u8,
    model_code: u8,
) -> Option<CatalogModel> {
    catalog
        .models
        .iter()
        .find(|entry| {
            entry.wifi_direct.as_ref().is_some_and(|wd| {
                matches!(
                    wd.protocol,
                    WifiDirectNetProtocol::BrotherSnmpTcp9100
                        | WifiDirectNetProtocol::BrotherQl2SnmpTcp9100
                ) && wd.series_code == Some(series_code)
                    && wd.model_code == Some(model_code)
            })
        })
        .cloned()
}

/// Refines a Brother VC-500W Wi-Fi Direct printer from its `/config.xml` `<model_name>`.
pub fn refine_wifi_vc500w_by_model_name(
    catalog: &AgentCatalog,
    model_name: &str,
) -> Option<CatalogModel> {
    if !vc500w_matches_model_name(model_name) {
        return None;
    }
    catalog
        .models
        .iter()
        .find(|entry| {
            entry
                .wifi_direct
                .as_ref()
                .is_some_and(|wd| wd.protocol == WifiDirectNetProtocol::BrotherVc500wTcp9100)
        })
        .cloned()
}

/// Refines an Epson Simple AP printer from the model string returned by UDP 9100 `CMD_GET_LW_INFO`
/// (stripping optional `"EPSON "` prefix and matching documented `PX` regional suffixes).
pub fn refine_wifi_epson_by_model_str(
    catalog: &AgentCatalog,
    reported: &str,
) -> Option<CatalogModel> {
    let trimmed = reported.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = trimmed
        .get(..6)
        .filter(|head| head.eq_ignore_ascii_case("EPSON "))
        .map(|_| trimmed[6..].trim())
        .unwrap_or(trimmed);
    if candidate.is_empty() {
        return None;
    }

    let stripped_px = candidate
        .len()
        .checked_sub(2)
        .filter(|&split| {
            candidate.is_char_boundary(split) && candidate[split..].eq_ignore_ascii_case("PX")
        })
        .map(|split| &candidate[..split]);

    catalog
        .models
        .iter()
        .find(|entry| {
            if entry.adapter != "epson_labelworks" {
                return false;
            }
            if !entry
                .wifi_direct
                .as_ref()
                .is_some_and(|wd| wd.protocol == WifiDirectNetProtocol::EpsonTprtTcp9100)
            {
                return false;
            }
            if entry.model.eq_ignore_ascii_case(candidate) {
                return true;
            }
            if stripped_px.is_some_and(|base| entry.model.eq_ignore_ascii_case(base)) {
                return true;
            }
            entry.usb.as_ref().is_some_and(|usb| {
                usb.device_id_models.iter().any(|alias| {
                    alias.eq_ignore_ascii_case(candidate)
                        || stripped_px.is_some_and(|base| alias.eq_ignore_ascii_case(base))
                })
            })
        })
        .cloned()
}

/// Consecutive missed-scan debounce tracker preventing single-beacon 2.4 GHz scan drops from
/// flapping Wi-Fi Direct printers offline prematurely.
#[derive(Debug, Clone)]
pub struct WifiScanDebounce {
    threshold: u32,
    missed_counts: HashMap<String, u32>,
}

impl WifiScanDebounce {
    /// Creates a debounce tracker that reports a device offline after `threshold` consecutive
    /// missed scans (minimum `1`, default `2`).
    pub fn new(threshold: u32) -> Self {
        Self {
            threshold: threshold.max(1),
            missed_counts: HashMap::new(),
        }
    }

    /// Updates tracked visibility from one completed scan's set of seen `device_key`s.
    ///
    /// Returns the sorted list of previously tracked `device_key`s that have now reached or
    /// exceeded `threshold` consecutive missed scans and were evicted.
    pub fn record_scan(&mut self, seen_keys: &HashSet<String>) -> Vec<String> {
        for key in seen_keys {
            self.missed_counts.insert(key.clone(), 0);
        }
        let mut offline = Vec::new();
        self.missed_counts.retain(|key, misses| {
            if seen_keys.contains(key) {
                true
            } else {
                *misses = misses.saturating_add(1);
                if *misses >= self.threshold {
                    offline.push(key.clone());
                    false
                } else {
                    true
                }
            }
        });
        offline.sort();
        offline
    }

    /// Explicitly clears tracking for `device_key` (for example after an explicit disconnect or
    /// immediate OS detachment event).
    pub fn remove(&mut self, device_key: &str) {
        self.missed_counts.remove(device_key);
    }

    /// Returns the current consecutive miss count for `device_key`, if tracked.
    pub fn miss_count(&self, device_key: &str) -> Option<u32> {
        self.missed_counts.get(device_key).copied()
    }
}

fn ssid_match_specificity(rule: &CatalogWifiDirectRule, ssid: &str) -> (usize, bool) {
    let lower = ssid.to_ascii_lowercase();
    let mut best: (usize, bool) = (0, false);

    if !rule.ssid_model_tokens.is_empty() {
        for token in &rule.ssid_model_tokens {
            if token.is_empty() {
                continue;
            }
            let needle = token.to_ascii_lowercase();
            let mut search_from = 0usize;
            while let Some(rel) = lower[search_from..].find(&needle) {
                let start = search_from + rel;
                let end = start + needle.len();
                let before_ok = start == 0 || !lower.as_bytes()[start - 1].is_ascii_alphanumeric();
                let after_ok = end == lower.len() || !lower.as_bytes()[end].is_ascii_alphanumeric();
                let score = (needle.len(), before_ok && after_ok);
                if score > best {
                    best = score;
                }
                search_from = start + 1;
            }
        }
        return best;
    }

    for prefix in &rule.ssid_prefixes {
        if !prefix.is_empty() && lower.starts_with(&prefix.to_ascii_lowercase()) {
            let score = (prefix.len(), true);
            if score > best {
                best = score;
            }
        }
    }
    best
}

#[cfg(test)]
#[path = "identify_wifi_tests.rs"]
mod tests;
