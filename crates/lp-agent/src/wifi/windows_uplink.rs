//! Cross-platform Windows primary-uplink medium classification (`Wired` / `Wireless` / `Unknown`).
//!
//! Kept free of Win32 FFI calls so every Windows classification rule is deterministically
//! unit-tested on both Linux and Windows hosts.

use crate::wifi::{
    PlatformPeerState, PrimaryUplinkKind, is_local_or_loopback_ip, normalize_socket_addr,
    uplink::is_virtual_wifi_name,
    windows_ip::{
        AdapterIpSnapshot, IF_TYPE_IEEE80211_CONST, WindowsPeerRouteProbe,
        audit::lowest_metric_default_if_set, canonical_nic_key, guard::UplinkProtectionSnapshot,
        lowest_metric_default_v6_if_set,
    },
};
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
};

/// IANA interface types (`MIB_IF_ROW2.Type` / `IP_ADAPTER_ADDRESSES.IfType`) for wired Ethernet.
pub const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
pub const IF_TYPE_ISO88023_CSMACD: u32 = 7;
pub const IF_TYPE_ETHERNET_3MBIT: u32 = 26;
pub const IF_TYPE_FASTETHER: u32 = 62;
pub const IF_TYPE_FASTETHER_FX: u32 = 69;
pub const IF_TYPE_GIGABITETHERNET: u32 = 117;

/// IANA interface types for cellular WWAN wireless links.
pub const IF_TYPE_WWANPP: u32 = 243;
pub const IF_TYPE_WWANPP2: u32 = 244;

// Exact Win32 NDIS physical-medium / medium / tunnel / access constants (verified at compile time
// against `windows-sys` on Windows builds).
pub const NDIS_PHYSICAL_MEDIUM_WIRELESS_LAN: i32 = 1;
pub const NDIS_PHYSICAL_MEDIUM_WIRELESS_WAN: i32 = 8;
pub const NDIS_PHYSICAL_MEDIUM_NATIVE_802_11: i32 = 9;
pub const NDIS_PHYSICAL_MEDIUM_BLUETOOTH: i32 = 10;
pub const NDIS_PHYSICAL_MEDIUM_WIMAX: i32 = 12;
pub const NDIS_PHYSICAL_MEDIUM_UWB: i32 = 13;
pub const NDIS_PHYSICAL_MEDIUM_802_3: i32 = 14;
pub const NDIS_PHYSICAL_MEDIUM_IRDA: i32 = 16;
pub const NDIS_PHYSICAL_MEDIUM_NATIVE_802_15_4: i32 = 20;

pub const NDIS_MEDIUM_802_3: i32 = 0;
pub const TUNNEL_TYPE_NONE_CONST: i32 = 0;
pub const NET_IF_ACCESS_BROADCAST_CONST: i32 = 2;

#[cfg(windows)]
const _: () = {
    use windows_sys::Win32::NetworkManagement::Ndis;
    assert!(NDIS_PHYSICAL_MEDIUM_WIRELESS_LAN == Ndis::NdisPhysicalMediumWirelessLan);
    assert!(NDIS_PHYSICAL_MEDIUM_WIRELESS_WAN == Ndis::NdisPhysicalMediumWirelessWan);
    assert!(NDIS_PHYSICAL_MEDIUM_NATIVE_802_11 == Ndis::NdisPhysicalMediumNative802_11);
    assert!(NDIS_PHYSICAL_MEDIUM_BLUETOOTH == Ndis::NdisPhysicalMediumBluetooth);
    assert!(NDIS_PHYSICAL_MEDIUM_WIMAX == Ndis::NdisPhysicalMediumWiMax);
    assert!(NDIS_PHYSICAL_MEDIUM_UWB == Ndis::NdisPhysicalMediumUWB);
    assert!(NDIS_PHYSICAL_MEDIUM_802_3 == Ndis::NdisPhysicalMedium802_3);
    assert!(NDIS_PHYSICAL_MEDIUM_IRDA == Ndis::NdisPhysicalMediumIrda);
    assert!(NDIS_PHYSICAL_MEDIUM_NATIVE_802_15_4 == Ndis::NdisPhysicalMediumNative802_15_4);
    assert!(NDIS_MEDIUM_802_3 == Ndis::NdisMedium802_3);
    assert!(TUNNEL_TYPE_NONE_CONST == Ndis::TUNNEL_TYPE_NONE);
    assert!(NET_IF_ACCESS_BROADCAST_CONST == Ndis::NET_IF_ACCESS_BROADCAST);
};

