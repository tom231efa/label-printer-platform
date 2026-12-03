//! Pure cross-platform Windows Native Wi-Fi helpers: zeroizing temporary `WLANProfile` XML
//! generation and escaping, GUID/BSSID parsing and formatting, `WLAN_REASON_CODE` and Win32 error
//! mapping, and 802.11 state/security translation.
//!
//! Kept free of Win32 FFI calls so every unit test runs on both Linux and Windows builds.

use crate::wifi::{WifiError, WifiLinkState, WifiResult, uplink::strip_wifi_adapter_prefix};
use lp_agent_proto::{SecretPassphrase, WifiSecurityKind};
use std::{
    fmt,
    sync::atomic::{Ordering, compiler_fence},
};

/// Official Windows WLAN Profile v1 XML namespace (`[MS-GPWL]` schema `targetNamespace`).
pub const WLAN_PROFILE_V1_NS: &str = "http://www.microsoft.com/networking/WLAN/profile/v1";

/// Prefix applied to in-memory temporary profile `<name>` elements for log/event identification.
pub const TEMP_PROFILE_NAME_PREFIX: &str = "lp-agent-wd-";

/// Maximum 802.11 SSID byte length (`DOT11_SSID_MAX_LENGTH`).
pub const MAX_SSID_BYTES: usize = 32;

// Exact Win32 `ERROR_*` codes (verified at compile time on Windows against `windows-sys`).
pub const WIN32_ERROR_ACCESS_DENIED: u32 = 5;
pub const WIN32_ERROR_INVALID_HANDLE: u32 = 6;
pub const WIN32_ERROR_INVALID_PARAMETER: u32 = 87;
pub const WIN32_ERROR_SERVICE_NOT_ACTIVE: u32 = 1062;
pub const WIN32_ERROR_NOT_FOUND: u32 = 1168;
pub const WIN32_ERROR_BAD_PROFILE: u32 = 1206;
pub const WIN32_ERROR_INVALID_STATE: u32 = 5023;
pub const WIN32_ERROR_NDIS_DOT11_POWER_STATE_INVALID: u32 = 2_150_899_714;

