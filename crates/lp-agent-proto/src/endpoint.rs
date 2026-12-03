//! Stable URI addressing for local-agent printers: `agent://{agent_id}/{transport}/{device_key}`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::{fmt, str::FromStr};
use thiserror::Error;

const AGENT_SCHEME: &str = "agent://";
const MAX_AGENT_ID_LEN: usize = 128;
const MAX_DEVICE_KEY_LEN: usize = 192;

/// Physical transport managed by a local agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    Usb,
    BtClassic,
    Ble,
    WifiDirect,
}

impl TransportKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::BtClassic => "bt_classic",
            Self::Ble => "ble",
            Self::WifiDirect => "wifi_direct",
        }
    }
}

impl fmt::Display for TransportKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TransportKind {
    type Err = EndpointError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "usb" => Ok(Self::Usb),
            "bt_classic" => Ok(Self::BtClassic),
            "ble" => Ok(Self::Ble),
            "wifi_direct" => Ok(Self::WifiDirect),
            other => Err(EndpointError::UnsupportedTransport(other.to_owned())),
        }
    }
}

/// Errors produced when parsing or constructing an [`AgentEndpoint`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EndpointError {
    #[error("端点必须以 agent:// 开头")]
    InvalidScheme,
    #[error("端点不能包含凭据、查询或片段")]
    ForbiddenComponents,
    #[error("端点路径结构无效")]
    InvalidStructure,
    #[error("代理标识无效")]
    InvalidAgentId,
    #[error("不支持的传输类型: {0}")]
    UnsupportedTransport(String),
    #[error("设备键无效")]
    InvalidDeviceKey,
}

/// Parsed representation of `agent://{agent_id}/{transport}/{device_key}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentEndpoint {
    pub agent_id: String,
    pub transport: TransportKind,
    pub device_key: String,
}

impl AgentEndpoint {
    pub fn new(
        agent_id: impl Into<String>,
        transport: TransportKind,
        device_key: impl Into<String>,
    ) -> Result<Self, EndpointError> {
        let agent_id = agent_id.into();
        let device_key = device_key.into();
        validate_agent_id(&agent_id)?;
        validate_device_key(&device_key)?;
        Ok(Self {
            agent_id,
            transport,
            device_key,
        })
    }
}

impl fmt::Display for AgentEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}/{}/{}",
            AGENT_SCHEME, self.agent_id, self.transport, self.device_key
        )
    }
}

impl FromStr for AgentEndpoint {
    type Err = EndpointError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let rest = input
            .strip_prefix(AGENT_SCHEME)
            .ok_or(EndpointError::InvalidScheme)?;
        if rest.contains(['?', '#', '@', '\\'])
            || rest.bytes().any(|b| b.is_ascii_control() || b == b' ')
        {
            return Err(EndpointError::ForbiddenComponents);
        }
        let mut parts = rest.split('/');
        let agent_id = parts.next().ok_or(EndpointError::InvalidStructure)?;
        let transport_raw = parts.next().ok_or(EndpointError::InvalidStructure)?;
        let device_key = parts.next().ok_or(EndpointError::InvalidStructure)?;
        if parts.next().is_some() {
            return Err(EndpointError::InvalidStructure);
        }
        let transport = TransportKind::from_str(transport_raw)?;
        Self::new(agent_id, transport, device_key)
    }
}

impl Serialize for AgentEndpoint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for AgentEndpoint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        raw.parse().map_err(serde::de::Error::custom)
    }
}

fn validate_agent_id(id: &str) -> Result<(), EndpointError> {
    if id.is_empty()
        || id.len() > MAX_AGENT_ID_LEN
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(EndpointError::InvalidAgentId);
    }
    Ok(())
}

fn validate_device_key(key: &str) -> Result<(), EndpointError> {
    if key.is_empty()
        || key.len() > MAX_DEVICE_KEY_LEN
        || key == "."
        || key == ".."
        || key.contains("..")
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
    {
        return Err(EndpointError::InvalidDeviceKey);
    }
    Ok(())
}

/// Builds a stable, URI-safe USB device key from VID/PID and either the device serial number
/// or a fallback physical port-chain path.
///
/// Returns `(device_key, used_fallback_path)`.
pub fn build_usb_device_key(
    vid: u16,
    pid: u16,
    serial: Option<&str>,
    port_path: Option<&str>,
) -> (String, bool) {
    if let Some(clean_serial) = serial.and_then(sanitize_key_component) {
        return (format!("{vid:04x}-{pid:04x}-sn-{clean_serial}"), false);
    }
    let clean_path = port_path
        .and_then(sanitize_key_component)
        .unwrap_or_else(|| "unknown".to_owned());
    (format!("{vid:04x}-{pid:04x}-path-{clean_path}"), true)
}

fn sanitize_key_component(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len().min(96));
    let mut prev_sep = false;
    for ch in trimmed.chars() {
        if out.len() >= 96 {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            if ch == '.' && out.ends_with('.') {
                continue;
            }
            out.push(ch);
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('-');
            prev_sep = true;
        }
    }
    let trimmed_out = out.trim_matches(['-', '.']);
    if trimmed_out.is_empty() {
        None
    } else {
        Some(trimmed_out.to_owned())
    }
}