const WIRELESS_DISGUISED_ADAPTER_MARKERS: &[&str] = &[
    "remote ndis",
    "rndis",
    "apple mobile device ethernet",
    "usb mobile",
    "mobile broadband",
    "cellular",
    "bluetooth device (personal area network)",
    "bluetooth pan",
];

const VIRTUAL_WIRED_ADAPTER_MARKERS: &[&str] = &[
    "virtual",
    "virtio",
    "vmxnet",
    "xen",
    "wintun",
    "mac bridge",
    "network bridge",
    "km-test",
    "vbox",
    "docker",
    "container",
    "npcap",
    "miniport",
];

/// Generic USB networking adapters (e.g. Windows inbox `UsbNcm` / CDC NCM / CDC ECM / USB gadget)
/// that do NOT positively prove a dedicated physical wired Ethernet interface.
const UNPROVEN_GENERIC_USB_NET_MARKERS: &[&str] = &[
    "usb ncm",
    "usbncm",
    "cdc ncm",
    "cdc ethernet",
    "cdc ecm",
    "cdc eem",
    "usb gadget",
    "generic usb network",
    "usb network adapter",
];

fn is_wireless_disguised_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    WIRELESS_DISGUISED_ADAPTER_MARKERS
        .iter()
        .any(|m| lower.contains(m))
}

fn is_virtual_wired_name(name: &str) -> bool {
    if is_virtual_wifi_name(name) {
        return true;
    }
    let lower = name.trim().to_ascii_lowercase();
    VIRTUAL_WIRED_ADAPTER_MARKERS
        .iter()
        .any(|m| lower.contains(m))
        || UNPROVEN_GENERIC_USB_NET_MARKERS
            .iter()
            .any(|m| lower.contains(m))
}

/// Pure routing-lookup driver shared by Windows `GetBestRoute2` and cross-platform unit tests.
///
/// When a non-loopback same-family `local_addr` is present, invokes `query_once` ONLY with that
/// source address and preserves failure (`Unresolved`) without ever falling back to an unsourced
/// route lookup.
pub fn resolve_windows_peer_route_with<F>(
    peer: SocketAddr,
    local_addr: Option<SocketAddr>,
    mut query_once: F,
) -> WindowsPeerRouteProbe
where
    F: FnMut(SocketAddr, Option<SocketAddr>) -> WindowsPeerRouteProbe,
{
    let norm_peer = normalize_socket_addr(peer);
    if is_local_or_loopback_ip(norm_peer.ip()) {
        return WindowsPeerRouteProbe::LocalHost;
    }
    let src_opt = local_addr
        .map(normalize_socket_addr)
        .filter(|src| !is_local_or_loopback_ip(src.ip()) && src.is_ipv4() == norm_peer.is_ipv4());
    query_once(norm_peer, src_opt)
}

