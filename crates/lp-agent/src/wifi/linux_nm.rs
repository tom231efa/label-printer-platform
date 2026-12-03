//! Pure NetworkManager D-Bus protocol helpers for the Linux Wi-Fi Direct backend:
//! constants, volatile settings dictionary construction, AP/IP4/DHCP4 parsing, and state/error
//! mapping. Contains zero D-Bus I/O so every rule can be deterministically unit-tested offline.

use crate::wifi::{Ipv4Cidr, UplinkHint, WifiError, WifiLinkState, WifiResult};
use lp_agent_proto::{ScannedWifiAp, SecretPassphrase, WifiSecurityKind};
use std::{
    collections::{HashMap, HashSet},
    net::Ipv4Addr,
};
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

pub const NM_BUS_NAME: &str = "org.freedesktop.NetworkManager";
pub const NM_OBJECT_PATH: &str = "/org/freedesktop/NetworkManager";
pub const NM_SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";

pub const NM_IFACE_MANAGER: &str = "org.freedesktop.NetworkManager";
pub const NM_IFACE_SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
pub const NM_IFACE_SETTINGS_CONN: &str = "org.freedesktop.NetworkManager.Settings.Connection";
pub const NM_IFACE_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
pub const NM_IFACE_DEVICE_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
pub const NM_IFACE_ACCESS_POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
pub const NM_IFACE_ACTIVE_CONN: &str = "org.freedesktop.NetworkManager.Connection.Active";
pub const NM_IFACE_IP4_CONFIG: &str = "org.freedesktop.NetworkManager.IP4Config";
pub const NM_IFACE_IP6_CONFIG: &str = "org.freedesktop.NetworkManager.IP6Config";
pub const NM_IFACE_DHCP4_CONFIG: &str = "org.freedesktop.NetworkManager.DHCP4Config";
pub const DBUS_IFACE_PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// Prefix attached to every volatile NetworkManager connection ID created by `lp-agent`.
pub const NM_CONNECTION_ID_PREFIX: &str = "lp-agent-wd-";
/// High IPv4 route metric so secondary SoftAP links never outrank primary uplink routes.
pub const NM_WIFI_DIRECT_ROUTE_METRIC: i64 = 20_000;
/// Single authentication attempt per connection (no implicit PSK retry loops).
pub const NM_AUTH_RETRIES_ONCE: i32 = 1;

// `NMDeviceType` values from NetworkManager D-Bus API reference.
pub const NM_DEVICE_TYPE_ETHERNET: u32 = 1;
pub const NM_DEVICE_TYPE_WIFI: u32 = 2;
pub const NM_DEVICE_TYPE_BT: u32 = 5;
pub const NM_DEVICE_TYPE_WIMAX: u32 = 7;
pub const NM_DEVICE_TYPE_MODEM: u32 = 8;
pub const NM_DEVICE_TYPE_WIFI_P2P: u32 = 30;

// `NM80211Mode` values.
pub const NM_802_11_MODE_ADHOC: u32 = 1;
pub const NM_802_11_MODE_MESH: u32 = 4;

// `NM80211ApFlags` and `NM80211ApSecurityFlags` bitmasks.
pub const NM_802_11_AP_FLAGS_PRIVACY: u32 = 0x0000_0001;
pub const NM_802_11_AP_SEC_KEY_MGMT_PSK: u32 = 0x0000_0100;

// `NMDeviceState` values.
pub const NM_DEVICE_STATE_UNKNOWN: u32 = 0;
pub const NM_DEVICE_STATE_UNMANAGED: u32 = 10;
pub const NM_DEVICE_STATE_UNAVAILABLE: u32 = 20;
pub const NM_DEVICE_STATE_DISCONNECTED: u32 = 30;
pub const NM_DEVICE_STATE_PREPARE: u32 = 40;
pub const NM_DEVICE_STATE_CONFIG: u32 = 50;
pub const NM_DEVICE_STATE_NEED_AUTH: u32 = 60;
pub const NM_DEVICE_STATE_IP_CONFIG: u32 = 70;
pub const NM_DEVICE_STATE_IP_CHECK: u32 = 80;
pub const NM_DEVICE_STATE_SECONDARIES: u32 = 90;
pub const NM_DEVICE_STATE_ACTIVATED: u32 = 100;
pub const NM_DEVICE_STATE_DEACTIVATING: u32 = 110;
pub const NM_DEVICE_STATE_FAILED: u32 = 120;

