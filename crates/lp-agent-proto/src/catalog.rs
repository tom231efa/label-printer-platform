//! Hardware whitelist catalog exported from the platform model table and consumed by the agent.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Supported USB Vendor IDs enforced as an immutable hardware boundary.
pub const VENDOR_BROTHER: u16 = 0x04F9;
pub const VENDOR_EPSON: u16 = 0x04B8;
pub const VENDOR_KSUN: u16 = 0x144D;
pub const ALLOWED_USB_VENDORS: &[u16] = &[VENDOR_BROTHER, VENDOR_EPSON, VENDOR_KSUN];

/// Standard USB interface classes handled by the agent.
pub const USB_CLASS_PRINTER: u8 = 0x07;
pub const USB_CLASS_MASS_STORAGE: u8 = 0x08;

/// Catalog schema version.
pub const CATALOG_SCHEMA_VERSION: u32 = 1;

/// Default raw TCP print port for Wi-Fi Direct network printers.
pub const DEFAULT_WIFI_DIRECT_TCP_PORT: u16 = 9100;

const fn default_raw_port() -> u16 {
    DEFAULT_WIFI_DIRECT_TCP_PORT
}

/// Machine-readable whitelist catalog exported from the platform model table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCatalog {
    pub catalog_version: u32,
    pub catalog_hash: String,
    pub allowed_vendors: Vec<u16>,
    pub models: Vec<CatalogModel>,
}

impl AgentCatalog {
    /// Computes the deterministic SHA-256 hash over `catalog_version`, `allowed_vendors`, and `models`.
    pub fn compute_hash(&self) -> String {
        #[derive(Serialize)]
        struct Canonical<'a> {
            catalog_version: u32,
            allowed_vendors: &'a [u16],
            models: &'a [CatalogModel],
        }
        let payload = serde_json::to_vec(&Canonical {
            catalog_version: self.catalog_version,
            allowed_vendors: &self.allowed_vendors,
            models: &self.models,
        })
        .expect("catalog serialization is infallible");
        Sha256::digest(&payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Recomputes and populates `catalog_hash`.
    pub fn with_computed_hash(mut self) -> Self {
        self.catalog_hash = self.compute_hash();
        self
    }

    /// Verifies that `catalog_hash` matches the current contents and that every vendor ID stays
    /// within the immutable hardware boundary.
    pub fn verify_integrity(&self) -> Result<(), &'static str> {
        if self.catalog_version != CATALOG_SCHEMA_VERSION {
            return Err("不支持的清单版本");
        }
        if self
            .allowed_vendors
            .iter()
            .any(|v| !ALLOWED_USB_VENDORS.contains(v))
        {
            return Err("清单包含未授权厂商号");
        }
        for model in &self.models {
            if let Some(usb) = &model.usb
                && !ALLOWED_USB_VENDORS.contains(&usb.vid)
            {
                return Err("机型包含未授权厂商号");
            }
        }
        if self.catalog_hash != self.compute_hash() {
            return Err("清单校验和不一致");
        }
        Ok(())
    }
}

/// Identification metadata for one platform-supported printer model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogModel {
    pub adapter: String,
    pub manufacturer: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_family: Option<String>,
    pub requires_local_agent: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usb: Option<CatalogUsbRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bluetooth_classic: Option<CatalogBtClassicRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ble: Option<CatalogBleRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_direct: Option<CatalogWifiDirectRule>,
}

/// Wire network protocol family spoken after joining a printer's SoftAP over Wi-Fi Direct.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiDirectNetProtocol {
    /// Brother SNMPv1 (UDP 161) + TCP 9100 (fallback two-way TCP 9100).
    BrotherSnmpTcp9100,
    /// Brother QL2 SNMPv1 (status + 154B BSON media-chip OID) + TCP 9100.
    BrotherQl2SnmpTcp9100,
    /// Brother VC-500W short-lived TCP 9100 XML + raw RGB24.
    BrotherVc500wTcp9100,
    /// Epson LabelWorks UDP 9100 TPRT + TCP 9100.
    EpsonTprtTcp9100,
}