// Exact Win32 `WLAN_REASON_CODE_*` constants (verified at compile time on Windows).
pub const WLAN_REASON_SUCCESS: u32 = 0;
pub const WLAN_REASON_NOT_VISIBLE: u32 = 163_842;
pub const WLAN_REASON_GP_DENIED: u32 = 163_843;
pub const WLAN_REASON_USER_DENIED: u32 = 163_844;
pub const WLAN_REASON_BSS_TYPE_NOT_ALLOWED: u32 = 163_845;
pub const WLAN_REASON_IN_BLOCKED_LIST: u32 = 163_847;
pub const WLAN_REASON_NETWORK_NOT_AVAILABLE: u32 = 163_851;
pub const WLAN_REASON_KEY_MISMATCH: u32 = 163_853;
pub const WLAN_REASON_UNSUPPORTED_SECURITY_SET_BY_OS: u32 = 196_609;
pub const WLAN_REASON_UNSUPPORTED_SECURITY_SET: u32 = 196_610;
pub const WLAN_REASON_USER_CANCELLED: u32 = 229_377;
pub const WLAN_REASON_ASSOCIATION_FAILURE: u32 = 229_378;
pub const WLAN_REASON_ASSOCIATION_TIMEOUT: u32 = 229_379;
pub const WLAN_REASON_PRE_SECURITY_FAILURE: u32 = 229_380;
pub const WLAN_REASON_START_SECURITY_FAILURE: u32 = 229_381;
pub const WLAN_REASON_SECURITY_FAILURE: u32 = 229_382;
pub const WLAN_REASON_SECURITY_TIMEOUT: u32 = 229_383;
pub const WLAN_REASON_ROAMING_SECURITY_FAILURE: u32 = 229_385;
pub const WLAN_REASON_DRIVER_DISCONNECTED: u32 = 229_387;
pub const WLAN_REASON_DISCONNECT_TIMEOUT: u32 = 229_391;
pub const WLAN_REASON_UI_REQUEST_TIMEOUT: u32 = 229_393;
pub const WLAN_REASON_TOO_MANY_SECURITY_ATTEMPTS: u32 = 229_394;
pub const WLAN_REASON_NO_VISIBLE_AP: u32 = 229_396;
pub const WLAN_REASON_MSMSEC_BASE: u32 = 262_144;
pub const WLAN_REASON_MSMSEC_PROFILE_KEY_LENGTH: u32 = 262_147;
pub const WLAN_REASON_MSMSEC_PROFILE_PSK_LENGTH: u32 = 262_148;
pub const WLAN_REASON_MSMSEC_PROFILE_PASSPHRASE_CHAR: u32 = 262_166;
pub const WLAN_REASON_MSMSEC_PROFILE_KEYMATERIAL_CHAR: u32 = 262_167;
pub const WLAN_REASON_MSMSEC_PROFILE_WRONG_KEYTYPE: u32 = 262_168;
pub const WLAN_REASON_MSMSEC_CAPABILITY_PROFILE_AUTH: u32 = 262_174;
pub const WLAN_REASON_MSMSEC_CAPABILITY_PROFILE_CIPHER: u32 = 262_175;
pub const WLAN_REASON_MSMSEC_AUTH_START_TIMEOUT: u32 = 294_914;
pub const WLAN_REASON_MSMSEC_AUTH_SUCCESS_TIMEOUT: u32 = 294_915;
pub const WLAN_REASON_MSMSEC_KEY_START_TIMEOUT: u32 = 294_916;
pub const WLAN_REASON_MSMSEC_KEY_SUCCESS_TIMEOUT: u32 = 294_917;
pub const WLAN_REASON_MSMSEC_M3_MISSING_KEY_DATA: u32 = 294_918;
pub const WLAN_REASON_MSMSEC_M3_MISSING_IE: u32 = 294_919;
pub const WLAN_REASON_MSMSEC_M3_MISSING_GRP_KEY: u32 = 294_920;
pub const WLAN_REASON_MSMSEC_NO_PAIRWISE_KEY: u32 = 294_923;
pub const WLAN_REASON_MSMSEC_G1_MISSING_KEY_DATA: u32 = 294_924;
pub const WLAN_REASON_MSMSEC_G1_MISSING_GRP_KEY: u32 = 294_925;
pub const WLAN_REASON_MSMSEC_PEER_INDICATED_INSECURE: u32 = 294_926;
pub const WLAN_REASON_MSMSEC_CANCELLED: u32 = 294_929;
pub const WLAN_REASON_MSMSEC_KEY_FORMAT: u32 = 294_930;
pub const WLAN_REASON_MSMSEC_DOWNGRADE_DETECTED: u32 = 294_931;
pub const WLAN_REASON_MSMSEC_PSK_MISMATCH_SUSPECTED: u32 = 294_932;
pub const WLAN_REASON_MSMSEC_FORCED_FAILURE: u32 = 294_933;
pub const WLAN_REASON_MSMSEC_M2_MISSING_KEY_DATA: u32 = 294_935;
pub const WLAN_REASON_MSMSEC_M2_MISSING_IE: u32 = 294_936;
pub const WLAN_REASON_MSMSEC_END: u32 = 327_679;

// Exact Win32 `DOT11_AUTH_ALGORITHM` values.
pub const DOT11_AUTH_OPEN: i32 = 1;
pub const DOT11_AUTH_WPA_PSK: i32 = 4;
pub const DOT11_AUTH_RSNA_PSK: i32 = 7;
pub const DOT11_AUTH_WPA3_SAE: i32 = 9;

// Exact Win32 `WLAN_INTERFACE_STATE` values.
pub const WLAN_STATE_NOT_READY: i32 = 0;
pub const WLAN_STATE_CONNECTED: i32 = 1;
pub const WLAN_STATE_AD_HOC_FORMED: i32 = 2;
pub const WLAN_STATE_DISCONNECTING: i32 = 3;
pub const WLAN_STATE_DISCONNECTED: i32 = 4;
pub const WLAN_STATE_ASSOCIATING: i32 = 5;
pub const WLAN_STATE_DISCOVERING: i32 = 6;
pub const WLAN_STATE_AUTHENTICATING: i32 = 7;

// Exact Win32 `WLAN_CONNECTION_MODE` value for in-memory temporary profiles.
pub const WLAN_CONNECTION_MODE_TEMPORARY_PROFILE: i32 = 1;