// `NMDeviceStateReason` values relevant to Wi-Fi SoftAP connections.
pub const NM_DEVICE_STATE_REASON_CONFIG_FAILED: u32 = 4;
pub const NM_DEVICE_STATE_REASON_IP_CONFIG_UNAVAILABLE: u32 = 5;
pub const NM_DEVICE_STATE_REASON_IP_CONFIG_EXPIRED: u32 = 6;
pub const NM_DEVICE_STATE_REASON_NO_SECRETS: u32 = 7;
pub const NM_DEVICE_STATE_REASON_SUPPLICANT_DISCONNECT: u32 = 8;
pub const NM_DEVICE_STATE_REASON_SUPPLICANT_CONFIG_FAILED: u32 = 9;
pub const NM_DEVICE_STATE_REASON_SUPPLICANT_FAILED: u32 = 10;
pub const NM_DEVICE_STATE_REASON_SUPPLICANT_TIMEOUT: u32 = 11;
pub const NM_DEVICE_STATE_REASON_DHCP_START_FAILED: u32 = 15;
pub const NM_DEVICE_STATE_REASON_DHCP_ERROR: u32 = 16;
pub const NM_DEVICE_STATE_REASON_DHCP_FAILED: u32 = 17;
pub const NM_DEVICE_STATE_REASON_FIRMWARE_MISSING: u32 = 35;
pub const NM_DEVICE_STATE_REASON_REMOVED: u32 = 36;
pub const NM_DEVICE_STATE_REASON_SLEEPING: u32 = 37;
pub const NM_DEVICE_STATE_REASON_CONNECTION_REMOVED: u32 = 38;
pub const NM_DEVICE_STATE_REASON_USER_REQUESTED: u32 = 39;
pub const NM_DEVICE_STATE_REASON_SSID_NOT_FOUND: u32 = 53;
pub const NM_DEVICE_STATE_REASON_IP_ADDRESS_DUPLICATE: u32 = 64;
pub const NM_DEVICE_STATE_REASON_NETWORKING_OFF: u32 = 78;

// `NMActiveConnectionState` values.
pub const NM_ACTIVE_CONNECTION_STATE_ACTIVATING: u32 = 1;
pub const NM_ACTIVE_CONNECTION_STATE_ACTIVATED: u32 = 2;
pub const NM_ACTIVE_CONNECTION_STATE_DEACTIVATING: u32 = 3;
pub const NM_ACTIVE_CONNECTION_STATE_DEACTIVATED: u32 = 4;

// `NMActiveConnectionStateReason` values.
pub const NM_ACTIVE_CONNECTION_STATE_REASON_USER_DISCONNECTED: u32 = 2;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_DEVICE_DISCONNECTED: u32 = 3;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_IP_CONFIG_INVALID: u32 = 5;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_CONNECT_TIMEOUT: u32 = 6;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_NO_SECRETS: u32 = 9;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_LOGIN_FAILED: u32 = 10;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_CONNECTION_REMOVED: u32 = 11;
pub const NM_ACTIVE_CONNECTION_STATE_REASON_DEVICE_REMOVED: u32 = 14;

// `NMSettingsConnectionFlags` bitmasks.
pub const NM_SETTINGS_CONNECTION_FLAG_UNSAVED: u32 = 0x01;
pub const NM_SETTINGS_CONNECTION_FLAG_VOLATILE: u32 = 0x04;

// `NMSettingSecretFlags` (0 = stored in-memory on the volatile profile, never prompts a secret agent).
pub const NM_SETTING_SECRET_FLAG_NONE: u32 = 0;

/// D-Bus `a{sa{sv}}` connection settings dictionary passed to `AddAndActivateConnection2`.
pub type NmConnectionSettings = HashMap<String, HashMap<String, OwnedVariant>>;
/// D-Bus `a{sv}` options dictionary passed to `AddAndActivateConnection2`.
pub type NmOptionMap = HashMap<String, OwnedVariant>;

const MAX_SSID_BYTES: usize = 32;

