//! Primary uplink protection, secondary Wi-Fi adapter eligibility classification, host status
//! derivation, subnet-conflict checks, and Wi-Fi Direct runtime configuration loading.
//!
//! Core safety invariants:
//! - The interface carrying the platform connection or lowest-metric system default route (whether
//!   wired or wireless) is ALWAYS classified as [`WifiNicRole::UplinkProtected`] and is NEVER
//!   scanned, modified, connected, or disconnected by Wi-Fi Direct — even if misconfigured in an
//!   explicit interface allowlist.
//! - A secondary Wi-Fi adapter already connected to a user's own Wi-Fi network is NOT preempted by
//!   default (`BusyUserWifi`), unless the administrator explicitly listed it in
//!   `wifi_direct_interfaces`.
//! - When OS location privacy blocks scanning, eligible secondary NICs remain usable for direct
//!   connection by known SSID while [`WifiDirectHostStatus::LocationPermissionDenied`] informs the
//!   platform that automatic scanning is unavailable.

use crate::wifi::{
    DEFAULT_WIFI_CONNECT_TIMEOUT, DEFAULT_WIFI_IDLE_TIMEOUT, DEFAULT_WIFI_OFFLINE_MISS_THRESHOLD,
    DEFAULT_WIFI_SCAN_INTERVAL, DEFAULT_WIFI_SCAN_TIMEOUT, MAX_WIFI_IDLE_TIMEOUT_SECS,
    MIN_WIFI_IDLE_TIMEOUT_SECS, PrimaryUplinkKind, UplinkHint, WifiInterfaceInfo, WifiLease,
    WifiLinkState, WifiNicRole,
};
use anyhow::{Context, Result, bail};
use lp_agent_proto::{AdapterCapability, TransportCapability, TransportKind, WifiDirectHostStatus};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket},
    path::Path,
    time::Duration,
};

/// Prefix used in `AdapterCapability.adapter_id` and `ReportedDevice.adapter_id` for Wi-Fi NICs.
pub const WIFI_ADAPTER_ID_PREFIX: &str = "wifi:";

/// Relative config filename under `state_dir` shared with agent concurrency settings.
const CONFIG_FILE_NAME: &str = "config.json";

/// Minimum configurable periodic Wi-Fi scan interval (15 s).
const MIN_WIFI_SCAN_INTERVAL_SECS: u64 = 15;
/// Maximum configurable periodic Wi-Fi scan interval (600 s).
const MAX_WIFI_SCAN_INTERVAL_SECS: u64 = 600;

/// Substrings identifying virtual/non-physical adapters that must never be treated as dedicated
/// physical STA Wi-Fi adapters.
const VIRTUAL_WIFI_NAME_MARKERS: &[&str] = &[
    "wi-fi direct virtual",
    "wifi direct virtual",
    "hosted network virtual",
    "virtualbox",
    "vmware",
    "hyper-v",
    "vethernet",
    "wsl",
    "tailscale",
    "wireguard",
    "zerotier",
    "tap-windows",
    "openvpn",
    "loopback",
];

/// Policy controlling which non-uplink secondary Wi-Fi adapters the agent may manage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WifiUplinkPolicy {
    /// Explicit allowlist of NIC IDs or display names authorized by the administrator to be taken
    /// over even when currently connected to a user Wi-Fi network.
    ///
    /// Primary uplink protection ALWAYS takes precedence over this list.
    pub allowed_interfaces: Vec<String>,
}

impl WifiUplinkPolicy {
    /// Returns `true` when `iface` matches an entry in [`Self::allowed_interfaces`].
    pub fn matches_allowlist(&self, iface: &WifiInterfaceInfo) -> bool {
        self.allowed_interfaces.iter().any(|entry| {
            let trimmed = entry.trim();
            !trimmed.is_empty()
                && (trimmed.eq_ignore_ascii_case(&iface.nic_id)
                    || trimmed.eq_ignore_ascii_case(&iface.display_name)
                    || trimmed
                        .strip_prefix(WIFI_ADAPTER_ID_PREFIX)
                        .is_some_and(|stripped| stripped.eq_ignore_ascii_case(&iface.nic_id)))
        })
    }
}