#[cfg(windows)]
const _: () = {
    use windows_sys::Win32::{Foundation, NetworkManagement::WiFi};
    assert!(WIN32_ERROR_ACCESS_DENIED == Foundation::ERROR_ACCESS_DENIED);
    assert!(WIN32_ERROR_INVALID_HANDLE == Foundation::ERROR_INVALID_HANDLE);
    assert!(WIN32_ERROR_INVALID_PARAMETER == Foundation::ERROR_INVALID_PARAMETER);
    assert!(WIN32_ERROR_SERVICE_NOT_ACTIVE == Foundation::ERROR_SERVICE_NOT_ACTIVE);
    assert!(WIN32_ERROR_NOT_FOUND == Foundation::ERROR_NOT_FOUND);
    assert!(WIN32_ERROR_BAD_PROFILE == Foundation::ERROR_BAD_PROFILE);
    assert!(WIN32_ERROR_INVALID_STATE == Foundation::ERROR_INVALID_STATE);
    assert!(WLAN_CONNECTION_MODE_TEMPORARY_PROFILE == WiFi::wlan_connection_mode_temporary_profile);
    assert!(
        WIN32_ERROR_NDIS_DOT11_POWER_STATE_INVALID
            == Foundation::ERROR_NDIS_DOT11_POWER_STATE_INVALID
    );
    assert!(WLAN_REASON_SUCCESS == WiFi::WLAN_REASON_CODE_SUCCESS);
    assert!(WLAN_REASON_NOT_VISIBLE == WiFi::WLAN_REASON_CODE_NOT_VISIBLE);
    assert!(WLAN_REASON_GP_DENIED == WiFi::WLAN_REASON_CODE_GP_DENIED);
    assert!(WLAN_REASON_USER_DENIED == WiFi::WLAN_REASON_CODE_USER_DENIED);
    assert!(WLAN_REASON_BSS_TYPE_NOT_ALLOWED == WiFi::WLAN_REASON_CODE_BSS_TYPE_NOT_ALLOWED);
    assert!(WLAN_REASON_IN_BLOCKED_LIST == WiFi::WLAN_REASON_CODE_IN_BLOCKED_LIST);
    assert!(WLAN_REASON_NETWORK_NOT_AVAILABLE == WiFi::WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE);
    assert!(WLAN_REASON_KEY_MISMATCH == WiFi::WLAN_REASON_CODE_KEY_MISMATCH);
    assert!(WLAN_REASON_USER_CANCELLED == WiFi::WLAN_REASON_CODE_USER_CANCELLED);
    assert!(WLAN_REASON_ASSOCIATION_FAILURE == WiFi::WLAN_REASON_CODE_ASSOCIATION_FAILURE);
    assert!(WLAN_REASON_ASSOCIATION_TIMEOUT == WiFi::WLAN_REASON_CODE_ASSOCIATION_TIMEOUT);
    assert!(WLAN_REASON_SECURITY_FAILURE == WiFi::WLAN_REASON_CODE_SECURITY_FAILURE);
    assert!(WLAN_REASON_SECURITY_TIMEOUT == WiFi::WLAN_REASON_CODE_SECURITY_TIMEOUT);
    assert!(WLAN_REASON_DRIVER_DISCONNECTED == WiFi::WLAN_REASON_CODE_DRIVER_DISCONNECTED);
    assert!(WLAN_REASON_NO_VISIBLE_AP == WiFi::WLAN_REASON_CODE_NO_VISIBLE_AP);
    assert!(WLAN_REASON_MSMSEC_BASE == WiFi::WLAN_REASON_CODE_MSMSEC_BASE);
    assert!(WLAN_REASON_MSMSEC_END == WiFi::WLAN_REASON_CODE_MSMSEC_END);
    assert!(
        WLAN_REASON_MSMSEC_KEY_START_TIMEOUT == WiFi::WLAN_REASON_CODE_MSMSEC_KEY_START_TIMEOUT
    );
    assert!(
        WLAN_REASON_MSMSEC_PSK_MISMATCH_SUSPECTED
            == WiFi::WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED
    );
    assert!(WLAN_REASON_MSMSEC_CANCELLED == WiFi::WLAN_REASON_CODE_MSMSEC_CANCELLED);
    assert!(DOT11_AUTH_OPEN == WiFi::DOT11_AUTH_ALGO_80211_OPEN);
    assert!(DOT11_AUTH_WPA_PSK == WiFi::DOT11_AUTH_ALGO_WPA_PSK);
    assert!(DOT11_AUTH_RSNA_PSK == WiFi::DOT11_AUTH_ALGO_RSNA_PSK);
    assert!(DOT11_AUTH_WPA3_SAE == WiFi::DOT11_AUTH_ALGO_WPA3_SAE);
    assert!(WLAN_STATE_NOT_READY == WiFi::wlan_interface_state_not_ready);
    assert!(WLAN_STATE_CONNECTED == WiFi::wlan_interface_state_connected);
    assert!(WLAN_STATE_DISCONNECTED == WiFi::wlan_interface_state_disconnected);
    assert!(WLAN_STATE_ASSOCIATING == WiFi::wlan_interface_state_associating);
    assert!(WLAN_STATE_AUTHENTICATING == WiFi::wlan_interface_state_authenticating);
};