/// Builds a unique, recognizable agent-managed connection ID (`lp-agent-wd-<nic>-<short>`).
pub fn build_connection_id(nic_id: &str, unique_tag: &str) -> String {
    let clean_nic: String = nic_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(16)
        .collect();
    let clean_tag: String = unique_tag
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let nic_part = if clean_nic.is_empty() {
        "wifi"
    } else {
        clean_nic.as_str()
    };
    if clean_tag.is_empty() {
        format!("{NM_CONNECTION_ID_PREFIX}{nic_part}")
    } else {
        format!("{NM_CONNECTION_ID_PREFIX}{nic_part}-{clean_tag}")
    }
}

/// Returns `true` when `id` carries the `lp-agent` Wi-Fi Direct prefix.
pub fn is_agent_managed_connection_id(id: &str) -> bool {
    id.starts_with(NM_CONNECTION_ID_PREFIX)
}

/// Returns `true` only when a NetworkManager settings profile is both agent-prefixed and
/// non-persistent (in-memory / volatile / unsaved with no disk backing), ensuring user-saved
/// profiles on disk are never touched during crash recovery.
pub fn is_agent_leftover_settings_profile(
    id: &str,
    unsaved: bool,
    flags: u32,
    filename: &str,
) -> bool {
    if !is_agent_managed_connection_id(id) {
        return false;
    }
    let has_in_memory_flag =
        (flags & (NM_SETTINGS_CONNECTION_FLAG_UNSAVED | NM_SETTINGS_CONNECTION_FLAG_VOLATILE)) != 0;
    let no_backing_file = filename.trim().is_empty();
    (unsaved || has_in_memory_flag) && no_backing_file
}

/// Returns `true` when `path` is a real D-Bus object path (non-empty and not the `"/"` sentinel).
pub fn is_valid_object_path(path: Option<&str>) -> bool {
    matches!(path, Some(p) if !p.is_empty() && p != "/")
}

/// Parses a colon/dash-separated or raw 12-hex MAC/BSSID string into 6 bytes.
/// Rejects malformed strings and the all-zero placeholder address.
pub fn parse_mac_bytes(raw: &str) -> Option<Vec<u8>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let hex: String = trimmed.chars().filter(|c| *c != ':' && *c != '-').collect();
    if hex.len() != 12 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(6);
    for idx in (0..12).step_by(2) {
        let byte = u8::from_str_radix(&hex[idx..idx + 2], 16).ok()?;
        out.push(byte);
    }
    if out.iter().all(|&b| b == 0) {
        return None;
    }
    Some(out)
}

/// Formats a MAC/BSSID string into canonical uppercase colon-separated form (`AA:BB:CC:DD:EE:FF`).
pub fn normalize_mac_str(raw: &str) -> Option<String> {
    let b = parse_mac_bytes(raw)?;
    Some(format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        b[0], b[1], b[2], b[3], b[4], b[5]
    ))
}

fn owned_variant(v: Variant<'static>) -> OwnedVariant {
    OwnedVariant::try_from(v).expect("non-fd D-Bus variant conversion is infallible")
}