/// Builds a stable, URI-safe BLE device key from a Bluetooth MAC address (preferred on Linux and
/// Windows, normalized to 12 uppercase hex characters) or an opaque platform device identifier
/// (e.g. a per-host UUID when the OS does not expose hardware MAC addresses).
pub fn build_ble_device_key(address: Option<&str>, fallback_id: Option<&str>) -> Option<String> {
    if let Some(addr) = address {
        let hex: String = addr
            .bytes()
            .filter(|b| b.is_ascii_hexdigit())
            .map(|b| (b as char).to_ascii_uppercase())
            .collect();
        if hex.len() == 12 {
            return Some(hex);
        }
    }
    fallback_id
        .and_then(sanitize_key_component)
        .map(|clean| format!("ble-{clean}"))
}

/// Builds a stable, URI-safe Wi-Fi Direct device key from an AP BSSID (preferred, normalized to
/// 12 uppercase hex characters so renaming the SSID keeps the same key) or a collision-resistant
/// SSID fallback (`wd-<prefix>-<32-hex-sha256>` or `wd-ssid-<32-hex-sha256>` for non-ASCII SSIDs).
pub fn build_wifi_direct_device_key(bssid: Option<&str>, ssid: &str) -> Option<String> {
    if let Some(addr) = bssid {
        let hex: String = addr
            .bytes()
            .filter(|b| b.is_ascii_hexdigit())
            .map(|b| (b as char).to_ascii_uppercase())
            .collect();
        if hex.len() == 12 && hex != "000000000000" {
            return Some(hex);
        }
    }
    let trimmed = ssid.trim();
    if trimmed.is_empty() {
        return None;
    }
    let digest = Sha256::digest(ssid.as_bytes());
    let mut hash32 = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(&mut hash32, "{b:02x}");
    }
    if let Some(clean) = sanitize_key_component(trimmed) {
        let prefix = clean
            .get(..clean.len().min(48))
            .unwrap_or(&clean)
            .trim_matches(['-', '.']);
        if !prefix.is_empty() {
            return Some(format!("wd-{prefix}-{hash32}"));
        }
    }
    Some(format!("wd-ssid-{hash32}"))
}