/// Documented factory default passphrase policy for a printer's SoftAP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiDirectDefaultPasswordPolicy {
    /// Open AP, no passphrase required (Brother VC-500W).
    Open,
    /// Documented factory fixed passphrase (tried at most once before asking the user).
    FixedOnce,
    /// Documented Brother formula `<prefix3><ssid[7..12]>` (tried at most once on `DIRECT-xxxxx_`).
    BrotherPrefixSerial5Once,
    /// Per-unit random password printed on the device; user must enter explicitly.
    UserRequired,
}

/// Wi-Fi Direct (SoftAP) identification and transport-capability metadata for one model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogWifiDirectRule {
    pub protocol: WifiDirectNetProtocol,
    /// Accepted SSID prefixes (for example `["DIRECT-"]` or `["Brother VC-500W", "DIRECT-"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssid_prefixes: Vec<String>,
    /// Case-insensitive model substrings matched inside matching SSIDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssid_model_tokens: Vec<String>,
    pub default_password_policy: WifiDirectDefaultPasswordPolicy,
    /// Only populated for `FixedOnce` (documented factory passphrase) or
    /// `BrotherPrefixSerial5Once` (documented 3-character prefix).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_password_hint: Option<String>,
    /// Optional documented fixed fallback IPv4 octets (Brother VC-500W).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_ip: Option<[u8; 4]>,
    /// Expected TCP print port (default 9100).
    #[serde(default = "default_raw_port")]
    pub tcp_port: u16,
    /// Brother 32-byte status series code (`frame[3]`) for identity check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_code: Option<u8>,
    /// Brother 32-byte status model code (`frame[4]`) for identity check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_code: Option<u8>,
    /// Expected binary status payload length in bytes (Brother: 32; Epson: 20 or 78).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_length: Option<u8>,
    /// Brother invalidate zero-byte prefix length for TCP 9100 fallback probes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalidate_bytes: Option<usize>,
    #[serde(default)]
    pub supports_tape_feed: bool,
    #[serde(default)]
    pub supports_device_settings: bool,
    #[serde(default)]
    pub supports_cancel: bool,
}

impl CatalogWifiDirectRule {
    /// Returns the documented fallback IPv4 address if one is defined for this model.
    pub const fn fallback_ipv4(&self) -> Option<std::net::Ipv4Addr> {
        match self.fallback_ip {
            Some([a, b, c, d]) => Some(std::net::Ipv4Addr::new(a, b, c, d)),
            None => None,
        }
    }

    /// Returns whether joining this SoftAP requires a WPA2 passphrase.
    pub const fn requires_passphrase(&self) -> bool {
        !matches!(
            self.default_password_policy,
            WifiDirectDefaultPasswordPolicy::Open
        )
    }

    /// Returns whether `ssid` matches this model's whitelist rule (ASCII case-insensitive).
    ///
    /// - If `ssid_prefixes` is non-empty, `ssid` must start with at least one prefix.
    /// - If `ssid_model_tokens` is non-empty, `ssid` must contain at least one token.
    /// - A rule with both lists empty matches nothing.
    pub fn matches_ssid(&self, ssid: &str) -> bool {
        if self.ssid_prefixes.is_empty() && self.ssid_model_tokens.is_empty() {
            return false;
        }
        let lower = ssid.to_ascii_lowercase();
        let prefix_ok = self.ssid_prefixes.is_empty()
            || self
                .ssid_prefixes
                .iter()
                .any(|p| !p.is_empty() && lower.starts_with(&p.to_ascii_lowercase()));
        let token_ok = self.ssid_model_tokens.is_empty()
            || self
                .ssid_model_tokens
                .iter()
                .any(|t| !t.is_empty() && lower.contains(&t.to_ascii_lowercase()));
        prefix_ok && token_ok
    }