/// Constructs the NetworkManager `AddAndActivateConnection2` connection settings dictionary for a
/// non-persistent, route-isolated, DNS-isolated SoftAP STA connection.
pub fn build_volatile_connection_settings(
    nic_id: &str,
    ssid: &str,
    bssid: Option<&str>,
    security: WifiSecurityKind,
    passphrase: Option<&SecretPassphrase>,
    connection_id: &str,
    uuid: &str,
) -> WifiResult<NmConnectionSettings> {
    if nic_id.trim().is_empty() {
        return Err(WifiError::NicNotFound(nic_id.to_owned()));
    }
    if ssid.is_empty() || ssid.len() > MAX_SSID_BYTES {
        return Err(WifiError::Io("无线网络名称长度无效".into()));
    }
    let use_wpa_psk = match security {
        WifiSecurityKind::Open => false,
        WifiSecurityKind::Wpa2Psk => {
            if passphrase.is_none_or(SecretPassphrase::is_empty) {
                return Err(WifiError::CredentialRequired);
            }
            true
        }
        WifiSecurityKind::Unknown => passphrase.is_some_and(|p| !p.is_empty()),
    };

    let mut connection = HashMap::new();
    connection.insert(
        "id".to_owned(),
        owned_variant(Variant::from(connection_id.to_owned())),
    );
    connection.insert(
        "uuid".to_owned(),
        owned_variant(Variant::from(uuid.to_owned())),
    );
    connection.insert(
        "type".to_owned(),
        owned_variant(Variant::from("802-11-wireless".to_owned())),
    );
    connection.insert(
        "interface-name".to_owned(),
        owned_variant(Variant::from(nic_id.to_owned())),
    );
    connection.insert("autoconnect".to_owned(), OwnedVariant::from(false));
    connection.insert(
        "auth-retries".to_owned(),
        OwnedVariant::from(NM_AUTH_RETRIES_ONCE),
    );

    let mut wireless = HashMap::new();
    wireless.insert(
        "ssid".to_owned(),
        owned_variant(Variant::from(ssid.as_bytes().to_vec())),
    );
    wireless.insert(
        "mode".to_owned(),
        owned_variant(Variant::from("infrastructure".to_owned())),
    );
    if let Some(bssid_bytes) = bssid.and_then(parse_mac_bytes) {
        wireless.insert(
            "bssid".to_owned(),
            owned_variant(Variant::from(bssid_bytes)),
        );
    }

    let mut ipv4 = HashMap::new();
    ipv4.insert(
        "method".to_owned(),
        owned_variant(Variant::from("auto".to_owned())),
    );
    ipv4.insert("never-default".to_owned(), OwnedVariant::from(true));
    ipv4.insert("ignore-auto-dns".to_owned(), OwnedVariant::from(true));
    ipv4.insert("ignore-auto-routes".to_owned(), OwnedVariant::from(true));
    ipv4.insert(
        "route-metric".to_owned(),
        OwnedVariant::from(NM_WIFI_DIRECT_ROUTE_METRIC),
    );
    ipv4.insert("may-fail".to_owned(), OwnedVariant::from(false));

    let mut ipv6 = HashMap::new();
    ipv6.insert(
        "method".to_owned(),
        owned_variant(Variant::from("disabled".to_owned())),
    );

    let mut settings = HashMap::new();
    settings.insert("connection".to_owned(), connection);
    settings.insert("802-11-wireless".to_owned(), wireless);
    if use_wpa_psk {
        let psk = passphrase
            .map(SecretPassphrase::as_str)
            .ok_or(WifiError::CredentialRequired)?;
        let mut wifi_sec = HashMap::new();
        wifi_sec.insert(
            "key-mgmt".to_owned(),
            owned_variant(Variant::from("wpa-psk".to_owned())),
        );
        wifi_sec.insert(
            "psk".to_owned(),
            owned_variant(Variant::from(psk.to_owned())),
        );
        wifi_sec.insert(
            "psk-flags".to_owned(),
            OwnedVariant::from(NM_SETTING_SECRET_FLAG_NONE),
        );
        settings.insert("802-11-wireless-security".to_owned(), wifi_sec);
    }
    settings.insert("ipv4".to_owned(), ipv4);
    settings.insert("ipv6".to_owned(), ipv6);
    Ok(settings)
}

/// Builds the `options` dictionary for `AddAndActivateConnection2`:
/// - `persist = "volatile"` prevents writing any file to disk and auto-deletes on disconnect.
/// - `bind-activation = "dbus-client"` auto-disconnects when the agent's D-Bus client exits.
pub fn build_add_and_activate_options() -> NmOptionMap {
    let mut options = HashMap::new();
    options.insert(
        "persist".to_owned(),
        owned_variant(Variant::from("volatile".to_owned())),
    );
    options.insert(
        "bind-activation".to_owned(),
        owned_variant(Variant::from("dbus-client".to_owned())),
    );
    options
}