/// Runtime Wi-Fi Direct configuration (idle timeout, scan interval, allowlist).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiDirectConfig {
    pub idle_timeout: Duration,
    pub scan_interval: Duration,
    pub scan_timeout: Duration,
    pub connect_timeout: Duration,
    pub offline_miss_threshold: u32,
    pub uplink_policy: WifiUplinkPolicy,
}

impl Default for WifiDirectConfig {
    fn default() -> Self {
        Self {
            idle_timeout: DEFAULT_WIFI_IDLE_TIMEOUT,
            scan_interval: DEFAULT_WIFI_SCAN_INTERVAL,
            scan_timeout: DEFAULT_WIFI_SCAN_TIMEOUT,
            connect_timeout: DEFAULT_WIFI_CONNECT_TIMEOUT,
            offline_miss_threshold: DEFAULT_WIFI_OFFLINE_MISS_THRESHOLD,
            uplink_policy: WifiUplinkPolicy::default(),
        }
    }
}

impl WifiDirectConfig {
    /// Loads optional Wi-Fi Direct settings from `{state_dir}/config.json` (missing file returns
    /// defaults) and applies environment variable overrides (`LP_AGENT_WIFI_*`).
    pub fn load_effective(state_dir: &Path) -> Result<Self> {
        let mut cfg = Self::from_config_file(state_dir)?;
        cfg.apply_env_overrides()?;
        Ok(cfg)
    }

    /// Loads effective Wi-Fi Direct settings, falling back to defaults with a warning whenever
    /// `{state_dir}/config.json` or an environment override is corrupt/invalid.
    pub fn load_effective_or_default(state_dir: &Path) -> Self {
        let mut cfg = match Self::from_config_file(state_dir) {
            Ok(cfg) => cfg,
            Err(err) => {
                crate::agent_warn!("wifi", "读取无线直连配置失败，使用默认配置 reason={err}");
                Self::default()
            }
        };
        let mut candidate = cfg.clone();
        match candidate.apply_env_overrides() {
            Ok(()) => cfg = candidate,
            Err(err) => {
                crate::agent_warn!(
                    "wifi",
                    "解析无线直连环境变量失败，沿用有效配置 reason={err}"
                );
            }
        }
        cfg
    }

    /// Loads optional Wi-Fi Direct settings from `{state_dir}/config.json`.
    pub fn from_config_file(state_dir: &Path) -> Result<Self> {
        let path = state_dir.join(CONFIG_FILE_NAME);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("读取代理配置文件失败: {}", path.display()));
            }
        };
        let value: Value = serde_json::from_str(&text)
            .with_context(|| format!("解析代理配置文件失败: {}", path.display()))?;
        let Some(obj) = value.as_object() else {
            bail!("代理配置文件顶层必须是 JSON 对象");
        };

        let mut cfg = Self::default();
        if let Some(secs) = parse_json_u64(obj, "wifi_idle_timeout_secs")? {
            cfg.idle_timeout = validate_idle_timeout(secs)?;
        }
        if let Some(secs) = parse_json_u64(obj, "wifi_scan_interval_secs")? {
            cfg.scan_interval = validate_scan_interval(secs)?;
        }
        if let Some(raw) = obj.get("wifi_direct_interfaces") {
            let Some(arr) = raw.as_array() else {
                bail!("配置项 wifi_direct_interfaces 须为字符串数组");
            };
            let mut list = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(s) = item.as_str() else {
                    bail!("配置项 wifi_direct_interfaces 元素须为字符串");
                };
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    list.push(trimmed.to_owned());
                }
            }
            cfg.uplink_policy.allowed_interfaces = list;
        }
        Ok(cfg)
    }

    fn apply_env_overrides(&mut self) -> Result<()> {
        if let Ok(raw) = std::env::var("LP_AGENT_WIFI_IDLE_TIMEOUT_SECS")
            && !raw.trim().is_empty()
        {
            let secs: u64 = raw
                .trim()
                .parse()
                .context("环境变量 LP_AGENT_WIFI_IDLE_TIMEOUT_SECS 须为正整数")?;
            self.idle_timeout = validate_idle_timeout(secs)?;
        }
        if let Ok(raw) = std::env::var("LP_AGENT_WIFI_SCAN_INTERVAL_SECS")
            && !raw.trim().is_empty()
        {
            let secs: u64 = raw
                .trim()
                .parse()
                .context("环境变量 LP_AGENT_WIFI_SCAN_INTERVAL_SECS 须为正整数")?;
            self.scan_interval = validate_scan_interval(secs)?;
        }
        if let Ok(raw) = std::env::var("LP_AGENT_WIFI_DIRECT_INTERFACES")
            && !raw.trim().is_empty()
        {
            self.uplink_policy.allowed_interfaces = raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
        Ok(())
    }
}