/// Classifies one Windows IP adapter's physical medium conservatively using both `GetAdaptersAddresses`
/// and `GetIfEntry2` (`MIB_IF_ROW2`) hardware-proof attributes.
///
/// - `IF_TYPE_IEEE80211` (71), WWAN (`243`/`244`), any adapter present in `wlan_nic_ids`, wireless
///   `PhysicalMediumType` values, or USB phone-tethering / cellular / Bluetooth PAN descriptions
///   classify as [`PrimaryUplinkKind::Wireless`].
/// - [`PrimaryUplinkKind::Wired`] requires ALL of: Ethernet `if_type`, `oper_up`,
///   `hardware_interface == Some(true)`, `filter_interface == Some(false)`,
///   `connector_present == Some(true)`, `physical_medium == Some(NdisPhysicalMedium802_3)`,
///   `media_type == Some(NdisMedium802_3)`, `tunnel_type == Some(TUNNEL_TYPE_NONE)`,
///   `access_type == Some(NET_IF_ACCESS_BROADCAST)`, `media_connected == Some(true)`, and
///   non-virtual description/friendly name.
/// - Any virtual Ethernet, bridge, tunnel, VPN, container NIC, or missing `GetIfEntry2` proof
///   classifies as [`PrimaryUplinkKind::Unknown`] (fail closed).
pub fn classify_windows_adapter_medium(
    adapter: &AdapterIpSnapshot,
    wlan_nic_ids: &HashSet<String>,
) -> PrimaryUplinkKind {
    let key = canonical_nic_key(&adapter.nic_id);
    let wireless_physical_medium = matches!(
        adapter.physical_medium,
        Some(
            NDIS_PHYSICAL_MEDIUM_WIRELESS_LAN
                | NDIS_PHYSICAL_MEDIUM_WIRELESS_WAN
                | NDIS_PHYSICAL_MEDIUM_NATIVE_802_11
                | NDIS_PHYSICAL_MEDIUM_BLUETOOTH
                | NDIS_PHYSICAL_MEDIUM_WIMAX
                | NDIS_PHYSICAL_MEDIUM_UWB
                | NDIS_PHYSICAL_MEDIUM_IRDA
                | NDIS_PHYSICAL_MEDIUM_NATIVE_802_15_4
        )
    );
    if matches!(
        adapter.if_type,
        IF_TYPE_IEEE80211_CONST | IF_TYPE_WWANPP | IF_TYPE_WWANPP2
    ) || wlan_nic_ids.contains(&key)
        || wireless_physical_medium
        || is_wireless_disguised_name(&adapter.description)
        || is_wireless_disguised_name(&adapter.friendly_name)
    {
        return PrimaryUplinkKind::Wireless;
    }

    let is_eth_type = matches!(
        adapter.if_type,
        IF_TYPE_ETHERNET_CSMACD
            | IF_TYPE_ISO88023_CSMACD
            | IF_TYPE_ETHERNET_3MBIT
            | IF_TYPE_FASTETHER
            | IF_TYPE_FASTETHER_FX
            | IF_TYPE_GIGABITETHERNET
    );
    let proven_physical_wired = is_eth_type
        && adapter.oper_up
        && adapter.hardware_interface == Some(true)
        && adapter.filter_interface == Some(false)
        && adapter.connector_present == Some(true)
        && adapter.physical_medium == Some(NDIS_PHYSICAL_MEDIUM_802_3)
        && adapter.media_type == Some(NDIS_MEDIUM_802_3)
        && adapter.tunnel_type == Some(TUNNEL_TYPE_NONE_CONST)
        && adapter.access_type == Some(NET_IF_ACCESS_BROADCAST_CONST)
        && adapter.media_connected == Some(true)
        && !is_virtual_wired_name(&adapter.description)
        && !is_virtual_wired_name(&adapter.friendly_name);
    if proven_physical_wired {
        return PrimaryUplinkKind::Wired;
    }
    PrimaryUplinkKind::Unknown
}

fn find_adapter_by_if_index(
    adapters: &[AdapterIpSnapshot],
    if_index: u32,
) -> Option<&AdapterIpSnapshot> {
    if if_index == 0 {
        return None;
    }
    adapters
        .iter()
        .find(|a| a.if_index == if_index || a.ipv6_if_index == if_index)
}