/// Maps `NMDeviceState` + managed/radio flags to `(WifiLinkState, powered)`.
pub fn map_device_state(
    nm_state: u32,
    managed: bool,
    global_wifi_enabled: bool,
) -> (WifiLinkState, bool) {
    if !global_wifi_enabled || !managed {
        return (WifiLinkState::Unavailable, false);
    }
    match nm_state {
        NM_DEVICE_STATE_UNKNOWN | NM_DEVICE_STATE_UNMANAGED | NM_DEVICE_STATE_UNAVAILABLE => {
            (WifiLinkState::Unavailable, false)
        }
        NM_DEVICE_STATE_DISCONNECTED | NM_DEVICE_STATE_DEACTIVATING | NM_DEVICE_STATE_FAILED => {
            (WifiLinkState::Disconnected, true)
        }
        NM_DEVICE_STATE_PREPARE
        | NM_DEVICE_STATE_CONFIG
        | NM_DEVICE_STATE_NEED_AUTH
        | NM_DEVICE_STATE_IP_CONFIG
        | NM_DEVICE_STATE_IP_CHECK
        | NM_DEVICE_STATE_SECONDARIES => (WifiLinkState::Connecting, true),
        NM_DEVICE_STATE_ACTIVATED => (WifiLinkState::Connected, true),
        _ => (WifiLinkState::Unavailable, false),
    }
}

/// Classifies an access point's security from NetworkManager's `Flags`, `WpaFlags`, and `RsnFlags`.
pub fn map_ap_security(flags: u32, wpa_flags: u32, rsn_flags: u32) -> WifiSecurityKind {
    if (flags & NM_802_11_AP_FLAGS_PRIVACY) == 0 && wpa_flags == 0 && rsn_flags == 0 {
        return WifiSecurityKind::Open;
    }
    if ((rsn_flags | wpa_flags) & NM_802_11_AP_SEC_KEY_MGMT_PSK) != 0 {
        return WifiSecurityKind::Wpa2Psk;
    }
    WifiSecurityKind::Unknown
}

/// Parses one `org.freedesktop.NetworkManager.AccessPoint` property dictionary into a
/// [`ScannedWifiAp`], filtering out hidden/empty SSIDs and non-infrastructure Ad-hoc/mesh entries.
pub fn parse_scanned_ap(props: &HashMap<String, OwnedVariant>) -> Option<ScannedWifiAp> {
    if let Some(mode) = prop_u32(props, "Mode")
        && matches!(mode, NM_802_11_MODE_ADHOC | NM_802_11_MODE_MESH)
    {
        return None;
    }
    let ssid_bytes = prop_bytes(props, "Ssid")?;
    let ssid = decode_ssid_bytes(&ssid_bytes)?;
    let bssid = prop_str(props, "HwAddress").and_then(|raw| normalize_mac_str(&raw));
    let signal_percent = prop_u8(props, "Strength").map(|s| s.min(100));
    let flags = prop_u32(props, "Flags").unwrap_or(0);
    let wpa_flags = prop_u32(props, "WpaFlags").unwrap_or(0);
    let rsn_flags = prop_u32(props, "RsnFlags").unwrap_or(0);
    Some(ScannedWifiAp {
        ssid,
        bssid,
        signal_percent,
        security: map_ap_security(flags, wpa_flags, rsn_flags),
    })
}

/// Decodes raw 802.11 SSID octets, returning `None` for hidden/empty or NUL-only beacons.
pub fn decode_ssid_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.iter().all(|&b| b == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes).into_owned();
    if text.trim().is_empty() {
        return None;
    }
    Some(text)
}

/// Deduplicates scanned APs by `(ssid, bssid)` (retaining strongest signal) and sorts
/// deterministically by signal strength descending, then SSID, then BSSID.
pub fn deduplicate_and_sort_aps(aps: Vec<ScannedWifiAp>) -> Vec<ScannedWifiAp> {
    let mut by_key: HashMap<(String, Option<String>), ScannedWifiAp> = HashMap::new();
    for ap in aps {
        let key = (ap.ssid.clone(), ap.bssid.clone());
        by_key
            .entry(key)
            .and_modify(|existing| {
                if ap.signal_percent > existing.signal_percent {
                    existing.signal_percent = ap.signal_percent;
                }
                if existing.security == WifiSecurityKind::Unknown
                    && ap.security != WifiSecurityKind::Unknown
                {
                    existing.security = ap.security;
                }
            })
            .or_insert(ap);
    }
    let mut out: Vec<ScannedWifiAp> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        b.signal_percent
            .cmp(&a.signal_percent)
            .then_with(|| a.ssid.cmp(&b.ssid))
            .then_with(|| a.bssid.cmp(&b.bssid))
    });
    out
}