fn parse_json_u64(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Option<u64>> {
    let Some(val) = obj.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(n) = val.as_u64() else {
        bail!("配置项 {key} 须为正整数");
    };
    Ok(Some(n))
}

fn validate_idle_timeout(secs: u64) -> Result<Duration> {
    if !(MIN_WIFI_IDLE_TIMEOUT_SECS..=MAX_WIFI_IDLE_TIMEOUT_SECS).contains(&secs) {
        bail!(
            "wifi_idle_timeout_secs 须在 {MIN_WIFI_IDLE_TIMEOUT_SECS} 到 {MAX_WIFI_IDLE_TIMEOUT_SECS} 秒之间"
        );
    }
    Ok(Duration::from_secs(secs))
}

fn validate_scan_interval(secs: u64) -> Result<Duration> {
    if !(MIN_WIFI_SCAN_INTERVAL_SECS..=MAX_WIFI_SCAN_INTERVAL_SECS).contains(&secs) {
        bail!(
            "wifi_scan_interval_secs 须在 {MIN_WIFI_SCAN_INTERVAL_SECS} 到 {MAX_WIFI_SCAN_INTERVAL_SECS} 秒之间"
        );
    }
    Ok(Duration::from_secs(secs))
}

/// Complete host-level assessment of Wi-Fi Direct eligibility and diagnostic status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiHostAssessment {
    pub primary_uplink: PrimaryUplinkKind,
    pub host_status: WifiDirectHostStatus,
    /// All enumerated Wi-Fi adapters with their authoritative [`WifiNicRole`] filled in.
    pub interfaces: Vec<WifiInterfaceInfo>,
    /// Sorted list of NIC IDs eligible for Wi-Fi Direct operations (`role == Eligible`).
    pub eligible_nic_ids: Vec<String>,
    /// Whether scanning is currently restricted by OS location privacy while direct connect stays usable.
    pub scan_restricted_by_location: bool,
}

impl WifiHostAssessment {
    /// Returns the number of eligible dedicated secondary Wi-Fi adapters.
    pub fn eligible_count(&self) -> usize {
        self.eligible_nic_ids.len()
    }

    /// Returns whether at least one dedicated secondary Wi-Fi adapter is available for direct connect.
    pub fn can_connect(&self) -> bool {
        !self.eligible_nic_ids.is_empty()
    }

    /// Builds the `TransportCapability` entry for `TransportKind::WifiDirect`, if any secondary NIC
    /// is eligible.
    pub fn transport_capability(
        &self,
        max_concurrent_override: Option<u32>,
    ) -> Option<TransportCapability> {
        if !matches!(
            self.host_status,
            WifiDirectHostStatus::Ready | WifiDirectHostStatus::LocationPermissionDenied
        ) {
            return None;
        }
        build_wifi_transport_capability(&self.eligible_nic_ids, max_concurrent_override)
    }
}

