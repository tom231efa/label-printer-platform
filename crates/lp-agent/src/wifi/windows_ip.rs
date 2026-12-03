//! Windows secondary-NIC route/DNS isolation snapshots (`{state_dir}/wifi_nic_restore.json`),
//! crash-recovery planning, primary-uplink detection, and route/DNS pollution auditing.
//!
//! Pure data models, atomic persistence, planning, and classification live here so they are
//! unit-tested on all host OSes; Win32 `iphlpapi` FFI calls live in `windows_ip_native.rs`.

use crate::wifi::{
    Ipv4Cidr, UplinkHint, WifiInterfaceInfo, WifiLinkState, WifiNicRole,
    uplink::{is_virtual_wifi_name, strip_wifi_adapter_prefix},
    windows_profile::{WLAN_STATE_NOT_READY, map_wlan_interface_state, normalize_guid_str},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
};

/// High interface metric applied to the isolated secondary Wi-Fi adapter while connected to a
/// printer SoftAP so OS routing and DNS client ordering always prefer the primary uplink.
pub const ISOLATED_INTERFACE_METRIC: u32 = 9999;

/// IEEE 802.11 interface type (`IF_TYPE_IEEE80211 = 71`).
pub const IF_TYPE_IEEE80211_CONST: u32 = 71;

/// Machine-level Windows Location consent status read from the OS consent store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationConsentState {
    Allowed,
    Denied,
    Unknown(String),
}

#[path = "windows_restore_store.rs"]
mod restore_store;
pub use restore_store::{
    RestoreAction, WIFI_NIC_RESTORE_CORRUPT_INFIX, WIFI_NIC_RESTORE_FILE,
    WIFI_NIC_RESTORE_LOCK_FILE, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
    WindowsNicRestoreEntry, WindowsNicRestoreFile, WindowsNicRestoreStore,
    WindowsRestoreEntryState, WindowsRestoreInspection, WindowsRestoreLoadOutcome,
    build_restore_plan, build_restore_plan_excluding_in_use, isolated_dns_target,
    isolated_ip_interface_target,
};

/// Normalizes a Windows adapter identifier into a canonical lookup key.
pub fn canonical_nic_key(nic_id: &str) -> String {
    let stripped = strip_wifi_adapter_prefix(nic_id.trim()).trim();
    normalize_guid_str(stripped).unwrap_or_else(|| stripped.to_ascii_uppercase())
}

/// Outcome of querying `GetBestRoute2` for one resolved platform peer socket address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowsPeerRouteProbe {
    /// Peer is loopback (`127.0.0.0/8`, `::1`), unspecified, or routed with `MIB_IPFORWARD_ROW2.Loopback == true`.
    LocalHost,
    /// Peer routes out a concrete Windows interface index.
    Interface(u32),
    /// Route query failed or produced no valid outbound interface (fail closed -> `Unknown`).
    Unresolved,
}

/// Normalized adapter IP/DNS/NDIS hardware snapshot produced from `GetAdaptersAddresses` +
/// `GetIfEntry2`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterIpSnapshot {
    pub nic_id: String,
    pub friendly_name: String,
    pub description: String,
    pub if_index: u32,
    #[serde(default)]
    pub ipv6_if_index: u32,
    pub if_type: u32,
    pub oper_up: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_address: Option<String>,
    #[serde(default)]
    pub ipv4_addrs: Vec<Ipv4CidrSerde>,
    #[serde(default)]
    pub ipv6_addrs: Vec<Ipv6Addr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dhcp_server_ip: Option<Ipv4Addr>,
    #[serde(default)]
    pub gateway_ips: Vec<Ipv4Addr>,
    #[serde(default)]
    pub dns_servers_v4: Vec<Ipv4Addr>,
    pub ipv4_metric: u32,
    #[serde(default)]
    pub ipv6_metric: u32,
    /// `MIB_IF_ROW2.PhysicalMediumType` from `GetIfEntry2` (`14` = `NdisPhysicalMedium802_3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical_medium: Option<i32>,
    /// `MIB_IF_ROW2.MediaType` from `GetIfEntry2` (`0` = `NdisMedium802_3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<i32>,
    /// `MIB_IF_ROW2.InterfaceAndOperStatusFlags.HardwareInterface` (bit 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_interface: Option<bool>,
    /// `MIB_IF_ROW2.InterfaceAndOperStatusFlags.FilterInterface` (bit 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter_interface: Option<bool>,
    /// `MIB_IF_ROW2.InterfaceAndOperStatusFlags.ConnectorPresent` (bit 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector_present: Option<bool>,
    /// `MIB_IF_ROW2.TunnelType` (`0` = `TUNNEL_TYPE_NONE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel_type: Option<i32>,
    /// `MIB_IF_ROW2.AccessType` (`2` = `NET_IF_ACCESS_BROADCAST`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_type: Option<i32>,
    /// `MIB_IF_ROW2.MediaConnectState == MediaConnectStateConnected`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_connected: Option<bool>,
}