    /// Derives the single documented factory default passphrase for `ssid`, if the model has one.
    /// Returns `None` for open networks, per-unit random password models, or non-standard SSIDs.
    pub fn documented_default_passphrase(&self, ssid: &str) -> Option<String> {
        match self.default_password_policy {
            WifiDirectDefaultPasswordPolicy::Open
            | WifiDirectDefaultPasswordPolicy::UserRequired => None,
            WifiDirectDefaultPasswordPolicy::FixedOnce => {
                self.default_password_hint.clone().filter(|s| !s.is_empty())
            }
            WifiDirectDefaultPasswordPolicy::BrotherPrefixSerial5Once => {
                let prefix = self
                    .default_password_hint
                    .as_deref()
                    .filter(|s| !s.is_empty())?;
                let bytes = ssid.as_bytes();
                if bytes.len() < 13 {
                    return None;
                }
                if !ssid
                    .get(..7)
                    .is_some_and(|head| head.eq_ignore_ascii_case("DIRECT-"))
                {
                    return None;
                }
                if bytes[12] != b'_' {
                    return None;
                }
                let serial5 = ssid.get(7..12)?;
                if !serial5.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return None;
                }
                Some(format!("{prefix}{serial5}"))
            }
        }
    }
}

/// Vendor BLE GATT transport framing family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogBleProtocol {
    /// Brother standard BLE GATT (`A76EB9E0` service: `E1` Read / `E2` WWR & forcePairing /
    /// `E3` WOR + ACK Notify / `E4` Read Notify).
    BrotherGatt,
    /// Epson Dialog SPS (DSPS) BLE GATT (`...5cb7` service: TX `...5cba` / RX Notify `...5cb8` /
    /// Flow Control Notify `...5cb9` + in-band `I` status).
    EpsonDsps,
}

/// Bluetooth Low Energy (BLE GATT) identification and transport-capability metadata for one model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogBleRule {
    pub protocol: CatalogBleProtocol,
    /// Primary GATT Service UUID.
    pub service_uuid: String,
    /// Write-with-response / forcePairing characteristic UUID (Brother `E2`) or DSPS TX write
    /// characteristic UUID (Epson `...5cba`).
    pub tx_uuid: String,
    /// Read fallback characteristic UUID (Brother `E1`) or DSPS RX notify characteristic UUID
    /// (Epson `...5cb8`).
    pub rx_uuid: String,
    /// Optional Write-Without-Response + ACK Notify characteristic UUID (Brother `E3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_notify_uuid: Option<String>,
    /// Optional async Read Notify characteristic UUID (Brother `E4`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_uuid: Option<String>,
    /// Optional Flow Control Notify characteristic UUID (Epson DSPS `...5cb9`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow_control_uuid: Option<String>,
    /// Client Characteristic Configuration Descriptor UUID (`00002902-0000-1000-8000-00805f9b34fb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cccd_uuid: Option<String>,
    /// Requested ATT MTU (Brother: 512; Epson: 247; fallback: 23).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu_request: Option<u16>,
    /// Accepted advertised / paired device name prefixes (e.g. Epson `["LW-C630"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub name_filters: Vec<String>,
    /// Optional local-name normalization pattern (e.g. Brother `"(.*[^_])_?[0-9]{4}$"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_name_pattern: Option<String>,
    /// Status query command selector (`"1B 69 53"` for Brother, `"I"` for Epson).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_command: Option<String>,
    /// Brother 32-byte status series code (`frame[3]`, e.g. `0x30` or `0x41`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_code: Option<u8>,
    /// Brother 32-byte status model code (`frame[4]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_code: Option<u8>,
    /// Expected binary status payload length in bytes (Brother: 32; Epson BLE: 22).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_length: Option<u8>,
    /// Brother invalidate zero-byte prefix length (100 / 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalidate_bytes: Option<usize>,
    /// Epson BLE write speed profile (`0` = LW-C630/LW-Z730, `1` = LW-C650).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_type: Option<u8>,
    /// Whether status frames include the `PP` completed-page counter (Epson 22B `@BDC ST2`).
    #[serde(default)]
    pub has_page_counter: bool,
}