/// Returns `true` when `display_name` clearly belongs to a virtual/VPN/P2P virtual adapter.
pub fn is_virtual_wifi_name(display_name: &str) -> bool {
    let lower = display_name.trim().to_ascii_lowercase();
    VIRTUAL_WIFI_NAME_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

/// Returns `true` when `iface` carries the primary uplink to the platform or system default route.
///
/// When `is_agent_managed` is `true`, we still check `is_primary_uplink`, `protected_nic_ids`,
/// `protected_if_indices`, and `platform_local_ip` match only if the OS also flagged the NIC as
/// primary/protected (an identical-IP lease collision on an agent-managed secondary NIC is handled
/// separately by [`check_lease_conflict`]).
pub fn is_primary_uplink_interface(
    iface: &WifiInterfaceInfo,
    uplink_hint: &UplinkHint,
    is_agent_managed: bool,
) -> bool {
    if iface.is_primary_uplink || iface.role == WifiNicRole::UplinkProtected {
        return true;
    }
    if uplink_hint.protected_nic_ids.iter().any(|id| {
        let trimmed = id.trim();
        !trimmed.is_empty()
            && (trimmed.eq_ignore_ascii_case(&iface.nic_id)
                || trimmed.eq_ignore_ascii_case(&iface.display_name))
    }) {
        return true;
    }
    if let Some(if_index) = iface.if_index
        && uplink_hint.protected_if_indices.contains(&if_index)
    {
        return true;
    }
    if !is_agent_managed {
        if let Some(local_ip) = uplink_hint.platform_local_ip
            && !local_ip.is_unspecified()
            && !local_ip.is_loopback()
            && iface.ipv4_addrs.iter().any(|c| c.addr == local_ip)
        {
            return true;
        }
        if uplink_hint.uplink_ipv4_addrs.iter().any(|uplink_ip| {
            !uplink_ip.is_unspecified()
                && !uplink_ip.is_loopback()
                && iface.ipv4_addrs.iter().any(|c| c.addr == *uplink_ip)
        }) {
            return true;
        }
    }
    false
}

/// Classifies one enumerated 802.11 adapter under strict primary-uplink and user-Wi-Fi protection.
pub fn classify_interface(
    iface: &WifiInterfaceInfo,
    uplink_hint: &UplinkHint,
    policy: &WifiUplinkPolicy,
    managed_nic_ids: &HashSet<String>,
) -> WifiNicRole {
    if !iface.is_physical_wifi || is_virtual_wifi_name(&iface.display_name) {
        return WifiNicRole::VirtualIgnored;
    }
    let is_agent_managed = managed_nic_ids.contains(&iface.nic_id);
    if is_primary_uplink_interface(iface, uplink_hint, is_agent_managed) {
        return WifiNicRole::UplinkProtected;
    }
    if !iface.powered || iface.link_state == WifiLinkState::Unavailable {
        return WifiNicRole::PoweredOff;
    }
    if !policy.allowed_interfaces.is_empty() && !policy.matches_allowlist(iface) {
        return WifiNicRole::NotInAllowlist;
    }
    // Note: when OS location privacy blocks SSID querying, `current_ssid` can be `None` even when
    // the adapter is connected to the user's Wi-Fi; checking `link_state == Connected` (or a
    // non-link-local IPv4 while not Disconnected) protects user Wi-Fi regardless of location settings.
    let occupied_by_user = iface.role == WifiNicRole::BusyUserWifi
        || (!is_agent_managed
            && (iface.link_state == WifiLinkState::Connected
                || iface.current_ssid.is_some()
                || (iface.link_state != WifiLinkState::Disconnected
                    && iface
                        .ipv4_addrs
                        .iter()
                        .any(|c| !c.addr.is_unspecified() && !c.addr.is_link_local()))));
    if occupied_by_user && !policy.matches_allowlist(iface) {
        return WifiNicRole::BusyUserWifi;
    }
    WifiNicRole::Eligible
}

fn platform_connection_uses_wifi(
    interfaces: &[WifiInterfaceInfo],
    uplink_hint: &UplinkHint,
) -> bool {
    interfaces.iter().any(|iface| {
        if !iface.is_physical_wifi || is_virtual_wifi_name(&iface.display_name) {
            return false;
        }
        if let Some(local_ip) = uplink_hint.platform_local_ip
            && !local_ip.is_unspecified()
            && !local_ip.is_loopback()
            && iface.ipv4_addrs.iter().any(|c| c.addr == local_ip)
        {
            return true;
        }
        uplink_hint.protected_nic_ids.iter().any(|id| {
            let trimmed = id.trim();
            !trimmed.is_empty()
                && (trimmed.eq_ignore_ascii_case(&iface.nic_id)
                    || trimmed.eq_ignore_ascii_case(&iface.display_name))
        })
    })
}

/// Evaluates all enumerated Wi-Fi interfaces and derives the host-level [`WifiDirectHostStatus`].
///
/// Enforces the LAN + WLAN gate on top of existing primary-uplink NIC protection:
/// - `PrimaryUplinkKind::Wireless` disables Wi-Fi Direct completely (`WirelessUplinkDisabled`),
///   regardless of how many Wi-Fi adapters are present or configured in `allowed_interfaces`.
/// - `PrimaryUplinkKind::Unknown` fails closed (`UplinkUnknown`).
/// - `PrimaryUplinkKind::Wired` opens Wi-Fi Direct on eligible secondary Wi-Fi NICs while keeping
///   all primary-uplink and user-Wi-Fi protections in force.
pub fn assess_interfaces(
    backend_supported: bool,
    primary_uplink: PrimaryUplinkKind,
    interfaces: Vec<WifiInterfaceInfo>,
    uplink_hint: &UplinkHint,
    policy: &WifiUplinkPolicy,
    managed_nic_ids: &HashSet<String>,
    scan_restricted_by_location: bool,
) -> WifiHostAssessment {
    if !backend_supported {
        return WifiHostAssessment {
            primary_uplink: PrimaryUplinkKind::Unknown,
            host_status: WifiDirectHostStatus::Unsupported,
            interfaces: Vec::new(),
            eligible_nic_ids: Vec::new(),
            scan_restricted_by_location: false,
        };
    }

    let mut classified = Vec::with_capacity(interfaces.len());
    let mut eligible_nic_ids = Vec::new();
    let mut has_user_busy = false;

    for mut iface in interfaces {
        let role = classify_interface(&iface, uplink_hint, policy, managed_nic_ids);
        iface.role = role;
        match role {
            WifiNicRole::Eligible => eligible_nic_ids.push(iface.nic_id.clone()),
            WifiNicRole::BusyUserWifi => has_user_busy = true,
            _ => {}
        }
        classified.push(iface);
    }

    let effective_uplink = if primary_uplink == PrimaryUplinkKind::Wired
        && platform_connection_uses_wifi(&classified, uplink_hint)
    {
        PrimaryUplinkKind::Wireless
    } else {
        primary_uplink
    };

    let host_status = match effective_uplink {
        PrimaryUplinkKind::Wireless => {
            eligible_nic_ids.clear();
            WifiDirectHostStatus::WirelessUplinkDisabled
        }
        PrimaryUplinkKind::Unknown => {
            eligible_nic_ids.clear();
            WifiDirectHostStatus::UplinkUnknown
        }
        PrimaryUplinkKind::Wired => {
            eligible_nic_ids.sort();
            eligible_nic_ids.dedup();
            if !eligible_nic_ids.is_empty() {
                if scan_restricted_by_location {
                    WifiDirectHostStatus::LocationPermissionDenied
                } else {
                    WifiDirectHostStatus::Ready
                }
            } else if has_user_busy {
                WifiDirectHostStatus::UserWifiBusy
            } else {
                WifiDirectHostStatus::NoDedicatedNic
            }
        }
    };

    WifiHostAssessment {
        primary_uplink: effective_uplink,
        host_status,
        interfaces: classified,
        eligible_nic_ids,
        scan_restricted_by_location: effective_uplink == PrimaryUplinkKind::Wired
            && scan_restricted_by_location,
    }
}

/// Outcome of comparing a secondary Wi-Fi lease against the primary uplink IPv4 addresses/subnets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubnetConflictCheck {
    /// Secondary NIC lease does not overlap any primary uplink subnet.
    Clear,
    /// Secondary NIC subnet overlaps the primary uplink subnet, but local IPv4 addresses differ;
    /// proceed using strict interface-bound sockets (`IP_UNICAST_IF` / `SO_BINDTODEVICE`).
    OverlappingSubnetWarning,
    /// Secondary NIC received the exact same non-loopback IPv4 address as the primary uplink;
    /// abort immediately to prevent routing/ARP ambiguity on the primary uplink.
    ExactLocalIpConflict,
}

