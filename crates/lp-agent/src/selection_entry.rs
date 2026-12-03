//! Persisted selected-device entry and hardware/network identity verification.

use super::canonical_selection_key;
use lp_agent_proto::{ReportedDevice, TransportKind, serial_matches_loose};
use serde::{Deserialize, Serialize};

fn is_false(b: &bool) -> bool {
    !*b
}

fn normalize_mac_hex(raw: &str) -> String {
    raw.bytes()
        .filter(|b| b.is_ascii_hexdigit())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect()
}

/// Persisted hardware/network identity anchors recorded when the operator selected a device.
///
/// Verified on subsequent discovery, hotplug events, and platform requests so a different physical
/// printer reusing the same key (for example a USB port path or Wi-Fi Direct BSSID) cannot
/// impersonate the selected device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedDeviceIdentity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vid: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bssid: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub editor_lite: bool,
}

impl SelectedDeviceIdentity {
    pub fn is_empty(&self) -> bool {
        self.adapter.is_none()
            && self.model.is_none()
            && self.serial.is_none()
            && self.vid.is_none()
            && self.pid.is_none()
            && self.ssid.is_none()
            && self.bssid.is_none()
            && !self.editor_lite
    }

    pub fn from_reported(dev: &ReportedDevice) -> Self {
        Self {
            adapter: dev.adapter.clone(),
            model: dev.model.clone(),
            serial: dev
                .serial
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            vid: dev.vid,
            pid: dev.pid,
            ssid: dev
                .wifi_direct
                .as_ref()
                .map(|w| w.ssid.clone())
                .filter(|s| !s.trim().is_empty()),
            bssid: dev
                .wifi_direct
                .as_ref()
                .and_then(|w| w.bssid.as_deref())
                .map(normalize_mac_hex)
                .filter(|s| s.len() == 12),
            editor_lite: dev.editor_lite,
        }
    }
}

/// One selected printer persisted in `{state_dir}/selected_devices.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectedDeviceEntry {
    pub transport: TransportKind,
    pub device_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "SelectedDeviceIdentity::is_empty")]
    pub identity: SelectedDeviceIdentity,
}

impl SelectedDeviceEntry {
    /// Builds a selection entry from a discovered [`ReportedDevice`].
    pub fn from_reported(dev: &ReportedDevice) -> Self {
        Self {
            transport: dev.transport,
            device_key: dev.device_key.trim().to_owned(),
            model: dev.model.clone(),
            label: dev
                .wifi_direct
                .as_ref()
                .map(|wd| wd.ssid.clone())
                .or_else(|| dev.serial.clone())
                .or_else(|| dev.port_path.clone()),
            identity: SelectedDeviceIdentity::from_reported(dev),
        }
    }

    /// Returns `true` when `dev` matches this entry's `(transport, device_key)` AND does not
    /// conflict with any recorded hardware/network identity anchor.
    pub fn matches_reported(&self, dev: &ReportedDevice) -> bool {
        if self.transport != dev.transport
            || canonical_selection_key(self.transport, &self.device_key)
                != canonical_selection_key(dev.transport, &dev.device_key)
        {
            return false;
        }
        if let (Some(expected), Some(got)) = (
            self.identity.adapter.as_deref().filter(|s| !s.is_empty()),
            dev.adapter.as_deref().filter(|s| !s.is_empty()),
        ) && expected != got
        {
            return false;
        }
        let expected_model = self
            .identity
            .model
            .as_deref()
            .or(self.model.as_deref())
            .filter(|s| !s.is_empty());
        if !self.identity.editor_lite
            && !dev.editor_lite
            && let (Some(expected), Some(got)) = (
                expected_model,
                dev.model.as_deref().filter(|s| !s.is_empty()),
            )
            && expected != got
        {
            return false;
        }
        if let (Some(expected), Some(got)) = (
            self.identity
                .serial
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            dev.serial
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) && !serial_matches_loose(expected, got)
        {
            return false;
        }
        if let (Some(expected), Some(got)) = (self.identity.vid, dev.vid)
            && expected != got
        {
            return false;
        }
        if !self.identity.editor_lite
            && !dev.editor_lite
            && let (Some(expected), Some(got)) = (self.identity.pid, dev.pid)
            && expected != got
        {
            return false;
        }
        if let (Some(expected_ssid), Some(got_ssid)) = (
            self.identity.ssid.as_deref(),
            dev.wifi_direct.as_ref().map(|w| w.ssid.as_str()),
        ) && expected_ssid != got_ssid
        {
            return false;
        }
        if let (Some(expected_bssid), Some(got_bssid)) = (
            self.identity.bssid.as_deref(),
            dev.wifi_direct.as_ref().and_then(|w| w.bssid.as_deref()),
        ) {
            let norm_got = normalize_mac_hex(got_bssid);
            if norm_got.len() == 12 && norm_got != normalize_mac_hex(expected_bssid) {
                return false;
            }
        }
        true
    }