/// Redacted, zero-on-drop holder for an in-memory temporary Windows `WLANProfile` XML document.
///
/// The XML may contain a plaintext `<keyMaterial>` element passed to `WlanConnect` with
/// `wlan_connection_mode_temporary_profile`; this wrapper ensures it is never printed in `Debug`
/// output and its heap buffer is zeroed before deallocation.
pub struct TemporaryProfileXml {
    profile_name: String,
    xml: String,
}

impl TemporaryProfileXml {
    /// Returns the `<WLANProfile><name>` value embedded in the temporary profile.
    pub fn profile_name(&self) -> &str {
        &self.profile_name
    }

    /// Returns the XML document text for immediate UTF-16 conversion into `WlanConnect`.
    pub fn as_str(&self) -> &str {
        &self.xml
    }
}

impl fmt::Debug for TemporaryProfileXml {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TemporaryProfileXml")
            .field("profile_name", &self.profile_name)
            .field("xml", &"[REDACTED]")
            .finish()
    }
}

impl Drop for TemporaryProfileXml {
    fn drop(&mut self) {
        // SAFETY: Writing `0u8` over owned UTF-8 bytes keeps `String` valid UTF-8 before free.
        unsafe {
            for b in self.xml.as_bytes_mut() {
                std::ptr::write_volatile(b, 0);
            }
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// Escapes XML character data (`&`, `<`, `>`, `"`, `'`) for safe insertion into `WLANProfile`.
pub fn escape_xml_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Encodes raw UTF-8 SSID bytes as uppercase hexadecimal for `<SSID><hex>...</hex></SSID>`.
pub fn encode_ssid_hex(ssid: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(ssid.len() * 2);
    for &b in ssid.as_bytes() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Builds a deterministic, schema-valid `<WLANProfile><name>` string for a temporary profile.
pub fn build_temp_profile_name(ssid: &str) -> String {
    let cleaned: String = ssid.chars().filter(|c| !c.is_control()).take(64).collect();
    if cleaned.is_empty() {
        format!("{TEMP_PROFILE_NAME_PREFIX}ap")
    } else {
        format!("{TEMP_PROFILE_NAME_PREFIX}{cleaned}")
    }
}

/// Builds a per-connection unique `<WLANProfile><name>` string so live `WlanQueryInterface`
/// association checks distinguish this agent's temporary connection from any user or prior profile
/// even when targeting the same SSID.
pub fn build_unique_temp_profile_name(ssid: &str) -> String {
    let raw_id = uuid::Uuid::new_v4().simple().to_string();
    let short_id = &raw_id[..8];
    let cleaned: String = ssid.chars().filter(|c| !c.is_control()).take(48).collect();
    if cleaned.is_empty() {
        format!("{TEMP_PROFILE_NAME_PREFIX}{short_id}-ap")
    } else {
        format!("{TEMP_PROFILE_NAME_PREFIX}{short_id}-{cleaned}")
    }
}

/// Generates an in-memory temporary `WLANProfile` XML document for `WlanConnect` with
/// `wlan_connection_mode_temporary_profile` using a deterministic profile name.
pub fn build_temporary_profile_xml(
    ssid: &str,
    security: WifiSecurityKind,
    passphrase: Option<&SecretPassphrase>,
) -> WifiResult<TemporaryProfileXml> {
    build_temporary_profile_xml_with_name(ssid, build_temp_profile_name(ssid), security, passphrase)
}

/// Generates an in-memory temporary `WLANProfile` XML document for `WlanConnect` with
/// `wlan_connection_mode_temporary_profile` using a caller-provided temporary `profile_name`.
///
/// Enforces:
/// - `<connectionType>ESS</connectionType>`
/// - `<connectionMode>manual</connectionMode>`
/// - `<autoSwitch>false</autoSwitch>`
/// - `<nonBroadcast>true</nonBroadcast>` so direct connection by known SSID works even when the
///   scan cache is empty (for example when OS location privacy restricts scanning).
/// - Strict XML escaping on SSID and passphrase.
pub fn build_temporary_profile_xml_with_name(
    ssid: &str,
    profile_name: String,
    security: WifiSecurityKind,
    passphrase: Option<&SecretPassphrase>,
) -> WifiResult<TemporaryProfileXml> {
    if ssid.is_empty() || ssid.len() > MAX_SSID_BYTES {
        return Err(WifiError::Io(format!(
            "无线网络名称长度无效（须为 1–{MAX_SSID_BYTES} 字节）"
        )));
    }
    if ssid.bytes().any(|b| b == 0) {
        return Err(WifiError::Io("无线网络名称不能包含空字符".into()));
    }

    let use_wpa2 = match security {
        WifiSecurityKind::Open => false,
        WifiSecurityKind::Wpa2Psk => true,
        WifiSecurityKind::Unknown => passphrase.is_some(),
    };

    let shared_key_xml = if use_wpa2 {
        let pw = passphrase.ok_or(WifiError::CredentialRequired)?;
        let raw = pw.as_str();
        if raw.is_empty() {
            return Err(WifiError::CredentialRequired);
        }
        if raw.bytes().any(|b| b.is_ascii_control()) {
            return Err(WifiError::AuthFailed("连接密码包含无效控制字符".into()));
        }
        let is_raw_psk_hex = raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_raw_psk_hex && !(8..=63).contains(&raw.len()) {
            return Err(WifiError::AuthFailed(
                "WPA2 连接密码须为 8–63 个字符或 64 位十六进制密钥".into(),
            ));
        }
        let key_type = if is_raw_psk_hex {
            "networkKey"
        } else {
            "passPhrase"
        };
        let escaped_pw = escape_xml_text(raw);
        let block = format!(
            "\n            <sharedKey>\n                <keyType>{key_type}</keyType>\n                <protected>false</protected>\n                <keyMaterial>{escaped_pw}</keyMaterial>\n            </sharedKey>"
        );
        // Zero temporary escaped copy immediately.
        let mut escaped_pw = escaped_pw;
        // SAFETY: Overwriting owned UTF-8 bytes with `0u8` keeps valid UTF-8 before drop.
        unsafe {
            for b in escaped_pw.as_bytes_mut() {
                std::ptr::write_volatile(b, 0);
            }
        }
        compiler_fence(Ordering::SeqCst);
        block
    } else {
        String::new()
    };

    let (auth, encryption) = if use_wpa2 {
        ("WPA2PSK", "AES")
    } else {
        ("open", "none")
    };

    let escaped_profile_name = escape_xml_text(&profile_name);
    let ssid_hex = encode_ssid_hex(ssid);
    let ssid_name_elem = if !ssid.bytes().any(|b| b.is_ascii_control()) {
        format!("\n            <name>{}</name>", escape_xml_text(ssid))
    } else {
        String::new()
    };

    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<WLANProfile xmlns=\"{WLAN_PROFILE_V1_NS}\">\n\
    <name>{escaped_profile_name}</name>\n\
    <SSIDConfig>\n\
        <SSID>\n\
            <hex>{ssid_hex}</hex>{ssid_name_elem}\n\
        </SSID>\n\
        <nonBroadcast>true</nonBroadcast>\n\
    </SSIDConfig>\n\
    <connectionType>ESS</connectionType>\n\
    <connectionMode>manual</connectionMode>\n\
    <autoSwitch>false</autoSwitch>\n\
    <MSM>\n\
        <security>\n\
            <authEncryption>\n\
                <authentication>{auth}</authentication>\n\
                <encryption>{encryption}</encryption>\n\
                <useOneX>false</useOneX>\n\
            </authEncryption>{shared_key_xml}\n\
        </security>\n\
    </MSM>\n\
</WLANProfile>"
    );

    let mut shared_key_xml = shared_key_xml;
    // SAFETY: Overwriting owned UTF-8 bytes with `0u8` keeps valid UTF-8 before drop.
    unsafe {
        for b in shared_key_xml.as_bytes_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);

    Ok(TemporaryProfileXml { profile_name, xml })
}

/// Platform-independent representation of a Win32 `GUID`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RawGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[cfg(windows)]
impl From<windows_sys::core::GUID> for RawGuid {
    fn from(g: windows_sys::core::GUID) -> Self {
        Self {
            data1: g.data1,
            data2: g.data2,
            data3: g.data3,
            data4: g.data4,
        }
    }
}

#[cfg(windows)]
impl From<RawGuid> for windows_sys::core::GUID {
    fn from(g: RawGuid) -> Self {
        Self {
            data1: g.data1,
            data2: g.data2,
            data3: g.data3,
            data4: g.data4,
        }
    }
}

/// Formats a GUID in canonical uppercase braced form (`{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`),
/// matching `IP_ADAPTER_ADDRESSES_LH.AdapterName`.
pub fn format_guid(guid: RawGuid) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7],
    )
}