impl AdapterIpSnapshot {
    /// Populates `GetIfEntry2` physical wired Ethernet proof fields for unit tests.
    #[cfg(test)]
    pub fn with_physical_wired_proof(mut self) -> Self {
        self.if_type = uplink_kind::IF_TYPE_ETHERNET_CSMACD;
        self.physical_medium = Some(uplink_kind::NDIS_PHYSICAL_MEDIUM_802_3);
        self.media_type = Some(uplink_kind::NDIS_MEDIUM_802_3);
        self.hardware_interface = Some(true);
        self.filter_interface = Some(false);
        self.connector_present = Some(true);
        self.tunnel_type = Some(uplink_kind::TUNNEL_TYPE_NONE_CONST);
        self.access_type = Some(uplink_kind::NET_IF_ACCESS_BROADCAST_CONST);
        self.media_connected = Some(self.oper_up);
        self
    }
}

/// Serializable CIDR wrapper mirroring [`Ipv4Cidr`] for diagnostics output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ipv4CidrSerde {
    pub addr: Ipv4Addr,
    pub prefix_len: u8,
}

impl From<Ipv4Cidr> for Ipv4CidrSerde {
    fn from(c: Ipv4Cidr) -> Self {
        Self {
            addr: c.addr,
            prefix_len: c.prefix_len,
        }
    }
}

impl From<Ipv4CidrSerde> for Ipv4Cidr {
    fn from(c: Ipv4CidrSerde) -> Self {
        Ipv4Cidr::new(c.addr, c.prefix_len)
    }
}

/// One IPv4 `0.0.0.0/0` default route observed from `GetIpForwardTable2(AF_INET)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultRouteEntry {
    pub if_index: u32,
    pub next_hop: Ipv4Addr,
    pub route_metric: u32,
    pub interface_metric: u32,
}

impl DefaultRouteEntry {
    /// Effective Windows route priority metric (`route_metric + interface_metric`; lower wins).
    pub const fn effective_metric(&self) -> u64 {
        (self.route_metric as u64).saturating_add(self.interface_metric as u64)
    }
}

/// One IPv6 `::/0` default route observed from `GetIpForwardTable2(AF_INET6)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefaultRouteV6Entry {
    pub if_index: u32,
    pub next_hop: Ipv6Addr,
    pub route_metric: u32,
    pub interface_metric: u32,
}

impl DefaultRouteV6Entry {
    /// Effective Windows route priority metric (`route_metric + interface_metric`; lower wins).
    pub const fn effective_metric(&self) -> u64 {
        (self.route_metric as u64).saturating_add(self.interface_metric as u64)
    }
}

pub(crate) fn lowest_metric_default_v6_if_set(routes: &[DefaultRouteV6Entry]) -> BTreeSet<u32> {
    let Some(min_metric) = routes
        .iter()
        .filter(|r| r.if_index != 0)
        .map(DefaultRouteV6Entry::effective_metric)
        .min()
    else {
        return BTreeSet::new();
    };
    routes
        .iter()
        .filter(|r| r.if_index != 0 && r.effective_metric() == min_metric)
        .map(|r| r.if_index)
        .collect()
}