/// Parses `org.freedesktop.NetworkManager.IP4Config` properties (`AddressData` + `Gateway`).
pub fn parse_ip4_config(
    props: &HashMap<String, OwnedVariant>,
) -> (Vec<Ipv4Cidr>, Option<Ipv4Addr>) {
    let mut addrs = Vec::new();
    if let Some(entries) = props
        .get("AddressData")
        .and_then(|v| Vec::<HashMap<String, OwnedVariant>>::try_from(v.clone()).ok())
    {
        for entry in entries {
            let Some(ip) = prop_str(&entry, "address").and_then(|s| s.parse::<Ipv4Addr>().ok())
            else {
                continue;
            };
            if ip.is_unspecified() {
                continue;
            }
            let prefix = prop_u32(&entry, "prefix")
                .map(|p| p.min(32) as u8)
                .unwrap_or(24);
            let cidr = Ipv4Cidr::new(ip, prefix);
            if !addrs.contains(&cidr) {
                addrs.push(cidr);
            }
        }
    }
    let gateway = prop_str(props, "Gateway")
        .and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
        .filter(|ip| !ip.is_unspecified());
    (addrs, gateway)
}

/// Strictly extracts DNS servers configured on an `org.freedesktop.NetworkManager.IP4Config`
/// object (`NameserverData` and legacy `Nameservers`). Fails closed (`Err`) when BOTH properties
/// are missing or malformed so missing DNS properties can never pass isolation checks as empty.
pub fn parse_ip4_nameservers(props: &HashMap<String, OwnedVariant>) -> WifiResult<Vec<String>> {
    super::isolation::parse_ip4_nameservers_strict(props)
}

/// Parses `org.freedesktop.NetworkManager.DHCP4Config.Options` to extract the DHCP server IP
/// (`dhcp_server_identifier`) and optional first DHCP router (`routers`).
pub fn parse_dhcp4_options(
    options: &HashMap<String, OwnedVariant>,
) -> (Option<Ipv4Addr>, Option<Ipv4Addr>) {
    let dhcp_server = prop_str(options, "dhcp_server_identifier")
        .and_then(|s| s.trim().parse::<Ipv4Addr>().ok())
        .filter(|ip| !ip.is_unspecified());
    let router = prop_str(options, "routers").and_then(|raw| {
        raw.split_whitespace().find_map(|tok| {
            tok.parse::<Ipv4Addr>()
                .ok()
                .filter(|ip| !ip.is_unspecified())
        })
    });
    (dhcp_server, router)
}

/// Maps `NMDeviceStateReason` on connection failure/disconnection to [`WifiError`].
pub fn map_device_state_reason(reason: u32, ssid: &str) -> WifiError {
    match reason {
        NM_DEVICE_STATE_REASON_NO_SECRETS
        | NM_DEVICE_STATE_REASON_SUPPLICANT_DISCONNECT
        | NM_DEVICE_STATE_REASON_SUPPLICANT_CONFIG_FAILED
        | NM_DEVICE_STATE_REASON_SUPPLICANT_FAILED
        | NM_DEVICE_STATE_REASON_SUPPLICANT_TIMEOUT => {
            WifiError::AuthFailed(format!("无线认证失败（NM 原因码 {reason}）"))
        }
        NM_DEVICE_STATE_REASON_SSID_NOT_FOUND => WifiError::SsidNotFound(ssid.to_owned()),
        NM_DEVICE_STATE_REASON_IP_CONFIG_UNAVAILABLE
        | NM_DEVICE_STATE_REASON_IP_CONFIG_EXPIRED
        | NM_DEVICE_STATE_REASON_DHCP_START_FAILED
        | NM_DEVICE_STATE_REASON_DHCP_ERROR
        | NM_DEVICE_STATE_REASON_DHCP_FAILED => {
            WifiError::DhcpFailed(format!("DHCP 获取地址失败（NM 原因码 {reason}）"))
        }
        NM_DEVICE_STATE_REASON_IP_ADDRESS_DUPLICATE => {
            WifiError::SubnetConflict("检测到 IPv4 地址冲突".into())
        }
        NM_DEVICE_STATE_REASON_REMOVED
        | NM_DEVICE_STATE_REASON_SLEEPING
        | NM_DEVICE_STATE_REASON_CONNECTION_REMOVED
        | NM_DEVICE_STATE_REASON_USER_REQUESTED
        | NM_DEVICE_STATE_REASON_NETWORKING_OFF => {
            WifiError::Disconnected(format!("连接已中断（NM 原因码 {reason}）"))
        }
        NM_DEVICE_STATE_REASON_CONFIG_FAILED | NM_DEVICE_STATE_REASON_FIRMWARE_MISSING => {
            WifiError::Io(format!("无线设备配置失败（NM 原因码 {reason}）"))
        }
        _ => WifiError::Io(format!("无线连接失败（NM 原因码 {reason}）")),
    }
}