/// Bluetooth Classic (SPP / RFCOMM) identification and transport-capability metadata for one model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogBtClassicRule {
    /// Expected Bluetooth Classic Serial Port Profile UUID.
    pub spp_uuid: String,
    /// Accepted paired device name prefixes (e.g. Epson `["LW-600P", "LW-600P@"]`).
    /// Empty for Brother models whose authoritative identity comes from 32-byte `ESC i S` status.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub name_filters: Vec<String>,
    /// Status query command selector (`"1B 69 53"` for Brother, `"Q"` or `"I"` for Epson).
    pub status_command: String,
    /// True for models requiring insecure RFCOMM (no SSP MITM prompt), e.g. `PT-P300BT`,
    /// `PT-P710BT`, and `PT-P715eBT`.
    #[serde(default)]
    pub insecure_rfcomm: bool,
    /// Brother 32-byte status series code (`frame[3]`, e.g. `0x30`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_code: Option<u8>,
    /// Brother 32-byte status model code (`frame[4]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_code: Option<u8>,
    /// Brother invalidate zero-byte prefix length (100 / 200 / ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalidate_bytes: Option<usize>,
    /// Whether Epson BT status includes the `PP` completed-page counter (`I` / 78B `@BDC ST2`).
    #[serde(default)]
    pub has_page_counter: bool,
}