/// Parses a Windows interface GUID string (with or without `{}` braces and optional `"wifi:"`
/// prefix, case-insensitive).
pub fn parse_guid(input: &str) -> Option<RawGuid> {
    let trimmed = strip_wifi_adapter_prefix(input.trim()).trim();
    let core = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(trimmed);
    let mut parts = core.split('-');
    let p1 = parts.next()?;
    let p2 = parts.next()?;
    let p3 = parts.next()?;
    let p4 = parts.next()?;
    let p5 = parts.next()?;
    if parts.next().is_some()
        || p1.len() != 8
        || p2.len() != 4
        || p3.len() != 4
        || p4.len() != 4
        || p5.len() != 12
    {
        return None;
    }
    let data1 = u32::from_str_radix(p1, 16).ok()?;
    let data2 = u16::from_str_radix(p2, 16).ok()?;
    let data3 = u16::from_str_radix(p3, 16).ok()?;
    let mut data4 = [0u8; 8];
    data4[0] = u8::from_str_radix(&p4[0..2], 16).ok()?;
    data4[1] = u8::from_str_radix(&p4[2..4], 16).ok()?;
    for (idx, chunk) in p5.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let hex = std::str::from_utf8(chunk).ok()?;
        data4[2 + idx] = u8::from_str_radix(hex, 16).ok()?;
    }
    Some(RawGuid {
        data1,
        data2,
        data3,
        data4,
    })
}