/// Maps `NMActiveConnectionStateReason` when an active connection transitions to `DEACTIVATED`.
pub fn map_active_connection_reason(reason: u32, ssid: &str) -> WifiError {
    match reason {
        NM_ACTIVE_CONNECTION_STATE_REASON_NO_SECRETS
        | NM_ACTIVE_CONNECTION_STATE_REASON_LOGIN_FAILED => {
            WifiError::AuthFailed(format!("无线认证失败（活动连接原因码 {reason}）"))
        }
        NM_ACTIVE_CONNECTION_STATE_REASON_IP_CONFIG_INVALID => {
            WifiError::DhcpFailed("IPv4 配置无效".into())
        }
        NM_ACTIVE_CONNECTION_STATE_REASON_CONNECT_TIMEOUT => {
            WifiError::Timeout(format!("连接 {ssid} 超时"))
        }
        NM_ACTIVE_CONNECTION_STATE_REASON_USER_DISCONNECTED
        | NM_ACTIVE_CONNECTION_STATE_REASON_DEVICE_DISCONNECTED
        | NM_ACTIVE_CONNECTION_STATE_REASON_CONNECTION_REMOVED
        | NM_ACTIVE_CONNECTION_STATE_REASON_DEVICE_REMOVED => {
            WifiError::Disconnected(format!("无线连接已断开（活动连接原因码 {reason}）"))
        }
        _ => WifiError::Io(format!("无线连接已终止（活动连接原因码 {reason}）")),
    }
}

/// Returns `true` when a `RequestScan` D-Bus error simply means NM rate-limited an immediate
/// back-to-back scan (caller can safely return freshly cached APs instead of failing).
pub fn is_scan_rate_limited_error(err_text: &str) -> bool {
    let lower = err_text.to_ascii_lowercase();
    lower.contains("scanning not allowed immediately")
        || lower.contains("already scanning")
        || lower.contains("scan is already in progress")
}

/// Maps a `zbus::Error` message returned by NetworkManager or the system D-Bus daemon into
/// [`WifiError`]. Never includes any passphrase text.
pub fn map_nm_dbus_error(err_text: &str, ssid_hint: Option<&str>) -> WifiError {
    let lower = err_text.to_ascii_lowercase();
    if lower.contains("serviceunknown")
        || lower.contains("namehasnoowner")
        || lower.contains("servicestartfailed")
        || lower.contains("no such file or directory")
        || lower.contains("connection refused")
        || lower.contains("failed to connect to socket")
        || lower.contains("not provided by any .service")
    {
        return WifiError::NmUnavailable("未检测到运行中的 NetworkManager 或系统总线".into());
    }
    if lower.contains("permissiondenied")
        || lower.contains("accessdenied")
        || lower.contains("notauthorized")
        || lower.contains("not authorized")
        || lower.contains("insufficient privileges")
        || lower.contains("polkit")
    {
        return WifiError::PermissionDenied("缺少 NetworkManager 授权规则".into());
    }
    if lower.contains("802-11-wireless-security.psk")
        || lower.contains("property 'psk'")
        || lower.contains("nosecrets")
        || lower.contains("missing secret")
        || lower.contains("invalid psk")
        || lower.contains("authentication")
    {
        return WifiError::AuthFailed("无线密钥格式无效或认证失败".into());
    }
    if lower.contains("specificobjectnotfound") || lower.contains("accesspointnotfound") {
        return WifiError::SsidNotFound(ssid_hint.unwrap_or("").to_owned());
    }
    if lower.contains("unknowndevice") || lower.contains("devicenotfound") {
        return WifiError::NicNotFound("无线网卡不存在".into());
    }
    if lower.contains("timed out") || lower.contains("timeout") || lower.contains("noreply") {
        return WifiError::Timeout("NetworkManager D-Bus 调用超时".into());
    }
    WifiError::Io(format!("NetworkManager D-Bus 错误：{err_text}"))
}