    /// Verifies that incoming Wi-Fi Direct identity anchors (`adapter`, `model`, `serial`, `ssid`,
    /// `bssid`) do not conflict with any already-recorded anchor on this entry, and fills in any
    /// missing anchors non-destructively.
    ///
    /// Returns:
    /// - `Ok(true)` when compatible and at least one missing anchor was filled in.
    /// - `Ok(false)` when compatible and all incoming anchors were already present.
    /// - `Err(reason)` when any existing anchor contradicts the incoming value (leaving `self`
    ///   unmodified).
    pub(crate) fn merge_wifi_identity_checked(
        &mut self,
        ssid: &str,
        id: &crate::wifi::secrets::WifiDeviceIdentity,
    ) -> std::result::Result<bool, String> {
        if self.transport != TransportKind::WifiDirect {
            return Err("目标条目不是无线直连设备".into());
        }
        let exp_model = non_empty_trimmed(self.identity.model.as_deref())
            .or_else(|| non_empty_trimmed(self.model.as_deref()));
        check_wifi_anchors_compatible(
            WifiAnchorView {
                adapter: self.identity.adapter.as_deref(),
                model: exp_model,
                serial: self.identity.serial.as_deref(),
                ssid: self.identity.ssid.as_deref(),
                bssid: self.identity.bssid.as_deref(),
            },
            WifiAnchorView {
                adapter: id.adapter.as_deref(),
                model: id.model.as_deref(),
                serial: id.serial.as_deref(),
                ssid: (!ssid.trim().is_empty()).then_some(ssid),
                bssid: id.bssid.as_deref(),
            },
        )?;

        let id_adapter = non_empty_trimmed(id.adapter.as_deref());
        let id_model = non_empty_trimmed(id.model.as_deref());
        let id_serial = non_empty_trimmed(id.serial.as_deref());
        let id_ssid = (!ssid.trim().is_empty()).then_some(ssid);
        let id_bssid = id
            .bssid
            .as_deref()
            .map(normalize_mac_hex)
            .filter(|s| s.len() == 12);

        let mut changed = false;
        if self.identity.adapter.is_none()
            && let Some(v) = id_adapter
        {
            self.identity.adapter = Some(v.to_owned());
            changed = true;
        }
        if self.identity.model.is_none()
            && let Some(v) = id_model
        {
            self.identity.model = Some(v.to_owned());
            if self.model.is_none() {
                self.model = Some(v.to_owned());
            }
            changed = true;
        }
        if self.identity.serial.is_none()
            && let Some(v) = id_serial
        {
            self.identity.serial = Some(v.to_owned());
            changed = true;
        }
        if self.identity.ssid.is_none()
            && let Some(v) = id_ssid
        {
            self.identity.ssid = Some(v.to_owned());
            if self.label.is_none() {
                self.label = Some(v.to_owned());
            }
            changed = true;
        }
        if self.identity.bssid.is_none()
            && let Some(v) = id_bssid
        {
            self.identity.bssid = Some(v);
            changed = true;
        }
        Ok(changed)
    }

    /// Enriches missing Wi-Fi Direct identity anchors (`adapter`, `model`, `serial`, `ssid`,
    /// `bssid`) from a verified or scan-matched [`crate::wifi::secrets::WifiDeviceIdentity`] when
    /// none of the already-recorded anchors conflict. Returns `true` if any missing anchor was
    /// filled in, or `false` if already complete or if any existing anchor conflicts.
    pub fn merge_wifi_identity_if_compatible(
        &mut self,
        ssid: &str,
        id: &crate::wifi::secrets::WifiDeviceIdentity,
    ) -> bool {
        self.merge_wifi_identity_checked(ssid, id).unwrap_or(false)
    }
}

/// Borrowed view of Wi-Fi Direct identity anchors for unified cross-store conflict verification.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WifiAnchorView<'a> {
    pub(crate) adapter: Option<&'a str>,
    pub(crate) model: Option<&'a str>,
    pub(crate) serial: Option<&'a str>,
    /// Raw SSID preserving leading/trailing whitespace.
    pub(crate) ssid: Option<&'a str>,
    pub(crate) bssid: Option<&'a str>,
}

fn non_empty_trimmed(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

/// Single authoritative anchor-compatibility verifier shared across `selected_devices.json` and
/// `wifi_secrets.json`. Preserves exact raw SSID whitespace and compares hardware serials via
/// `serial_matches_loose` and BSSIDs via normalized 12-hex digits.
pub(crate) fn check_wifi_anchors_compatible(
    existing: WifiAnchorView<'_>,
    incoming: WifiAnchorView<'_>,
) -> std::result::Result<(), String> {
    if let (Some(exp), Some(got)) = (
        non_empty_trimmed(existing.adapter),
        non_empty_trimmed(incoming.adapter),
    ) && exp != got
    {
        return Err(format!("设备驱动锚点冲突（已有 {exp}，收到 {got}）"));
    }
    if let (Some(exp), Some(got)) = (
        non_empty_trimmed(existing.model),
        non_empty_trimmed(incoming.model),
    ) && !exp.eq_ignore_ascii_case(got)
    {
        return Err(format!("设备机型锚点冲突（已有 {exp}，收到 {got}）"));
    }
    if let (Some(exp), Some(got)) = (
        non_empty_trimmed(existing.serial),
        non_empty_trimmed(incoming.serial),
    ) && !serial_matches_loose(exp, got)
    {
        return Err(format!("设备序列号锚点冲突（已有 {exp}，收到 {got}）"));
    }
    if let (Some(exp), Some(got)) = (
        existing.ssid.filter(|s| !s.trim().is_empty()),
        incoming.ssid.filter(|s| !s.trim().is_empty()),
    ) && exp != got
    {
        return Err("无线网络名称与已有锚点冲突".into());
    }
    if let (Some(exp), Some(got)) = (
        existing
            .bssid
            .map(normalize_mac_hex)
            .filter(|s| s.len() == 12),
        incoming
            .bssid
            .map(normalize_mac_hex)
            .filter(|s| s.len() == 12),
    ) && exp != got
    {
        return Err("无线设备地址与已有锚点冲突".into());
    }
    Ok(())
}