/// Normalizes a Windows interface GUID string to canonical uppercase braced form if valid.
pub fn normalize_guid_str(input: &str) -> Option<String> {
    parse_guid(input).map(format_guid)
}

/// Formats a 6-byte MAC/BSSID as uppercase colon-separated hex (`02:00:00:AA:BB:CC`).
pub fn format_bssid(mac: [u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

/// Parses a 6-byte BSSID/MAC string in `AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF`, or 12-hex form.
pub fn parse_bssid(input: &str) -> Option<[u8; 6]> {
    let hex_only: String = input
        .trim()
        .chars()
        .filter(|c| !matches!(c, ':' | '-'))
        .collect();
    if hex_only.len() != 12 || !hex_only.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 6];
    for (idx, chunk) in hex_only.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let part = std::str::from_utf8(chunk).ok()?;
        out[idx] = u8::from_str_radix(part, 16).ok()?;
    }
    Some(out)
}

/// Operation tag used to classify Win32 return codes from `wlanapi.dll` accurately.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WlanErrorOp {
    OpenHandle,
    EnumInterfaces,
    RegisterNotification,
    Scan,
    GetAvailableNetworks,
    GetBssList,
    Connect,
    Disconnect,
    QueryInterface,
    SetInterface,
}

/// Maps a non-zero Win32 error code returned directly by a `wlanapi.dll` call into [`WifiError`].
pub fn map_win32_wlan_error(code: u32, op: WlanErrorOp, context: &str) -> WifiError {
    match code {
        WIN32_ERROR_ACCESS_DENIED => match op {
            WlanErrorOp::Scan | WlanErrorOp::GetAvailableNetworks | WlanErrorOp::GetBssList => {
                WifiError::LocationPermissionDenied(format!(
                    "Windows 位置权限未开启，无法扫描或读取周边无线网络 ({context}, code={code})"
                ))
            }
            WlanErrorOp::Connect => WifiError::PermissionDenied(format!(
                "系统拒绝无线连接操作 ({context}, code={code})"
            )),
            _ => WifiError::PermissionDenied(format!(
                "缺少访问 Windows 无线接口的权限 ({context}, code={code})"
            )),
        },
        WIN32_ERROR_SERVICE_NOT_ACTIVE => WifiError::Io(format!(
            "Windows 无线自动配置服务未运行 ({context}, code={code})"
        )),
        WIN32_ERROR_NOT_FOUND | WIN32_ERROR_INVALID_HANDLE => {
            WifiError::NicNotFound(format!("{context} (code={code})"))
        }
        WIN32_ERROR_BAD_PROFILE => {
            WifiError::Io(format!("临时无线配置校验失败 ({context}, code={code})"))
        }
        WIN32_ERROR_NDIS_DOT11_POWER_STATE_INVALID => {
            WifiError::Io(format!("无线网卡射频未开启 ({context}, code=0x{code:08X})"))
        }
        WIN32_ERROR_INVALID_PARAMETER => {
            WifiError::Io(format!("无线接口调用参数无效 ({context}, code={code})"))
        }
        other => WifiError::Io(format!(
            "Windows 无线接口调用失败 ({context}, code={other})"
        )),
    }
}