/// Computes the complete set of protected primary-uplink interface indices (IPv4 and IPv6).
///
/// Combines:
/// 1. Explicit `uplink_hint.protected_if_indices` and `GetBestInterfaceEx(platform_peer_ip)`
/// 2. Adapters matching `uplink_hint.protected_nic_ids`
/// 3. Adapters owning `uplink_hint.platform_local_ip` or `uplink_hint.uplink_ipv4_addrs`
/// 4. Every adapter holding the lowest-effective-metric IPv4 `0.0.0.0/0` default route
/// 5. Every adapter holding the lowest-effective-metric IPv6 `::/0` default route
pub fn compute_protected_if_indices_with_v6(
    uplink_hint: &UplinkHint,
    best_platform_if_index: Option<u32>,
    default_routes: &[DefaultRouteEntry],
    default_routes_v6: &[DefaultRouteV6Entry],
    adapters: &[AdapterIpSnapshot],
) -> HashSet<u32> {
    let mut protected = HashSet::new();
    for &idx in &uplink_hint.protected_if_indices {
        if idx != 0 {
            protected.insert(idx);
        }
    }
    if let Some(best) = best_platform_if_index
        && best != 0
    {
        protected.insert(best);
    }

    if let Some(SocketAddr::V6(v6)) = uplink_hint.effective_local_addr()
        && v6.scope_id() != 0
    {
        protected.insert(v6.scope_id());
    }

    let hint_ids: Vec<String> = uplink_hint
        .protected_nic_ids
        .iter()
        .map(|s| canonical_nic_key(s))
        .filter(|s| !s.is_empty())
        .collect();

    for adapter in adapters {
        let adapter_key = canonical_nic_key(&adapter.nic_id);
        let matches_id = hint_ids.iter().any(|h| {
            h.eq_ignore_ascii_case(&adapter_key)
                || h.eq_ignore_ascii_case(&adapter.friendly_name)
                || h.eq_ignore_ascii_case(&adapter.description)
        });
        let matches_local_ip = uplink_hint.platform_local_ip.is_some_and(|ip| {
            !ip.is_unspecified()
                && !ip.is_loopback()
                && adapter.ipv4_addrs.iter().any(|c| c.addr == ip)
        });
        let matches_local_v6 = uplink_hint
            .effective_local_addr()
            .is_some_and(|sa| match sa.ip() {
                IpAddr::V6(v6) => {
                    !crate::wifi::is_local_or_loopback_ip(IpAddr::V6(v6))
                        && adapter.ipv6_addrs.contains(&v6)
                }
                IpAddr::V4(_) => false,
            });
        let matches_uplink_ip = uplink_hint.uplink_ipv4_addrs.iter().any(|ip| {
            !ip.is_unspecified()
                && !ip.is_loopback()
                && adapter.ipv4_addrs.iter().any(|c| c.addr == *ip)
        });
        let matches_uplink_v6 = uplink_hint.uplink_ipv6_addrs.iter().any(|ip| {
            !crate::wifi::is_local_or_loopback_ip(IpAddr::V6(*ip))
                && adapter.ipv6_addrs.contains(ip)
        });
        if matches_id
            || matches_local_ip
            || matches_local_v6
            || matches_uplink_ip
            || matches_uplink_v6
        {
            if adapter.if_index != 0 {
                protected.insert(adapter.if_index);
            }
            if adapter.ipv6_if_index != 0 {
                protected.insert(adapter.ipv6_if_index);
            }
        }
    }

    for idx in audit::lowest_metric_default_if_set(default_routes) {
        protected.insert(idx);
    }
    for idx in lowest_metric_default_v6_if_set(default_routes_v6) {
        protected.insert(idx);
    }

    // Propagate protection across IPv4 and IPv6 indices belonging to the same physical adapter.
    for adapter in adapters {
        let v4_protected = adapter.if_index != 0 && protected.contains(&adapter.if_index);
        let v6_protected = adapter.ipv6_if_index != 0 && protected.contains(&adapter.ipv6_if_index);
        if v4_protected && adapter.ipv6_if_index != 0 {
            protected.insert(adapter.ipv6_if_index);
        }
        if v6_protected && adapter.if_index != 0 {
            protected.insert(adapter.if_index);
        }
    }

    protected
}

/// Computes the protected primary-uplink IPv4 `if_index` set without IPv6 default routes.
/// Prefer [`compute_protected_if_indices_with_v6`] whenever IPv6 route queries are available.
pub fn compute_protected_if_indices(
    uplink_hint: &UplinkHint,
    best_platform_if_index: Option<u32>,
    default_routes: &[DefaultRouteEntry],
    adapters: &[AdapterIpSnapshot],
) -> HashSet<u32> {
    compute_protected_if_indices_with_v6(
        uplink_hint,
        best_platform_if_index,
        default_routes,
        &[],
        adapters,
    )
}

/// Selects the best usable DHCP-assigned IPv4 address from an adapter's unicast list, skipping
/// unspecified (`0.0.0.0`), loopback (`127.0.0.0/8`), and APIPA link-local (`169.254.0.0/16`).
pub fn select_best_dhcp_ipv4(addrs: &[Ipv4CidrSerde]) -> Option<Ipv4Cidr> {
    addrs
        .iter()
        .find(|c| !c.addr.is_unspecified() && !c.addr.is_loopback() && !c.addr.is_link_local())
        .copied()
        .map(Into::into)
}