/// Checks whether a newly acquired secondary Wi-Fi lease conflicts with the primary uplink.
pub fn check_lease_conflict(lease: &WifiLease, uplink_hint: &UplinkHint) -> SubnetConflictCheck {
    if lease.local_ip.is_unspecified() || lease.local_ip.is_loopback() {
        return SubnetConflictCheck::Clear;
    }

    if uplink_hint
        .platform_local_ip
        .is_some_and(|ip| !ip.is_loopback() && ip == lease.local_ip)
        || uplink_hint
            .uplink_ipv4_addrs
            .iter()
            .any(|ip| !ip.is_loopback() && *ip == lease.local_ip)
        || uplink_hint
            .uplink_ipv4_subnets
            .iter()
            .any(|cidr| !cidr.addr.is_loopback() && cidr.addr == lease.local_ip)
    {
        return SubnetConflictCheck::ExactLocalIpConflict;
    }

    let lease_cidr = lease.local_cidr();
    let overlaps_subnet = uplink_hint
        .uplink_ipv4_subnets
        .iter()
        .any(|cidr| !cidr.addr.is_loopback() && cidr.overlaps(lease_cidr))
        || uplink_hint
            .platform_local_ip
            .is_some_and(|ip| !ip.is_loopback() && lease_cidr.contains(ip))
        || uplink_hint
            .uplink_ipv4_addrs
            .iter()
            .any(|ip| !ip.is_loopback() && lease_cidr.contains(*ip));

    if overlaps_subnet {
        SubnetConflictCheck::OverlappingSubnetWarning
    } else {
        SubnetConflictCheck::Clear
    }
}