/// USB identification and transport-capability metadata for one model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogUsbRule {
    pub vid: u16,
    /// Known normal-mode USB Product IDs. Empty when PIDs are unknown and recognition relies on
    /// IEEE-1284 `MDL:` and/or protocol status identification.
    #[serde(default)]
    pub pids: Vec<u16>,
    /// True when `(vid, pid)` alone cannot uniquely identify the model (shared Epson PID or
    /// non-unique Brother PID) and `MDL:` / status verification is required.
    #[serde(default)]
    pub requires_disambiguation: bool,
    /// Accepted IEEE-1284 `MDL:` / product model strings (without mandatory vendor prefix).
    #[serde(default)]
    pub device_id_models: Vec<String>,
    /// Optional OS hardware IDs (e.g. Windows `USBPRINT\...` IDs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hardware_ids: Vec<String>,
    /// Brother 32-byte status series code (`frame[3]`, e.g. `0x30`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_code: Option<u8>,
    /// Brother 32-byte status model code (`frame[4]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_code: Option<u8>,
    /// Expected binary USB status length in bytes (Brother: 32; Epson: 8/12/20/22/78).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_length: Option<u8>,
    /// Brother invalidate zero-byte prefix length (100 / 200 / ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invalidate_bytes: Option<usize>,
    /// Whether Epson USB EP0 ownership requests (`0x02`/`0x03`/`0x04`) are used.
    #[serde(default)]
    pub uses_ownership_lock: bool,
    /// Whether Epson status includes the `PP` completed-page counter.
    #[serde(default)]
    pub has_page_counter: bool,
    /// Whether persistent device settings (`U`/`f`/`w`) are supported over USB.
    #[serde(default)]
    pub supports_device_settings: bool,
    /// Known Brother Editor Lite (USB Mass Storage) Product IDs for this model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editor_lite_pids: Vec<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_hash_and_boundary_validation() {
        let catalog = AgentCatalog {
            catalog_version: CATALOG_SCHEMA_VERSION,
            catalog_hash: String::new(),
            allowed_vendors: ALLOWED_USB_VENDORS.to_vec(),
            models: vec![CatalogModel {
                adapter: "epson_labelworks".into(),
                manufacturer: "Epson".into(),
                model: "LW-Z5000".into(),
                protocol_family: Some("esclw_l4_78b".into()),
                requires_local_agent: false,
                usb: Some(CatalogUsbRule {
                    vid: VENDOR_EPSON,
                    pids: vec![0x0705],
                    requires_disambiguation: true,
                    device_id_models: vec!["LW-Z5000".into()],
                    hardware_ids: vec!["USBPRINT\\EPSONLW-Z50000014".into()],
                    series_code: None,
                    model_code: None,
                    status_length: Some(78),
                    invalidate_bytes: None,
                    uses_ownership_lock: true,
                    has_page_counter: true,
                    supports_device_settings: true,
                    editor_lite_pids: vec![],
                }),
                bluetooth_classic: None,
                ble: None,
                wifi_direct: None,
            }],
        }
        .with_computed_hash();

        assert_eq!(catalog.catalog_hash.len(), 64);
        assert!(catalog.verify_integrity().is_ok());

        let json = serde_json::to_string(&catalog).unwrap();
        assert!(!json.contains("bluetooth_classic"));
        assert!(!json.contains("\"ble\""));
        assert!(!json.contains("wifi_direct"));
        let parsed: AgentCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, catalog);
        assert!(parsed.verify_integrity().is_ok());

        let mut bad_vendor = catalog.clone();
        bad_vendor.models[0].usb.as_mut().unwrap().vid = 0x1234;
        bad_vendor = bad_vendor.with_computed_hash();
        assert!(bad_vendor.verify_integrity().is_err());

        let mut tampered = catalog;
        tampered.models[0].model = "LW-Z5010".into();
        assert!(tampered.verify_integrity().is_err());
    }

    #[test]
    fn catalog_bluetooth_classic_roundtrip_and_backward_compat() {
        let catalog = AgentCatalog {
            catalog_version: CATALOG_SCHEMA_VERSION,
            catalog_hash: String::new(),
            allowed_vendors: ALLOWED_USB_VENDORS.to_vec(),
            models: vec![CatalogModel {
                adapter: "epson_labelworks".into(),
                manufacturer: "Epson".into(),
                model: "LW-C610".into(),
                protocol_family: Some("esclw_l5_bt2_ble".into()),
                requires_local_agent: true,
                usb: None,
                bluetooth_classic: Some(CatalogBtClassicRule {
                    spp_uuid: "00001101-0000-1000-8000-00805F9B34FB".into(),
                    name_filters: vec!["LW-C610".into(), "LW-C610@".into()],
                    status_command: "I".into(),
                    insecure_rfcomm: false,
                    series_code: None,
                    model_code: None,
                    invalidate_bytes: None,
                    has_page_counter: true,
                }),
                ble: None,
                wifi_direct: None,
            }],
        }
        .with_computed_hash();

        assert!(catalog.verify_integrity().is_ok());
        let json = serde_json::to_string(&catalog).unwrap();
        let parsed: AgentCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, catalog);
        assert!(parsed.verify_integrity().is_ok());
    }

    #[test]
    fn catalog_ble_roundtrip_and_backward_compat() {
        let catalog = AgentCatalog {
            catalog_version: CATALOG_SCHEMA_VERSION,
            catalog_hash: String::new(),
            allowed_vendors: ALLOWED_USB_VENDORS.to_vec(),
            models: vec![CatalogModel {
                adapter: "brother_raster".into(),
                manufacturer: "Brother".into(),
                model: "PT-P320BT".into(),
                protocol_family: Some("pt-bt-cube".into()),
                requires_local_agent: true,
                usb: None,
                bluetooth_classic: None,
                ble: Some(CatalogBleRule {
                    protocol: CatalogBleProtocol::BrotherGatt,
                    service_uuid: "A76EB9E0-F3AC-4990-84CF-3A94D2426B2B".into(),
                    tx_uuid: "A76EB9E2-F3AC-4990-84CF-3A94D2426B2B".into(),
                    rx_uuid: "A76EB9E1-F3AC-4990-84CF-3A94D2426B2B".into(),
                    write_notify_uuid: Some("A76EB9E3-F3AC-4990-84CF-3A94D2426B2B".into()),
                    notify_uuid: Some("A76EB9E4-F3AC-4990-84CF-3A94D2426B2B".into()),
                    flow_control_uuid: None,
                    cccd_uuid: Some("00002902-0000-1000-8000-00805f9b34fb".into()),
                    mtu_request: Some(512),
                    name_filters: vec![],
                    local_name_pattern: Some("(.*[^_])_?[0-9]{4}$".into()),
                    status_command: Some("1B 69 53".into()),
                    series_code: Some(0x30),
                    model_code: Some(0x83),
                    status_length: Some(32),
                    invalidate_bytes: Some(100),
                    speed_type: None,
                    has_page_counter: false,
                }),
                wifi_direct: None,
            }],
        }
        .with_computed_hash();

        assert!(catalog.verify_integrity().is_ok());
        let json = serde_json::to_string(&catalog).unwrap();
        let parsed: AgentCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, catalog);
        assert!(parsed.verify_integrity().is_ok());
    }

    #[test]
    fn catalog_wifi_direct_rule_roundtrip_ssid_match_and_default_password() {
        let ql_rule = CatalogWifiDirectRule {
            protocol: WifiDirectNetProtocol::BrotherSnmpTcp9100,
            ssid_prefixes: vec!["DIRECT-".into()],
            ssid_model_tokens: vec!["QL-810W".into()],
            default_password_policy: WifiDirectDefaultPasswordPolicy::BrotherPrefixSerial5Once,
            default_password_hint: Some("810".into()),
            fallback_ip: None,
            tcp_port: DEFAULT_WIFI_DIRECT_TCP_PORT,
            series_code: Some(0x34),
            model_code: Some(0x39),
            status_length: Some(32),
            invalidate_bytes: Some(400),
            supports_tape_feed: false,
            supports_device_settings: false,
            supports_cancel: false,
        };
        assert!(ql_rule.requires_passphrase());
        assert!(ql_rule.matches_ssid("DIRECT-12345_QL-810W"));
        assert!(ql_rule.matches_ssid("direct-abcde_ql-810wc"));
        assert!(!ql_rule.matches_ssid("Office-QL-810W"));
        assert!(!ql_rule.matches_ssid("DIRECT-12345_QL-820NWB"));
        assert_eq!(
            ql_rule
                .documented_default_passphrase("DIRECT-12345_QL-810W")
                .as_deref(),
            Some("81012345")
        );
        assert_eq!(ql_rule.documented_default_passphrase("CustomSSID"), None);
        assert_eq!(
            ql_rule.documented_default_passphrase("DIRECT-123_QL-810W"),
            None
        );

        let open_rule = CatalogWifiDirectRule {
            protocol: WifiDirectNetProtocol::BrotherVc500wTcp9100,
            ssid_prefixes: vec!["Brother VC-500W".into(), "DIRECT-".into()],
            ssid_model_tokens: vec!["Brother VC-500W".into()],
            default_password_policy: WifiDirectDefaultPasswordPolicy::Open,
            default_password_hint: None,
            fallback_ip: Some([198, 51, 100, 1]),
            tcp_port: DEFAULT_WIFI_DIRECT_TCP_PORT,
            series_code: None,
            model_code: None,
            status_length: None,
            invalidate_bytes: None,
            supports_tape_feed: false,
            supports_device_settings: false,
            supports_cancel: false,
        };
        assert!(!open_rule.requires_passphrase());
        assert_eq!(
            open_rule.fallback_ipv4(),
            Some(std::net::Ipv4Addr::new(198, 51, 100, 1))
        );
        assert!(open_rule.matches_ssid("Brother VC-500W 1234"));
        assert!(open_rule.matches_ssid("DIRECT-Brother VC-500W 1234"));
        assert!(!open_rule.matches_ssid("DIRECT-12345_PT-P950NW"));
        assert_eq!(
            open_rule.documented_default_passphrase("Brother VC-500W 1234"),
            None
        );

        let catalog = AgentCatalog {
            catalog_version: CATALOG_SCHEMA_VERSION,
            catalog_hash: String::new(),
            allowed_vendors: ALLOWED_USB_VENDORS.to_vec(),
            models: vec![CatalogModel {
                adapter: "brother_ql".into(),
                manufacturer: "Brother".into(),
                model: "QL-810W".into(),
                protocol_family: Some("ql-g".into()),
                requires_local_agent: false,
                usb: None,
                bluetooth_classic: None,
                ble: None,
                wifi_direct: Some(ql_rule),
            }],
        }
        .with_computed_hash();
        assert!(catalog.verify_integrity().is_ok());
        let json = serde_json::to_string(&catalog).unwrap();
        let parsed: AgentCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, catalog);
        assert!(parsed.verify_integrity().is_ok());

        // Minimal JSON without optional fields relies on defaults (`tcp_port = 9100`).
        let minimal: CatalogWifiDirectRule = serde_json::from_str(
            r#"{"protocol":"epson_tprt_tcp9100","default_password_policy":"fixed_once","default_password_hint":"12345678"}"#,
        )
        .unwrap();
        assert_eq!(minimal.tcp_port, 9100);
        assert_eq!(
            minimal
                .documented_default_passphrase("DIRECT-Z50001234")
                .as_deref(),
            Some("12345678")
        );
        assert!(!minimal.matches_ssid("DIRECT-Z50001234"));
    }
}