/// Classifies one NetworkManager device's physical uplink medium conservatively.
///
/// Only real non-virtual Ethernet devices classify as `Wired`; Wi-Fi, Wi-Fi P2P, Bluetooth,
/// WiMAX, and cellular modems classify as `Wireless`; all other/virtual/tunnel devices classify
/// as `Unknown` (fail closed).
pub fn classify_nm_device_medium(
    device_type: u32,
    real: bool,
    interface: &str,
) -> crate::wifi::PrimaryUplinkKind {
    use crate::wifi::{PrimaryUplinkKind, uplink::is_virtual_wifi_name};
    match device_type {
        NM_DEVICE_TYPE_WIFI
        | NM_DEVICE_TYPE_WIFI_P2P
        | NM_DEVICE_TYPE_BT
        | NM_DEVICE_TYPE_WIMAX
        | NM_DEVICE_TYPE_MODEM => PrimaryUplinkKind::Wireless,
        NM_DEVICE_TYPE_ETHERNET if real && !is_virtual_wifi_name(interface) => {
            PrimaryUplinkKind::Wired
        }
        _ => PrimaryUplinkKind::Unknown,
    }
}

/// Returns `true` when a NetworkManager Wi-Fi device must be treated as the protected primary
/// uplink based on NetworkManager's `PrimaryConnection`/`Default` flags or [`UplinkHint`].
pub fn device_is_primary_uplink(
    dev_path: &str,
    interface: &str,
    if_index: Option<u32>,
    ipv4_addrs: &[Ipv4Cidr],
    is_agent_active: bool,
    protected_device_paths: &HashSet<String>,
    uplink_hint: Option<&UplinkHint>,
) -> bool {
    if protected_device_paths.contains(dev_path) {
        return true;
    }
    let Some(hint) = uplink_hint else {
        return false;
    };
    if hint
        .protected_nic_ids
        .iter()
        .any(|id| !id.trim().is_empty() && id.trim().eq_ignore_ascii_case(interface))
    {
        return true;
    }
    if if_index.is_some_and(|idx| hint.protected_if_indices.contains(&idx)) {
        return true;
    }
    if !is_agent_active {
        if let Some(ip) = hint.platform_local_ip
            && !ip.is_unspecified()
            && !ip.is_loopback()
            && ipv4_addrs.iter().any(|c| c.addr == ip)
        {
            return true;
        }
        if hint.uplink_ipv4_addrs.iter().any(|ip| {
            !ip.is_unspecified() && !ip.is_loopback() && ipv4_addrs.iter().any(|c| c.addr == *ip)
        }) {
            return true;
        }
    }
    false
}

pub fn prop_str(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|v| String::try_from(v.clone()).ok())
}

pub fn prop_bool(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<bool> {
    props.get(key).and_then(|v| bool::try_from(v.clone()).ok())
}

pub fn prop_u8(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<u8> {
    props.get(key).and_then(|v| u8::try_from(v.clone()).ok())
}

pub fn prop_u32(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<u32> {
    props.get(key).and_then(|v| u32::try_from(v.clone()).ok())
}

pub fn prop_i64(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<i64> {
    props.get(key).and_then(|v| i64::try_from(v.clone()).ok())
}

pub fn prop_bytes(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<Vec<u8>> {
    props
        .get(key)
        .and_then(|v| Vec::<u8>::try_from(v.clone()).ok())
}

pub fn prop_object_path(
    props: &HashMap<String, OwnedVariant>,
    key: &str,
) -> Option<OwnedObjectPath> {
    props
        .get(key)
        .and_then(|v| OwnedObjectPath::try_from(v.clone()).ok())
}

pub fn prop_object_paths(props: &HashMap<String, OwnedVariant>, key: &str) -> Vec<OwnedObjectPath> {
    props
        .get(key)
        .and_then(|v| Vec::<OwnedObjectPath>::try_from(v.clone()).ok())
        .unwrap_or_default()
}