/// Formats the canonical `agent-ws/v1` `adapter_id` (`"wifi:<nic_id>"`) for one Wi-Fi adapter.
pub fn format_wifi_adapter_id(nic_id: &str) -> String {
    if nic_id.starts_with(WIFI_ADAPTER_ID_PREFIX) {
        nic_id.to_owned()
    } else {
        format!("{WIFI_ADAPTER_ID_PREFIX}{nic_id}")
    }
}

/// Strips the `"wifi:"` prefix from a canonical Wi-Fi `adapter_id` when present.
pub fn strip_wifi_adapter_prefix(adapter_or_nic_id: &str) -> &str {
    adapter_or_nic_id
        .strip_prefix(WIFI_ADAPTER_ID_PREFIX)
        .unwrap_or(adapter_or_nic_id)
}

/// Builds the [`TransportCapability`] declaration for `TransportKind::WifiDirect` from the set of
/// eligible secondary Wi-Fi adapters (1 concurrent slot per eligible NIC).
pub fn build_wifi_transport_capability(
    eligible_nic_ids: &[String],
    max_concurrent_override: Option<u32>,
) -> Option<TransportCapability> {
    if eligible_nic_ids.is_empty() {
        return None;
    }
    let mut unique: Vec<&str> = eligible_nic_ids.iter().map(String::as_str).collect();
    unique.sort_unstable();
    unique.dedup();

    let adapters: Vec<AdapterCapability> = unique
        .iter()
        .map(|nic| AdapterCapability {
            adapter_id: format_wifi_adapter_id(nic),
            max_concurrent: Some(1),
        })
        .collect();
    let natural_max = adapters.len() as u32;
    let effective_max = match max_concurrent_override {
        Some(cap) if cap > 0 => Some(cap.min(natural_max)),
        _ => Some(natural_max),
    };
    Some(TransportCapability {
        transport: TransportKind::WifiDirect,
        max_concurrent: effective_max,
        adapters,
    })
}