/// Compares two USB serial numbers while tolerating leading ASCII zeros and outer whitespace.
/// Some label printers pad their USB descriptor serial with leading zeros compared to the label.
pub fn serial_matches_loose(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> &str {
        let trimmed = s.trim();
        let stripped = trimmed.trim_start_matches('0');
        if stripped.is_empty() && !trimmed.is_empty() {
            "0"
        } else {
            stripped
        }
    }
    let na = norm(a);
    let nb = norm(b);
    !na.is_empty() && na.eq_ignore_ascii_case(nb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_roundtrip_all_transports() {
        let samples = [
            "agent://ag_01j9abc/usb/04b8-0705-sn-SIM0001",
            "agent://ag-prod-1/usb/04f9-2086-path-1.2.3",
            "agent://ag_02/bt_classic/AA11BB22CC33",
            "agent://ag_03/ble/device-uuid-001",
            "agent://ag_04/wifi_direct/020000112233",
            "agent://ag_04/wifi_direct/wd-DIRECT-12345_QL-810W",
        ];
        for raw in samples {
            let parsed: AgentEndpoint = raw.parse().unwrap();
            assert_eq!(parsed.to_string(), raw);
            let json = serde_json::to_string(&parsed).unwrap();
            let decoded: AgentEndpoint = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, parsed);
        }
    }

    #[test]
    fn endpoint_rejects_invalid_inputs() {
        let bad = [
            "http://ag_1/usb/dev1",
            "agent://",
            "agent://ag_1/usb",
            "agent://ag_1/usb/dev1/extra",
            "agent://ag_1/serial/dev1",
            "agent://ag_1/usb/dev1?foo=1",
            "agent://ag_1/usb/dev1#frag",
            "agent://user@ag_1/usb/dev1",
            "agent://ag_1/usb/..",
            "agent://ag_1/usb/a..b",
            "agent://ag_1:8080/usb/dev1",
            "agent://ag_1/usb/has space",
            "agent:///usb/dev1",
            "agent://ag_1/usb/",
        ];
        for raw in bad {
            assert!(
                raw.parse::<AgentEndpoint>().is_err(),
                "expected error for {raw}"
            );
        }
    }

    #[test]
    fn usb_device_key_prefers_serial_and_falls_back_to_port_path() {
        let (k1, fallback1) = build_usb_device_key(0x04B8, 0x0705, Some("SIM001"), Some("1.2"));
        assert_eq!(k1, "04b8-0705-sn-SIM001");
        assert!(!fallback1);

        let (k2, fallback2) = build_usb_device_key(0x04F9, 0x2086, Some("   "), Some("1-2.3"));
        assert_eq!(k2, "04f9-2086-path-1-2.3");
        assert!(fallback2);

        let ep = AgentEndpoint::new("ag_test", TransportKind::Usb, &k2).unwrap();
        assert_eq!(ep.to_string(), "agent://ag_test/usb/04f9-2086-path-1-2.3");
    }

    #[test]
    fn loose_serial_match_ignores_leading_zeros() {
        assert!(serial_matches_loose("000ABC123", "abc123"));
        assert!(serial_matches_loose("0000", "0"));
        assert!(!serial_matches_loose("", ""));
        assert!(!serial_matches_loose("ABC123", "ABC124"));
    }

    #[test]
    fn ble_device_key_normalizes_mac_or_falls_back_to_sanitized_id() {
        assert_eq!(
            build_ble_device_key(Some("02:00:00:aa:bb:cc"), None).as_deref(),
            Some("020000AABBCC")
        );
        assert_eq!(
            build_ble_device_key(Some("02-00-00-01-02-03"), Some("ignored")).as_deref(),
            Some("020000010203")
        );
        assert_eq!(
            build_ble_device_key(None, Some("dev/uuid 001")).as_deref(),
            Some("ble-dev-uuid-001")
        );
        let key = build_ble_device_key(Some("02:00:00:00:00:01"), None).unwrap();
        let ep = AgentEndpoint::new("ag_ble", TransportKind::Ble, &key).unwrap();
        assert_eq!(ep.to_string(), "agent://ag_ble/ble/020000000001");
    }

    #[test]
    fn wifi_direct_device_key_prefers_bssid_and_falls_back_to_ssid() {
        assert_eq!(
            build_wifi_direct_device_key(Some("02:00:00:aa:bb:cc"), "DIRECT-12345_QL-810W")
                .as_deref(),
            Some("020000AABBCC")
        );
        assert_eq!(
            build_wifi_direct_device_key(Some("02-00-00-01-02-03"), "Brother VC-500W 1234")
                .as_deref(),
            Some("020000010203")
        );
        let zero_bssid = ["00"; 6].join(":");
        let zero_key =
            build_wifi_direct_device_key(Some(&zero_bssid), "Brother VC-500W 1234").unwrap();
        assert!(zero_key.starts_with("wd-Brother-VC-500W-1234-"));
        assert_eq!(
            zero_key,
            build_wifi_direct_device_key(None, "Brother VC-500W 1234").unwrap()
        );
        let direct_key = build_wifi_direct_device_key(None, "DIRECT-12345_PT-P950NW").unwrap();
        assert!(direct_key.starts_with("wd-DIRECT-12345_PT-P950NW-"));
        assert_eq!(build_wifi_direct_device_key(None, "   "), None);

        let key = build_wifi_direct_device_key(None, "Brother VC-500W 1234").unwrap();
        let ep = AgentEndpoint::new("ag_wd", TransportKind::WifiDirect, &key).unwrap();
        assert_eq!(ep.to_string(), format!("agent://ag_wd/wifi_direct/{key}"));
    }

    #[test]
    fn b7_wifi_direct_key_without_bssid_avoids_collisions_and_supports_non_ascii() {
        let k1 = build_wifi_direct_device_key(None, "My Printer!").unwrap();
        let k2 = build_wifi_direct_device_key(None, "My-Printer?").unwrap();
        assert_ne!(
            k1.to_ascii_lowercase(),
            k2.to_ascii_lowercase(),
            "distinct SSIDs with punctuation/spaces must not collide"
        );

        let k_upper = build_wifi_direct_device_key(None, "Printer A").unwrap();
        let k_lower = build_wifi_direct_device_key(None, "printer a").unwrap();
        assert_ne!(
            k_upper.to_ascii_lowercase(),
            k_lower.to_ascii_lowercase(),
            "case-distinct SSIDs must remain distinct after canonical lowercasing"
        );

        let zh1 = build_wifi_direct_device_key(None, "仓库标签机甲")
            .expect("non-ASCII SSID must produce a valid URI-safe key");
        let zh2 = build_wifi_direct_device_key(None, "仓库标签机乙")
            .expect("non-ASCII SSID must produce a valid URI-safe key");
        assert_ne!(zh1, zh2);
        assert!(AgentEndpoint::new("ag_wd", TransportKind::WifiDirect, &zh1).is_ok());
        assert!(AgentEndpoint::new("ag_wd", TransportKind::WifiDirect, &zh2).is_ok());
    }

    #[test]
    fn b6_wifi_direct_key_without_bssid_hashes_raw_ssid_bytes() {
        let plain = build_wifi_direct_device_key(None, "Printer").unwrap();
        let leading = build_wifi_direct_device_key(None, " Printer").unwrap();
        let trailing = build_wifi_direct_device_key(None, "Printer ").unwrap();
        assert_ne!(
            plain, leading,
            "leading space SSID must produce a different key"
        );
        assert_ne!(
            plain, trailing,
            "trailing space SSID must produce a different key"
        );
        assert_ne!(leading, trailing);
        assert_eq!(build_wifi_direct_device_key(None, "   "), None);
    }
}