/// Returns `true` when `reason_code` represents an authentication, 4-way handshake, or PSK error.
pub const fn is_wlan_auth_failure_reason(reason_code: u32) -> bool {
    if matches!(
        reason_code,
        WLAN_REASON_KEY_MISMATCH
            | WLAN_REASON_PRE_SECURITY_FAILURE
            | WLAN_REASON_START_SECURITY_FAILURE
            | WLAN_REASON_SECURITY_FAILURE
            | WLAN_REASON_SECURITY_TIMEOUT
            | WLAN_REASON_ROAMING_SECURITY_FAILURE
            | WLAN_REASON_TOO_MANY_SECURITY_ATTEMPTS
            | WLAN_REASON_UNSUPPORTED_SECURITY_SET
            | WLAN_REASON_UNSUPPORTED_SECURITY_SET_BY_OS
            | WLAN_REASON_MSMSEC_PROFILE_KEY_LENGTH
            | WLAN_REASON_MSMSEC_PROFILE_PSK_LENGTH
            | WLAN_REASON_MSMSEC_PROFILE_PASSPHRASE_CHAR
            | WLAN_REASON_MSMSEC_PROFILE_KEYMATERIAL_CHAR
            | WLAN_REASON_MSMSEC_PROFILE_WRONG_KEYTYPE
            | WLAN_REASON_MSMSEC_CAPABILITY_PROFILE_AUTH
            | WLAN_REASON_MSMSEC_CAPABILITY_PROFILE_CIPHER
            | WLAN_REASON_MSMSEC_AUTH_START_TIMEOUT
            | WLAN_REASON_MSMSEC_AUTH_SUCCESS_TIMEOUT
            | WLAN_REASON_MSMSEC_KEY_START_TIMEOUT
            | WLAN_REASON_MSMSEC_KEY_SUCCESS_TIMEOUT
            | WLAN_REASON_MSMSEC_M3_MISSING_KEY_DATA
            | WLAN_REASON_MSMSEC_M3_MISSING_IE
            | WLAN_REASON_MSMSEC_M3_MISSING_GRP_KEY
            | WLAN_REASON_MSMSEC_NO_PAIRWISE_KEY
            | WLAN_REASON_MSMSEC_G1_MISSING_KEY_DATA
            | WLAN_REASON_MSMSEC_G1_MISSING_GRP_KEY
            | WLAN_REASON_MSMSEC_PEER_INDICATED_INSECURE
            | WLAN_REASON_MSMSEC_KEY_FORMAT
            | WLAN_REASON_MSMSEC_DOWNGRADE_DETECTED
            | WLAN_REASON_MSMSEC_PSK_MISMATCH_SUSPECTED
            | WLAN_REASON_MSMSEC_FORCED_FAILURE
            | WLAN_REASON_MSMSEC_M2_MISSING_KEY_DATA
            | WLAN_REASON_MSMSEC_M2_MISSING_IE
    ) {
        return true;
    }
    // Any remaining MSMSEC code except explicit user cancellation indicates a security/auth error.
    reason_code >= WLAN_REASON_MSMSEC_BASE
        && reason_code <= WLAN_REASON_MSMSEC_END
        && reason_code != WLAN_REASON_MSMSEC_CANCELLED
}

/// Maps a non-zero `WLAN_REASON_CODE` from ACM connection notifications into [`WifiError`].
pub fn map_wlan_reason_code(
    reason_code: u32,
    ssid: &str,
    os_description: Option<&str>,
) -> WifiError {
    let suffix = match os_description.map(str::trim).filter(|s| !s.is_empty()) {
        Some(desc) => format!(" (reason=0x{reason_code:08X}, {desc})"),
        None => format!(" (reason=0x{reason_code:08X})"),
    };

    if is_wlan_auth_failure_reason(reason_code) {
        return WifiError::AuthFailed(format!("无线认证或密钥握手失败{suffix}"));
    }

    match reason_code {
        WLAN_REASON_NETWORK_NOT_AVAILABLE | WLAN_REASON_NOT_VISIBLE | WLAN_REASON_NO_VISIBLE_AP => {
            WifiError::SsidNotFound(format!("{ssid}{suffix}"))
        }
        WLAN_REASON_ASSOCIATION_TIMEOUT
        | WLAN_REASON_DISCONNECT_TIMEOUT
        | WLAN_REASON_UI_REQUEST_TIMEOUT => WifiError::Timeout(format!("无线关联超时{suffix}")),
        WLAN_REASON_GP_DENIED
        | WLAN_REASON_USER_DENIED
        | WLAN_REASON_IN_BLOCKED_LIST
        | WLAN_REASON_BSS_TYPE_NOT_ALLOWED => {
            WifiError::PermissionDenied(format!("无线连接被系统策略阻止{suffix}"))
        }
        WLAN_REASON_USER_CANCELLED
        | WLAN_REASON_MSMSEC_CANCELLED
        | WLAN_REASON_DRIVER_DISCONNECTED => {
            WifiError::Disconnected(format!("无线连接被中断{suffix}"))
        }
        WLAN_REASON_ASSOCIATION_FAILURE => {
            WifiError::Disconnected(format!("无线接入点拒绝关联或信号不可达{suffix}"))
        }
        _ => WifiError::Io(format!("无线连接失败{suffix}")),
    }
}