/// Returns the `ReportedDevice.adapter_id` to attach to a discovered Wi-Fi Direct device:
/// - When exactly 1 eligible NIC exists, pins to `Some("wifi:<nic_id>")` so platform & agent
///   concurrency limits match 1-to-1.
/// - When 2+ eligible NICs exist and the device is not currently bound to a specific NIC, returns
///   `None` so the pool can dynamically schedule across any free NIC.
pub fn reported_adapter_id_for_device(
    eligible_nic_ids: &[String],
    connected_nic_id: Option<&str>,
) -> Option<String> {
    if let Some(nic) = connected_nic_id {
        return Some(format_wifi_adapter_id(nic));
    }
    if eligible_nic_ids.len() == 1 {
        return Some(format_wifi_adapter_id(&eligible_nic_ids[0]));
    }
    None
}

/// Builds an [`UplinkHint`] from all resolved platform server peer addresses (preserving both
/// IPv4 and IPv6 families plus IPv6 `scope_id`).
///
/// When multiple addresses resolve, every address is recorded in `platform_peer_addrs` so the OS
/// backend validates the live outbound route for every candidate peer (all must prove physical
/// wired Ethernet). When a single non-loopback peer resolves, an unconnected UDP `connect()` (no
/// packets transmitted) also records the matching-family local socket address as an extra hint.
pub fn derive_uplink_hint_for_resolved_addrs(addrs: Vec<SocketAddr>) -> UplinkHint {
    let mut unique_peers: Vec<SocketAddr> = Vec::new();
    for addr in addrs.into_iter().map(crate::wifi::normalize_socket_addr) {
        if !unique_peers.contains(&addr) {
            unique_peers.push(addr);
        }
    }
    if unique_peers.is_empty() {
        return UplinkHint {
            peer_state: crate::wifi::PlatformPeerState::Unknown,
            ..UplinkHint::default()
        };
    }

    let all_local = unique_peers
        .iter()
        .all(|sa| crate::wifi::is_local_or_loopback_ip(sa.ip()));
    let mut hint = UplinkHint {
        peer_state: if all_local {
            crate::wifi::PlatformPeerState::LocalHost
        } else {
            crate::wifi::PlatformPeerState::Resolved
        },
        platform_peer_addrs: unique_peers.clone(),
        ..UplinkHint::default()
    };
    if unique_peers.len() == 1 {
        let peer = unique_peers[0];
        if let SocketAddr::V4(v4) = peer {
            hint.platform_peer_ip = Some(*v4.ip());
        }
        if !crate::wifi::is_local_or_loopback_ip(peer.ip()) {
            let bind_addr = if peer.is_ipv4() {
                "0.0.0.0:0"
            } else {
                "[::]:0"
            };
            if let Ok(local_raw) = UdpSocket::bind(bind_addr).and_then(|sock| {
                sock.connect(peer)?;
                sock.local_addr()
            }) {
                let local = crate::wifi::normalize_socket_addr(local_raw);
                if !crate::wifi::is_local_or_loopback_ip(local.ip()) {
                    hint.platform_local_addr = Some(local);
                    match local.ip() {
                        IpAddr::V4(v4) => {
                            hint.platform_local_ip = Some(v4);
                            hint.uplink_ipv4_addrs.push(v4);
                        }
                        IpAddr::V6(v6) => {
                            hint.uplink_ipv6_addrs.push(v6);
                        }
                    }
                }
            }
        }
    }
    hint
}

/// Resolves all IPv4 and IPv6 addresses for `server_url` and builds an [`UplinkHint`] for pre-WS
/// setup and startup checks without dropping IPv6 addresses or multiple DNS records.
pub fn derive_uplink_hint_for_server(server_url: &str) -> UplinkHint {
    let Ok(url) = crate::client::transport::parse_server_url_syntax(server_url) else {
        return UplinkHint::default();
    };
    let Some(host) = url.host_str() else {
        return UplinkHint::default();
    };
    let port = url.port_or_known_default().unwrap_or(443);
    // Strip brackets around IPv6 literals returned by `url::Url::host_str()` (e.g. "[::1]" or
    // "[fe80::1%252]" if present) before resolving.
    let bare_host = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    let Ok(addrs) = (bare_host, port).to_socket_addrs() else {
        return UplinkHint::default();
    };
    derive_uplink_hint_for_resolved_addrs(addrs.collect())
}