fn adapter_matches_hint(adapter: &AdapterIpSnapshot, snap: &UplinkProtectionSnapshot) -> bool {
    let key = canonical_nic_key(&adapter.nic_id);
    if snap.hint.protected_nic_ids.iter().any(|id| {
        let trimmed = canonical_nic_key(id);
        !trimmed.is_empty()
            && (trimmed.eq_ignore_ascii_case(&key)
                || trimmed.eq_ignore_ascii_case(&adapter.friendly_name)
                || trimmed.eq_ignore_ascii_case(&adapter.description))
    }) {
        return true;
    }
    if (adapter.if_index != 0 && snap.hint.protected_if_indices.contains(&adapter.if_index))
        || (adapter.ipv6_if_index != 0
            && snap
                .hint
                .protected_if_indices
                .contains(&adapter.ipv6_if_index))
    {
        return true;
    }
    if let Some(SocketAddr::V6(v6)) = snap.hint.effective_local_addr() {
        if v6.scope_id() != 0
            && (adapter.ipv6_if_index == v6.scope_id() || adapter.if_index == v6.scope_id())
        {
            return true;
        }
        if !is_local_or_loopback_ip(IpAddr::V6(*v6.ip())) && adapter.ipv6_addrs.contains(v6.ip()) {
            return true;
        }
    }
    if let Some(ip) = snap.hint.platform_local_ip
        && !ip.is_unspecified()
        && !ip.is_loopback()
        && adapter.ipv4_addrs.iter().any(|c| c.addr == ip)
    {
        return true;
    }
    if snap.hint.uplink_ipv4_addrs.iter().any(|ip| {
        !ip.is_unspecified()
            && !ip.is_loopback()
            && adapter.ipv4_addrs.iter().any(|c| c.addr == *ip)
    }) {
        return true;
    }
    snap.hint
        .uplink_ipv6_addrs
        .iter()
        .any(|ip| !is_local_or_loopback_ip(IpAddr::V6(*ip)) && adapter.ipv6_addrs.contains(ip))
}

fn classify_adapter_set(
    adapters: &[&AdapterIpSnapshot],
    wlan_nic_ids: &HashSet<String>,
) -> PrimaryUplinkKind {
    if adapters.is_empty() {
        return PrimaryUplinkKind::Unknown;
    }
    let mut all_wired = true;
    for adapter in adapters {
        match classify_windows_adapter_medium(adapter, wlan_nic_ids) {
            PrimaryUplinkKind::Wireless => return PrimaryUplinkKind::Wireless,
            PrimaryUplinkKind::Wired => {}
            PrimaryUplinkKind::Unknown => all_wired = false,
        }
    }
    if all_wired {
        PrimaryUplinkKind::Wired
    } else {
        PrimaryUplinkKind::Unknown
    }
}

fn classify_default_routes_windows(
    snap: &UplinkProtectionSnapshot,
    canonical_wlan: &HashSet<String>,
) -> PrimaryUplinkKind {
    let mut default_ifs: Vec<u32> = lowest_metric_default_if_set(&snap.default_routes)
        .into_iter()
        .collect();
    for v6_if in lowest_metric_default_v6_if_set(&snap.default_routes_v6) {
        if !default_ifs.contains(&v6_if) {
            default_ifs.push(v6_if);
        }
    }
    if default_ifs.is_empty() {
        return PrimaryUplinkKind::Unknown;
    }
    let mut default_adapters = Vec::with_capacity(default_ifs.len());
    for if_idx in default_ifs {
        let Some(adapter) = find_adapter_by_if_index(&snap.adapters, if_idx) else {
            return PrimaryUplinkKind::Unknown;
        };
        if !adapter.oper_up {
            return PrimaryUplinkKind::Unknown;
        }
        default_adapters.push(adapter);
    }
    classify_adapter_set(&default_adapters, canonical_wlan)
}