/// Translates `WLAN_AVAILABLE_NETWORK` security flags and `DOT11_AUTH_ALGORITHM` into
/// [`WifiSecurityKind`].
pub const fn map_dot11_security(security_enabled: bool, auth_algo: i32) -> WifiSecurityKind {
    if !security_enabled || auth_algo == DOT11_AUTH_OPEN {
        return WifiSecurityKind::Open;
    }
    match auth_algo {
        DOT11_AUTH_RSNA_PSK | DOT11_AUTH_WPA_PSK | DOT11_AUTH_WPA3_SAE => WifiSecurityKind::Wpa2Psk,
        _ => WifiSecurityKind::Unknown,
    }
}

/// Translates a Win32 `WLAN_INTERFACE_STATE` value into [`WifiLinkState`].
pub const fn map_wlan_interface_state(state: i32) -> WifiLinkState {
    match state {
        WLAN_STATE_CONNECTED | WLAN_STATE_AD_HOC_FORMED => WifiLinkState::Connected,
        WLAN_STATE_ASSOCIATING | WLAN_STATE_DISCOVERING | WLAN_STATE_AUTHENTICATING => {
            WifiLinkState::Connecting
        }
        WLAN_STATE_DISCONNECTED | WLAN_STATE_DISCONNECTING => WifiLinkState::Disconnected,
        _ => WifiLinkState::Unavailable,
    }
}

/// Pure representation of one infrastructure BSS entry returned by `WlanGetNetworkBssList`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsRawBssEntry {
    pub ssid: String,
    pub bssid: String,
    pub link_quality: u8,
}

/// Merges Windows `WlanGetNetworkBssList` entries with `WlanGetAvailableNetworkList` metadata.
///
/// Any SSID present in `available_by_ssid` without a corresponding BSS entry falls back to a
/// name-only [`lp_agent_proto::ScannedWifiAp`] with `bssid: None`; downstream discovery MUST treat
/// such entries as pending (`online = false`, `Candidate`) until verified live in the current run.
pub fn merge_windows_scan_lists(
    bss_entries: &[WindowsRawBssEntry],
    available_by_ssid: &std::collections::HashMap<String, (WifiSecurityKind, u8)>,
) -> Vec<lp_agent_proto::ScannedWifiAp> {
    let mut out = Vec::new();
    let mut seen_ssids = std::collections::HashSet::new();
    let mut seen_pairs = std::collections::HashSet::new();

    for entry in bss_entries {
        if entry.ssid.is_empty() {
            continue;
        }
        if !seen_pairs.insert((entry.ssid.clone(), entry.bssid.clone())) {
            continue;
        }
        seen_ssids.insert(entry.ssid.clone());
        let (security, avail_sig) = available_by_ssid
            .get(&entry.ssid)
            .copied()
            .unwrap_or((WifiSecurityKind::Unknown, 0));
        let bss_sig = entry.link_quality.min(100);
        let signal_percent = Some(if bss_sig > 0 { bss_sig } else { avail_sig });
        out.push(lp_agent_proto::ScannedWifiAp {
            ssid: entry.ssid.clone(),
            bssid: Some(entry.bssid.clone()),
            signal_percent,
            security,
        });
    }

    let mut fallback_ssids: Vec<&String> = available_by_ssid
        .keys()
        .filter(|ssid| !ssid.is_empty() && !seen_ssids.contains(ssid.as_str()))
        .collect();
    fallback_ssids.sort();
    for ssid in fallback_ssids {
        let (security, sig) = available_by_ssid[ssid];
        out.push(lp_agent_proto::ScannedWifiAp {
            ssid: ssid.clone(),
            bssid: None,
            signal_percent: Some(sig),
            security,
        });
    }
    out
}

#[cfg(test)]
#[path = "windows_profile_tests.rs"]
mod tests;