/// Derives the authoritative [`UplinkHint`] from an optional platform server URL.
///
/// Missing, empty, unparseable, or unresolvable URLs ALWAYS fail closed to
/// [`crate::wifi::PlatformPeerState::Unknown`] (never fabricating `LocalHost`).
pub fn derive_uplink_hint_for_optional_server(server_url: Option<&str>) -> UplinkHint {
    match server_url.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => derive_uplink_hint_for_server(url),
        None => UplinkHint::default(),
    }
}

/// Derives the authoritative [`UplinkHint`] from persisted pairing credentials inside `state_dir`.
///
/// Shared by daemon/service recovery and `lp-agent wifi-diag` so missing or unreadable
/// `credentials.json` ALWAYS yields [`crate::wifi::PlatformPeerState::Unknown`].
pub fn derive_uplink_hint_from_state_dir(state_dir: &std::path::Path) -> UplinkHint {
    match crate::state::StateStore::new(state_dir).load_credentials() {
        Ok(Some(creds)) => derive_uplink_hint_for_optional_server(Some(&creds.server_url)),
        Ok(None) | Err(_) => UplinkHint::default(),
    }
}

/// Applies live WebSocket local/peer socket addresses (preserving IPv6 + `scope_id`) to `hint`,
/// removing stale WS-added addresses from a previous session while preserving static hints.
pub fn apply_ws_uplink_addrs(
    hint: &mut UplinkHint,
    last_ws_added_v4: &mut Option<std::net::Ipv4Addr>,
    last_ws_added_v6: &mut Option<std::net::Ipv6Addr>,
    last_ws_local_set: &mut bool,
    platform_local_addr: Option<SocketAddr>,
    platform_peer_addr: Option<SocketAddr>,
) {
    let local = platform_local_addr.map(crate::wifi::normalize_socket_addr);
    let peer = platform_peer_addr.map(crate::wifi::normalize_socket_addr);
    if let Some(prev) = last_ws_added_v4.take() {
        hint.uplink_ipv4_addrs.retain(|&ip| ip != prev);
    }
    if let Some(prev) = last_ws_added_v6.take() {
        hint.uplink_ipv6_addrs.retain(|&ip| ip != prev);
    }
    let had_ws_local = *last_ws_local_set;
    if let Some(local_sa) = local {
        hint.platform_local_addr = Some(local_sa);
        *last_ws_local_set = true;
        match local_sa.ip() {
            IpAddr::V4(v4) => {
                hint.platform_local_ip = Some(v4);
                if !v4.is_unspecified()
                    && !v4.is_loopback()
                    && !hint.uplink_ipv4_addrs.contains(&v4)
                {
                    hint.uplink_ipv4_addrs.push(v4);
                    *last_ws_added_v4 = Some(v4);
                }
            }
            IpAddr::V6(v6) => {
                hint.platform_local_ip = None;
                if !crate::wifi::is_local_or_loopback_ip(IpAddr::V6(v6))
                    && !hint.uplink_ipv6_addrs.contains(&v6)
                {
                    hint.uplink_ipv6_addrs.push(v6);
                    *last_ws_added_v6 = Some(v6);
                }
            }
        }
    } else if had_ws_local {
        hint.platform_local_addr = None;
        hint.platform_local_ip = None;
        *last_ws_local_set = false;
    }
    if let Some(peer_sa) = peer {
        hint.peer_state = if crate::wifi::is_local_or_loopback_ip(peer_sa.ip()) {
            crate::wifi::PlatformPeerState::LocalHost
        } else {
            crate::wifi::PlatformPeerState::Resolved
        };
        hint.platform_peer_addrs = vec![peer_sa];
        hint.platform_peer_ip = match peer_sa.ip() {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        };
    } else if had_ws_local {
        hint.peer_state = crate::wifi::PlatformPeerState::Unknown;
        hint.platform_peer_addrs.clear();
        hint.platform_peer_ip = None;
    }
}

#[cfg(test)]
#[path = "uplink_tests.rs"]
mod tests;