/// Classifies the medium carrying this Windows host's platform uplink (`Wired`, `Wireless`, or
/// `Unknown` fail-closed).
///
/// Priority order:
/// 1. Live `GetBestRoute2` probes (`snap.peer_route_probes`) for every resolved platform peer
///    address (IPv4 and IPv6 including `scope_id`). All external peers must prove physical wired
///    Ethernet; loopback/local peers fall back to default internet routes.
/// 2. Legacy `snap.best_platform_if` when `peer_route_probes` is empty.
/// 3. Active (`oper_up`) adapter(s) matching `snap.hint` (IPv4/IPv6/scope_id/IDs).
/// 4. Active adapter(s) carrying the lowest-effective-metric IPv4 `0.0.0.0/0` and IPv6 `::/0`
///    default routes.
///
/// Combines `snap.wlan_nic_ids` with `wlan_nic_ids` so enumeration and pre-write guards always
/// share the exact same WLAN evidence.
pub fn classify_windows_primary_uplink(
    snap: &UplinkProtectionSnapshot,
    wlan_nic_ids: &HashSet<String>,
) -> PrimaryUplinkKind {
    let canonical_wlan: HashSet<String> = snap
        .wlan_nic_ids
        .iter()
        .chain(wlan_nic_ids.iter())
        .map(|id| canonical_nic_key(id))
        .filter(|s| !s.is_empty())
        .collect();

    // 1. Authoritative live `GetBestRoute2` probes for all resolved/live platform peer addresses.
    if !snap.peer_route_probes.is_empty() {
        let mut all_external_wired = true;
        let mut needs_default_fallback = false;
        for probe in &snap.peer_route_probes {
            match probe {
                WindowsPeerRouteProbe::LocalHost => {
                    needs_default_fallback = true;
                }
                WindowsPeerRouteProbe::Unresolved => {
                    all_external_wired = false;
                }
                WindowsPeerRouteProbe::Interface(if_idx) => {
                    let Some(adapter) = find_adapter_by_if_index(&snap.adapters, *if_idx) else {
                        all_external_wired = false;
                        continue;
                    };
                    if !adapter.oper_up {
                        all_external_wired = false;
                        continue;
                    }
                    match classify_windows_adapter_medium(adapter, &canonical_wlan) {
                        PrimaryUplinkKind::Wireless => return PrimaryUplinkKind::Wireless,
                        PrimaryUplinkKind::Wired => {}
                        PrimaryUplinkKind::Unknown => all_external_wired = false,
                    }
                }
            }
        }
        if !all_external_wired {
            return PrimaryUplinkKind::Unknown;
        }
        if needs_default_fallback {
            return classify_default_routes_windows(snap, &canonical_wlan);
        }
        return PrimaryUplinkKind::Wired;
    }

    // 1b. Legacy single `best_platform_if` route when `peer_route_probes` was not populated.
    if let Some(best_if) = snap.best_platform_if
        && best_if != 0
    {
        let Some(adapter) = find_adapter_by_if_index(&snap.adapters, best_if) else {
            return PrimaryUplinkKind::Unknown;
        };
        if !adapter.oper_up {
            return PrimaryUplinkKind::Unknown;
        }
        return classify_windows_adapter_medium(adapter, &canonical_wlan);
    }

    let peer_state = snap.hint.effective_peer_state();

    // 2. Concrete local-interface hint from live platform WS connection.
    if snap.hint.identifies_interface() {
        let mut active_matched = Vec::new();
        let mut any_matched = false;
        for adapter in &snap.adapters {
            if adapter_matches_hint(adapter, snap) {
                any_matched = true;
                if adapter.oper_up {
                    active_matched.push(adapter);
                }
            }
        }
        if !active_matched.is_empty() {
            return classify_adapter_set(&active_matched, &canonical_wlan);
        }
        if peer_state != PlatformPeerState::LocalHost {
            // If the previously matched wired adapter just went down, detect failover to a
            // wireless default route while NEVER treating a default wired route as `Wired` proof.
            if any_matched
                && classify_default_routes_windows(snap, &canonical_wlan)
                    == PrimaryUplinkKind::Wireless
            {
                return PrimaryUplinkKind::Wireless;
            }
            return PrimaryUplinkKind::Unknown;
        }
    }

    // 3. Lowest-effective-metric IPv4 / IPv6 default routes ONLY when the platform peer is
    //    positively proven to be local/loopback (`PlatformPeerState::LocalHost`). Unknown/failed
    //    DNS or unresolved external peers fail closed as `Unknown`.
    if peer_state == PlatformPeerState::LocalHost {
        classify_default_routes_windows(snap, &canonical_wlan)
    } else {
        PrimaryUplinkKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::{
        UplinkHint,
        windows_ip::{DefaultRouteEntry, DefaultRouteV6Entry, Ipv4CidrSerde},
    };
    use std::net::{Ipv4Addr, Ipv6Addr};

    const ETH_GUID: &str = "{AAAAAAAA-1111-2222-3333-444444444444}";
    const WLAN0_GUID: &str = "{11111111-2222-3333-4444-555555555555}";
    const WLAN1_GUID: &str = "{22222222-3333-4444-5555-666666666666}";
    const VPN_GUID: &str = "{33333333-4444-5555-6666-777777777777}";

    fn mk_adapter(
        guid: &str,
        name: &str,
        if_index: u32,
        if_type: u32,
        oper_up: bool,
        ip: Option<Ipv4Addr>,
    ) -> AdapterIpSnapshot {
        AdapterIpSnapshot {
            nic_id: guid.into(),
            friendly_name: name.into(),
            description: name.into(),
            if_index,
            ipv6_if_index: if_index,
            if_type,
            oper_up,
            mac_address: Some("02:00:00:00:00:10".into()),
            ipv4_addrs: ip
                .map(|addr| {
                    vec![Ipv4CidrSerde {
                        addr,
                        prefix_len: 24,
                    }]
                })
                .unwrap_or_default(),
            dhcp_server_ip: None,
            gateway_ips: Vec::new(),
            dns_servers_v4: Vec::new(),
            ipv4_metric: 25,
            ipv6_metric: 25,
            ..AdapterIpSnapshot::default()
        }
    }

    #[test]
    fn windows_uplink_wired_ethernet_with_secondary_wifi_is_wired() {
        let eth = mk_adapter(
            ETH_GUID,
            "Ethernet",
            3,
            IF_TYPE_ETHERNET_CSMACD,
            true,
            Some(Ipv4Addr::new(203, 0, 113, 10)),
        )
        .with_physical_wired_proof();
        let wlan1 = mk_adapter(
            WLAN1_GUID,
            "Wi-Fi",
            14,
            IF_TYPE_IEEE80211_CONST,
            false,
            None,
        );
        let snap = UplinkProtectionSnapshot::build_with_v6(
            UplinkHint {
                platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
                ..Default::default()
            },
            vec![eth, wlan1],
            vec![DefaultRouteEntry {
                if_index: 3,
                next_hop: Ipv4Addr::new(203, 0, 113, 1),
                route_metric: 0,
                interface_metric: 25,
            }],
            Vec::new(),
            Some(3),
        );
        let wlans = HashSet::from([WLAN1_GUID.to_owned()]);
        assert_eq!(
            classify_windows_primary_uplink(&snap, &wlans),
            PrimaryUplinkKind::Wired
        );
    }

    #[test]
    fn windows_uplink_wifi_primary_with_second_wifi_is_wireless() {
        let wlan0 = mk_adapter(
            WLAN0_GUID,
            "Wi-Fi",
            7,
            IF_TYPE_IEEE80211_CONST,
            true,
            Some(Ipv4Addr::new(203, 0, 113, 10)),
        );
        let wlan1 = mk_adapter(
            WLAN1_GUID,
            "Wi-Fi 2",
            14,
            IF_TYPE_IEEE80211_CONST,
            false,
            None,
        );
        let snap = UplinkProtectionSnapshot::build_with_v6(
            UplinkHint::default(),
            vec![wlan0, wlan1],
            vec![DefaultRouteEntry {
                if_index: 7,
                next_hop: Ipv4Addr::new(203, 0, 113, 1),
                route_metric: 0,
                interface_metric: 25,
            }],
            Vec::new(),
            Some(7),
        );
        let wlans = HashSet::from([WLAN0_GUID.to_owned(), WLAN1_GUID.to_owned()]);
        assert_eq!(
            classify_windows_primary_uplink(&snap, &wlans),
            PrimaryUplinkKind::Wireless
        );
    }

    #[test]
    fn windows_uplink_cable_unplug_failover_switches_wired_to_wireless() {
        let eth_down = mk_adapter(
            ETH_GUID,
            "Ethernet",
            3,
            IF_TYPE_ETHERNET_CSMACD,
            false,
            Some(Ipv4Addr::new(203, 0, 113, 10)),
        );
        let wlan0_up = mk_adapter(
            WLAN0_GUID,
            "Wi-Fi",
            7,
            IF_TYPE_IEEE80211_CONST,
            true,
            Some(Ipv4Addr::new(198, 51, 100, 10)),
        );
        let snap = UplinkProtectionSnapshot::build_with_v6(
            UplinkHint {
                platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
                ..Default::default()
            },
            vec![eth_down, wlan0_up],
            vec![DefaultRouteEntry {
                if_index: 7,
                next_hop: Ipv4Addr::new(198, 51, 100, 1),
                route_metric: 0,
                interface_metric: 25,
            }],
            Vec::new(),
            None,
        );
        assert_eq!(
            classify_windows_primary_uplink(&snap, &HashSet::new()),
            PrimaryUplinkKind::Wireless
        );
    }

    #[test]
    fn windows_uplink_unknown_for_vpn_virtual_missing_or_empty_routes() {
        let vpn = mk_adapter(
            VPN_GUID,
            "WireGuard Tunnel",
            9,
            53, // IF_TYPE_PROP_VIRTUAL
            true,
            Some(Ipv4Addr::new(192, 0, 2, 10)),
        );
        let snap_vpn = UplinkProtectionSnapshot::build_with_v6(
            UplinkHint::default(),
            vec![vpn],
            vec![DefaultRouteEntry {
                if_index: 9,
                next_hop: Ipv4Addr::new(192, 0, 2, 1),
                route_metric: 0,
                interface_metric: 10,
            }],
            Vec::new(),
            Some(9),
        );
        assert_eq!(
            classify_windows_primary_uplink(&snap_vpn, &HashSet::new()),
            PrimaryUplinkKind::Unknown
        );

        let virtual_eth = mk_adapter(
            VPN_GUID,
            "vEthernet (WSL)",
            12,
            IF_TYPE_ETHERNET_CSMACD,
            true,
            Some(Ipv4Addr::new(192, 0, 2, 20)),
        );
        let snap_veth = UplinkProtectionSnapshot::build_with_v6(
            UplinkHint::default(),
            vec![virtual_eth],
            Vec::new(),
            vec![DefaultRouteV6Entry {
                if_index: 12,
                next_hop: Ipv6Addr::LOCALHOST,
                route_metric: 0,
                interface_metric: 10,
            }],
            None,
        );
        assert_eq!(
            classify_windows_primary_uplink(&snap_veth, &HashSet::new()),
            PrimaryUplinkKind::Unknown
        );

        // No routes & no hint -> Unknown.
        let snap_empty = UplinkProtectionSnapshot::build_with_v6(
            UplinkHint::default(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
        );
        assert_eq!(
            classify_windows_primary_uplink(&snap_empty, &HashSet::new()),
            PrimaryUplinkKind::Unknown
        );
    }
}