/// Merges one `WlanEnumInterfaces` record with its matching `GetAdaptersAddresses` IP snapshot
/// and primary-uplink protection set into a [`WifiInterfaceInfo`].
pub fn merge_wlan_and_ip_interface(
    nic_id: String,
    wlan_description: String,
    wlan_state: i32,
    radio_powered: bool,
    adapter_ip: Option<&AdapterIpSnapshot>,
    protected_if_indices: &HashSet<u32>,
    managed_ssid: Option<String>,
) -> WifiInterfaceInfo {
    let canonical_id = canonical_nic_key(&nic_id);
    let is_physical_wifi = !is_virtual_wifi_name(&wlan_description)
        && adapter_ip.is_none_or(|a| {
            a.if_type == IF_TYPE_IEEE80211_CONST
                && !is_virtual_wifi_name(&a.description)
                && !is_virtual_wifi_name(&a.friendly_name)
        });
    let if_index = adapter_ip.map(|a| a.if_index).filter(|&i| i != 0);
    let is_primary_uplink = if_index.is_some_and(|idx| protected_if_indices.contains(&idx));
    let link_state = map_wlan_interface_state(wlan_state);
    let powered = radio_powered && wlan_state != WLAN_STATE_NOT_READY;
    let ipv4_addrs: Vec<Ipv4Cidr> = adapter_ip
        .map(|a| a.ipv4_addrs.iter().copied().map(Into::into).collect())
        .unwrap_or_default();
    let mac_address = adapter_ip.and_then(|a| a.mac_address.clone());
    let display_name = match adapter_ip {
        Some(a) if !a.friendly_name.trim().is_empty() && !wlan_description.trim().is_empty() => {
            format!("{} ({})", a.friendly_name.trim(), wlan_description.trim())
        }
        Some(a) if !a.friendly_name.trim().is_empty() => a.friendly_name.trim().to_owned(),
        _ => wlan_description,
    };
    let current_ssid = if link_state == WifiLinkState::Connected {
        managed_ssid
    } else {
        None
    };

    let role = if !is_physical_wifi {
        WifiNicRole::VirtualIgnored
    } else if is_primary_uplink {
        WifiNicRole::UplinkProtected
    } else if !powered || link_state == WifiLinkState::Unavailable {
        WifiNicRole::PoweredOff
    } else {
        WifiNicRole::Eligible
    };

    WifiInterfaceInfo {
        nic_id: canonical_id,
        display_name,
        if_index,
        mac_address,
        is_physical_wifi,
        powered,
        is_primary_uplink,
        link_state,
        current_ssid,
        ipv4_addrs,
        role,
    }
}

/// Enriches an [`UplinkHint`] with the protected interface indices, IPv4 addresses, and subnets
/// observed on live primary-uplink adapters so post-DHCP subnet/IP conflict checks work even in
/// standalone CLI diagnostics where the caller did not pre-populate `uplink_hint`.
pub fn enrich_uplink_hint_from_adapters(
    base: &UplinkHint,
    protected_ifs: &HashSet<u32>,
    adapters: &[AdapterIpSnapshot],
) -> UplinkHint {
    let mut hint = base.clone();
    let mut sorted_ifs: Vec<u32> = protected_ifs.iter().copied().filter(|&i| i != 0).collect();
    sorted_ifs.sort_unstable();
    for idx in sorted_ifs {
        if !hint.protected_if_indices.contains(&idx) {
            hint.protected_if_indices.push(idx);
        }
    }
    for adapter in adapters {
        let is_protected = (adapter.if_index != 0 && protected_ifs.contains(&adapter.if_index))
            || (adapter.ipv6_if_index != 0 && protected_ifs.contains(&adapter.ipv6_if_index));
        if !is_protected {
            continue;
        }
        let key = canonical_nic_key(&adapter.nic_id);
        if !key.is_empty()
            && !hint
                .protected_nic_ids
                .iter()
                .any(|id| canonical_nic_key(id).eq_ignore_ascii_case(&key))
        {
            hint.protected_nic_ids.push(key);
        }
        for cidr in &adapter.ipv4_addrs {
            if cidr.addr.is_unspecified() || cidr.addr.is_loopback() {
                continue;
            }
            if !hint.uplink_ipv4_addrs.contains(&cidr.addr) {
                hint.uplink_ipv4_addrs.push(cidr.addr);
            }
            let c: Ipv4Cidr = (*cidr).into();
            if !hint.uplink_ipv4_subnets.contains(&c) {
                hint.uplink_ipv4_subnets.push(c);
            }
        }
    }
    hint
}

#[path = "windows_audit.rs"]
mod audit;
pub use audit::{HostNetAuditPoint, RouteDnsAuditVerdict, evaluate_route_dns_audit};

#[path = "windows_guard.rs"]
pub mod guard;

#[path = "windows_uplink.rs"]
pub mod uplink_kind;

#[cfg(test)]
#[path = "windows_ip_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "windows_r4_tests.rs"]
mod r4_tests;
