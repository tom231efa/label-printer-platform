//! Reproduction & full-matrix topology tests for R3b Blocking #4 and the recheck "上行拓扑" table.

use crate::wifi::{
    Ipv4Cidr, PlatformPeerState, PrimaryUplinkKind, UplinkHint, UplinkHintCache, WifiInterfaceInfo,
    WifiLinkState, WifiNicRole,
    uplink::{
        WifiUplinkPolicy, assess_interfaces, derive_uplink_hint_for_resolved_addrs,
        derive_uplink_hint_for_server,
    },
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, IF_TYPE_IEEE80211_CONST, Ipv4CidrSerde,
        WindowsPeerRouteProbe,
        guard::UplinkProtectionSnapshot,
        uplink_kind::{
            classify_windows_adapter_medium, classify_windows_primary_uplink,
            resolve_windows_peer_route_with,
        },
    },
};
use lp_agent_proto::WifiDirectHostStatus;
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
};

#[cfg(target_os = "linux")]
use crate::wifi::linux::test_helpers::{
    LinuxDefaultRoute, LinuxLiveRouteSnapshot, LinuxPeerRouteOutcome, LinuxSysfsNicEvidence,
    classify_linux_primary_uplink_with_routes, empty_manager_snapshot, lookup_peer_route_with,
};
#[cfg(target_os = "linux")]
use std::collections::HashMap;

const ETH_GUID: &str = "{AAAAAAAA-1111-2222-3333-444444444444}";
const WIFI_PRIMARY_GUID: &str = "{BBBBBBBB-1111-2222-3333-444444444444}";
const WIFI_SPARE_GUID: &str = "{CCCCCCCC-1111-2222-3333-444444444444}";

fn win_wired_eth(if_index: u32, desc: &str) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: ETH_GUID.into(),
        friendly_name: "Ethernet".into(),
        description: desc.into(),
        if_index,
        ipv6_if_index: if_index,
        if_type: 6,
        oper_up: true,
        mac_address: Some("02:00:00:00:00:10".into()),
        ipv4_addrs: vec![Ipv4CidrSerde::from(Ipv4Cidr::new(
            Ipv4Addr::new(203, 0, 113, 10),
            24,
        ))],
        ipv4_metric: 25,
        ipv6_metric: 25,
        ..AdapterIpSnapshot::default()
    }
    .with_physical_wired_proof()
}

fn win_wifi_adapter(guid: &str, name: &str, if_index: u32) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: guid.into(),
        friendly_name: name.into(),
        description: "Intel(R) Wi-Fi 6 Adapter".into(),
        if_index,
        ipv6_if_index: if_index,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: true,
        ipv4_metric: 35,
        ipv6_metric: 35,
        ..AdapterIpSnapshot::default()
    }
}

fn wifi_iface(nic_id: &str, is_primary: bool) -> WifiInterfaceInfo {
    WifiInterfaceInfo {
        nic_id: nic_id.into(),
        display_name: nic_id.into(),
        if_index: Some(11),
        mac_address: Some("02:00:00:00:00:11".into()),
        is_physical_wifi: true,
        powered: true,
        is_primary_uplink: is_primary,
        link_state: if is_primary {
            WifiLinkState::Connected
        } else {
            WifiLinkState::Disconnected
        },
        current_ssid: is_primary.then(|| "CorpWiFi".into()),
        ipv4_addrs: Vec::new(),
        role: if is_primary {
            WifiNicRole::UplinkProtected
        } else {
            WifiNicRole::Eligible
        },
    }
}

/// Blocking #4 repro 1: empty resolved address list / failed DNS resolution MUST produce
/// `PlatformPeerState::Unknown` and fail closed as `PrimaryUplinkKind::Unknown` even when host
/// default routes are wired Ethernet; `UplinkHintCache::replace` must NOT retain a stale Resolved
/// hint when overwritten with `Unknown`.
#[test]
fn r3b_repro_b4_unresolved_or_empty_peer_must_not_use_default_wired_route() {
    let empty_hint = derive_uplink_hint_for_resolved_addrs(Vec::new());
    let failed_dns_hint = derive_uplink_hint_for_server("https://nonexistent.invalid:18088/");
    let local_hint = derive_uplink_hint_for_server("http://127.0.0.1:18088/");
    let resolved_hint =
        derive_uplink_hint_for_resolved_addrs(vec![SocketAddr::from(([203, 0, 113, 1], 443))]);

    assert_eq!(empty_hint.peer_state, PlatformPeerState::Unknown);
    assert_eq!(failed_dns_hint.peer_state, PlatformPeerState::Unknown);
    assert_eq!(local_hint.peer_state, PlatformPeerState::LocalHost);
    assert_eq!(resolved_hint.peer_state, PlatformPeerState::Resolved);

    // Cache replacement with Unknown must discard stale Resolved peer.
    let cache = UplinkHintCache::new();
    cache.replace(&resolved_hint);
    assert_eq!(
        cache.effective(None).effective_peer_state(),
        PlatformPeerState::Resolved
    );
    cache.replace(&failed_dns_hint);
    assert_eq!(
        cache.effective(None).effective_peer_state(),
        PlatformPeerState::Unknown
    );

    let routes = vec![DefaultRouteEntry {
        if_index: 7,
        next_hop: Ipv4Addr::new(203, 0, 113, 1),
        route_metric: 0,
        interface_metric: 25,
    }];
    for hint in [&empty_hint, &failed_dns_hint] {
        let snap = UplinkProtectionSnapshot::build_with_v6(
            hint.clone(),
            vec![win_wired_eth(7, "Intel(R) Ethernet Connection")],
            routes.clone(),
            Vec::new(),
            None,
        );
        assert_eq!(
            classify_windows_primary_uplink(&snap, &HashSet::new()),
            PrimaryUplinkKind::Unknown,
            "Windows must NOT treat unknown/unresolved platform peer as Wired via default route"
        );
    }

    // Confirmed local platform falls back to wired default route -> Wired.
    let snap_local_wired = UplinkProtectionSnapshot::build_with_v6(
        local_hint.clone(),
        vec![win_wired_eth(7, "Intel(R) Ethernet Connection")],
        routes,
        Vec::new(),
        None,
    );
    assert_eq!(
        classify_windows_primary_uplink(&snap_local_wired, &HashSet::new()),
        PrimaryUplinkKind::Wired
    );

    #[cfg(target_os = "linux")]
    {
        let mut sysfs_by_if = HashMap::new();
        sysfs_by_if.insert(
            "eth0".to_owned(),
            LinuxSysfsNicEvidence::proven_wired_for_tests("eth0"),
        );
        let lr = LinuxLiveRouteSnapshot {
            peer_routes: Vec::new(),
            default_routes: vec![LinuxDefaultRoute {
                family_v6: false,
                if_index: 2,
                if_name: Some("eth0".into()),
                metric: 100,
                table: 254,
            }],
            sysfs_by_if,
        };
        let nm_snap = empty_manager_snapshot();
        for hint in [&empty_hint, &failed_dns_hint] {
            assert_eq!(
                classify_linux_primary_uplink_with_routes(&nm_snap, &[], Some(hint), Some(&lr)),
                PrimaryUplinkKind::Unknown,
                "Linux must NOT treat unknown/unresolved platform peer as Wired via default route"
            );
        }
        assert_eq!(
            classify_linux_primary_uplink_with_routes(&nm_snap, &[], Some(&local_hint), Some(&lr)),
            PrimaryUplinkKind::Wired
        );
    }
}

/// Blocking #4: when a concrete same-family local address is supplied and the sourced route lookup
/// fails, NEITHER Linux NOR Windows may fall back to an unsourced route lookup.
#[test]
fn r3b_b4_sourced_route_failure_never_falls_back_to_unsourced_lookup() {
    let peer = SocketAddr::from(([203, 0, 113, 1], 443));
    let local = SocketAddr::from(([203, 0, 113, 10], 54321));

    // Windows pure-logic route driver.
    let mut win_calls = Vec::new();
    let win_res = resolve_windows_peer_route_with(peer, Some(local), |dst, src| {
        win_calls.push((dst, src));
        // Simulate sourced lookup failing while an unsourced lookup WOULD have returned wired if 7.
        if src.is_some() {
            WindowsPeerRouteProbe::Unresolved
        } else {
            WindowsPeerRouteProbe::Interface(7)
        }
    });
    assert_eq!(win_res, WindowsPeerRouteProbe::Unresolved);
    assert_eq!(
        win_calls,
        vec![(peer, Some(local))],
        "Windows must invoke GetBestRoute2 ONCE with local source and never fall back to null src"
    );

    // Linux pure-logic route driver.
    #[cfg(target_os = "linux")]
    {
        let mut linux_calls = Vec::new();
        let linux_res = lookup_peer_route_with(peer, Some(local.ip()), |dst, src| {
            linux_calls.push((dst, src));
            if src.is_some() {
                Ok(Err(-libc::ENETUNREACH))
            } else {
                Ok(Ok(LinuxPeerRouteOutcome::Interface {
                    if_index: 2,
                    if_name: Some("eth0".into()),
                }))
            }
        })
        .unwrap();
        assert_eq!(linux_res, LinuxPeerRouteOutcome::Unresolved);
        assert_eq!(
            linux_calls,
            vec![(peer, Some(local.ip()))],
            "Linux must invoke RTM_GETROUTE ONCE with RTA_SRC and never fall back to unsourced query"
        );
    }
}

/// Blocking #4 repro 2: generic USB networking (`cdc_ncm`, `cdc_ether`, `cdc_eem`, `usbnet`,
/// `g_ether`, unknown USB driver on Linux; `UsbNcm` / `CDC NCM` / `CDC Ethernet` on Windows)
/// without physical wired Ethernet proof MUST fail closed as `Unknown`, while dedicated physical
/// USB wired Ethernet (`r8152`, `rtl8150`, `ax88179_178a` / `Realtek USB GbE`) classifies `Wired`.
#[test]
fn r3b_repro_b4_generic_usb_net_must_not_classify_as_wired() {
    #[cfg(target_os = "linux")]
    {
        let nm_snap = empty_manager_snapshot();
        let peer_hint =
            derive_uplink_hint_for_resolved_addrs(vec![SocketAddr::from(([203, 0, 113, 1], 443))]);
        let mk_usb_lr = |driver: &str| {
            let ev = LinuxSysfsNicEvidence {
                if_name: "usb0".into(),
                sysfs_real_path: Some(
                    "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2/net/usb0".into(),
                ),
                has_device_link: true,
                bus_subsystem: Some("usb".into()),
                driver: Some(driver.into()),
                uevent_devtype: None,
                arphrd_type: Some(1),
                has_wireless: false,
                has_bridge_or_bond_or_tun: false,
                has_lower_iface: false,
                operstate: Some("up".into()),
                carrier: Some(1),
            };
            let mut sysfs_by_if = HashMap::new();
            sysfs_by_if.insert("usb0".to_owned(), ev);
            LinuxLiveRouteSnapshot {
                peer_routes: vec![LinuxPeerRouteOutcome::Interface {
                    if_index: 5,
                    if_name: Some("usb0".into()),
                }],
                default_routes: Vec::new(),
                sysfs_by_if,
            }
        };

        for driver in [
            "cdc_ncm",
            "cdc_ether",
            "cdc_eem",
            "cdc_subset",
            "usbnet",
            "g_ether",
            "custom_unknown_usb_net",
        ] {
            let lr = mk_usb_lr(driver);
            assert_eq!(
                classify_linux_primary_uplink_with_routes(
                    &nm_snap,
                    &[],
                    Some(&peer_hint),
                    Some(&lr)
                ),
                PrimaryUplinkKind::Unknown,
                "Linux generic/unproven USB net driver `{driver}` must fail closed as Unknown"
            );
        }

        // Dedicated physical USB Ethernet controllers (including `rtl8150` which starts with `rtl8`!).
        for driver in ["r8152", "rtl8150", "ax88179_178a", "asix"] {
            let lr = mk_usb_lr(driver);
            assert_eq!(
                classify_linux_primary_uplink_with_routes(
                    &nm_snap,
                    &[],
                    Some(&peer_hint),
                    Some(&lr)
                ),
                PrimaryUplinkKind::Wired,
                "Linux proven USB wired Ethernet driver `{driver}` must classify as Wired"
            );
        }

        // Phone USB tethering -> Wireless.
        for driver in ["rndis_host", "ipheth"] {
            let lr = mk_usb_lr(driver);
            assert_eq!(
                classify_linux_primary_uplink_with_routes(
                    &nm_snap,
                    &[],
                    Some(&peer_hint),
                    Some(&lr)
                ),
                PrimaryUplinkKind::Wireless,
                "Linux USB tethering `{driver}` must classify as Wireless"
            );
        }
    }

    // Windows generic UsbNcm / CDC NCM / USB Gadget -> Unknown even with 802.3 fields.
    for desc in [
        "USB NCM Host Device",
        "Generic USB NCM Network Adapter",
        "CDC NCM Ethernet",
        "CDC Ethernet Control Model",
        "UsbNcm Function",
        "USB Gadget Ethernet",
    ] {
        let usb_ncm = win_wired_eth(9, desc);
        assert_eq!(
            classify_windows_adapter_medium(&usb_ncm, &HashSet::new()),
            PrimaryUplinkKind::Unknown,
            "Windows generic USB network adapter `{desc}` must fail closed as Unknown"
        );
    }

    // Windows dedicated physical USB Ethernet -> Wired.
    for desc in [
        "Realtek USB GbE Family Controller",
        "ASIX AX88179 USB 3.0 to Gigabit Ethernet Adapter",
    ] {
        let usb_eth = win_wired_eth(9, desc);
        assert_eq!(
            classify_windows_adapter_medium(&usb_eth, &HashSet::new()),
            PrimaryUplinkKind::Wired,
            "Windows physical USB wired Ethernet `{desc}` must classify as Wired"
        );
    }
}

/// Full matrix covering every scenario listed in the recheck "上行拓扑" row across both platforms:
/// single Wi-Fi, dual Wi-Fi, explicit unknown, bridge, VPN, virtual NIC, phone tethering, IPv6
/// peer & scope_id, multi-address DNS (all wired / mixed wired+wireless / wired+unresolved),
/// external platform route vs local loopback default-route semantics.
#[test]
fn r3b_b4_full_uplink_topology_matrix() {
    let policy = WifiUplinkPolicy::default();
    let managed = HashSet::new();

    // 1. Single Wi-Fi & Dual Wi-Fi -> WirelessUplinkDisabled (0 eligible NICs).
    let single_wifi = assess_interfaces(
        true,
        PrimaryUplinkKind::Wireless,
        vec![wifi_iface("wlan0", true)],
        &UplinkHint::local_platform(),
        &policy,
        &managed,
        false,
    );
    assert_eq!(
        single_wifi.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert!(single_wifi.eligible_nic_ids.is_empty());

    let dual_wifi = assess_interfaces(
        true,
        PrimaryUplinkKind::Wireless,
        vec![wifi_iface("wlan0", true), wifi_iface("wlan1", false)],
        &UplinkHint::local_platform(),
        &policy,
        &managed,
        false,
    );
    assert_eq!(
        dual_wifi.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert!(dual_wifi.eligible_nic_ids.is_empty());

    // 2. Explicit unknown -> UplinkUnknown (0 eligible NICs).
    let unknown_assess = assess_interfaces(
        true,
        PrimaryUplinkKind::Unknown,
        vec![wifi_iface("wlan1", false)],
        &UplinkHint::default(),
        &policy,
        &managed,
        false,
    );
    assert_eq!(
        unknown_assess.host_status,
        WifiDirectHostStatus::UplinkUnknown
    );
    assert!(unknown_assess.eligible_nic_ids.is_empty());

    // 3. Windows: bridge, VPN, virtual NIC -> Unknown; phone tether -> Wireless.
    for (desc, if_type, with_proof, expected) in [
        ("Network Bridge", 6, true, PrimaryUplinkKind::Unknown),
        ("MAC Bridge Miniport", 6, true, PrimaryUplinkKind::Unknown),
        ("WireGuard Tunnel", 53, false, PrimaryUplinkKind::Unknown),
        (
            "Wintun Userspace Tunnel",
            6,
            true,
            PrimaryUplinkKind::Unknown,
        ),
        (
            "Hyper-V Virtual Ethernet Adapter",
            6,
            true,
            PrimaryUplinkKind::Unknown,
        ),
        (
            "Intel(R) Ethernet Connection",
            6,
            false,
            PrimaryUplinkKind::Unknown,
        ),
        (
            "Remote NDIS based Internet Sharing Device",
            6,
            true,
            PrimaryUplinkKind::Wireless,
        ),
        (
            "Apple Mobile Device Ethernet",
            6,
            true,
            PrimaryUplinkKind::Wireless,
        ),
    ] {
        let mut ad = AdapterIpSnapshot {
            nic_id: ETH_GUID.into(),
            friendly_name: "Net".into(),
            description: desc.into(),
            if_index: 7,
            ipv6_if_index: 7,
            if_type,
            oper_up: true,
            ..AdapterIpSnapshot::default()
        };
        if with_proof {
            ad = ad.with_physical_wired_proof();
        }
        assert_eq!(
            classify_windows_adapter_medium(&ad, &HashSet::new()),
            expected,
            "Windows topology case `{desc}` mismatch"
        );
    }

    // 4. Windows: External platform route beats wireless default route when all external peers go
    //    over wired Ethernet; conversely wireless external peer beats wired default route!
    let eth = win_wired_eth(3, "Intel(R) Ethernet Connection");
    let wifi_pri = win_wifi_adapter(WIFI_PRIMARY_GUID, "Wi-Fi", 7);
    let wifi_spare = win_wifi_adapter(WIFI_SPARE_GUID, "Wi-Fi 2", 11);
    let peer_v6_ll = SocketAddr::V6(SocketAddrV6::new(
        "fe80::1".parse::<Ipv6Addr>().unwrap(),
        18088,
        0,
        3,
    ));
    let peer_v6_global =
        SocketAddr::new(IpAddr::V6("2001:db8::10".parse::<Ipv6Addr>().unwrap()), 443);
    let multi_hint = derive_uplink_hint_for_resolved_addrs(vec![
        SocketAddr::from(([203, 0, 113, 1], 443)),
        peer_v6_global,
        peer_v6_ll,
    ]);

    // External platform routes all via wired if 3, even though default route is Wi-Fi if 7 -> Wired.
    let snap_ext_wired = UplinkProtectionSnapshot::build_with_v6(
        multi_hint.clone(),
        vec![eth.clone(), wifi_pri.clone(), wifi_spare.clone()],
        vec![DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(198, 51, 100, 1),
            route_metric: 0,
            interface_metric: 10,
        }],
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![
        WindowsPeerRouteProbe::Interface(3),
        WindowsPeerRouteProbe::Interface(3),
        WindowsPeerRouteProbe::Interface(3),
    ]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_ext_wired, &HashSet::new()),
        PrimaryUplinkKind::Wired
    );

    // Mixed multi-address (wired + wireless) -> Wireless.
    let snap_ext_mixed = UplinkProtectionSnapshot::build_with_v6(
        multi_hint.clone(),
        vec![eth.clone(), wifi_pri.clone()],
        vec![DefaultRouteEntry {
            if_index: 3,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 10,
        }],
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![
        WindowsPeerRouteProbe::Interface(3),
        WindowsPeerRouteProbe::Interface(7),
    ]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_ext_mixed, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );

    // Mixed multi-address (wired + unresolved) -> Unknown.
    let snap_ext_partial = UplinkProtectionSnapshot::build_with_v6(
        multi_hint,
        vec![eth.clone()],
        Vec::new(),
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![
        WindowsPeerRouteProbe::Interface(3),
        WindowsPeerRouteProbe::Unresolved,
    ]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_ext_partial, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    // Localhost loopback platform with wireless default route -> Wireless; with no default route -> Unknown.
    let lb_hint = derive_uplink_hint_for_resolved_addrs(vec![SocketAddr::new(
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        18088,
    )]);
    assert_eq!(lb_hint.peer_state, PlatformPeerState::LocalHost);
    let snap_lb_wifi = UplinkProtectionSnapshot::build_with_v6(
        lb_hint.clone(),
        vec![wifi_pri],
        vec![DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(198, 51, 100, 1),
            route_metric: 0,
            interface_metric: 25,
        }],
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![WindowsPeerRouteProbe::LocalHost]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_lb_wifi, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );

    let snap_lb_none =
        UplinkProtectionSnapshot::build_with_v6(lb_hint, vec![eth], Vec::new(), Vec::new(), None)
            .with_peer_route_probes(vec![WindowsPeerRouteProbe::LocalHost]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_lb_none, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    // 5. Linux: bridge, VPN, virtual NIC -> Unknown; external wired beats wireless default route.
    #[cfg(target_os = "linux")]
    {
        let nm_snap = empty_manager_snapshot();
        let ext_hint =
            derive_uplink_hint_for_resolved_addrs(vec![SocketAddr::from(([203, 0, 113, 1], 443))]);

        let mut bridge_ev = LinuxSysfsNicEvidence::proven_wired_for_tests("br0");
        bridge_ev.has_bridge_or_bond_or_tun = true;
        let mut vpn_ev = LinuxSysfsNicEvidence::proven_wired_for_tests("wg0");
        vpn_ev.driver = Some("wireguard".into());
        let mut virt_ev = LinuxSysfsNicEvidence::proven_wired_for_tests("veth0");
        virt_ev.sysfs_real_path = Some("/sys/devices/virtual/net/veth0".into());

        for (if_name, ev) in [("br0", bridge_ev), ("wg0", vpn_ev), ("veth0", virt_ev)] {
            let mut map = HashMap::new();
            map.insert(if_name.to_owned(), ev);
            let lr = LinuxLiveRouteSnapshot {
                peer_routes: vec![LinuxPeerRouteOutcome::Interface {
                    if_index: 9,
                    if_name: Some(if_name.to_owned()),
                }],
                default_routes: Vec::new(),
                sysfs_by_if: map,
            };
            assert_eq!(
                classify_linux_primary_uplink_with_routes(
                    &nm_snap,
                    &[],
                    Some(&ext_hint),
                    Some(&lr)
                ),
                PrimaryUplinkKind::Unknown,
                "Linux topology case `{if_name}` must classify as Unknown"
            );
        }

        // External platform via wired `eth0` while default route is wireless `wlan0` -> Wired.
        let mut map = HashMap::new();
        map.insert(
            "eth0".to_owned(),
            LinuxSysfsNicEvidence::proven_wired_for_tests("eth0"),
        );
        let mut wifi_ev = LinuxSysfsNicEvidence::proven_wired_for_tests("wlan0");
        wifi_ev.has_wireless = true;
        wifi_ev.driver = Some("iwlwifi".into());
        map.insert("wlan0".to_owned(), wifi_ev);
        let lr_ext_wired = LinuxLiveRouteSnapshot {
            peer_routes: vec![LinuxPeerRouteOutcome::Interface {
                if_index: 2,
                if_name: Some("eth0".into()),
            }],
            default_routes: vec![LinuxDefaultRoute {
                family_v6: false,
                if_index: 3,
                if_name: Some("wlan0".into()),
                metric: 50,
                table: 254,
            }],
            sysfs_by_if: map,
        };
        assert_eq!(
            classify_linux_primary_uplink_with_routes(
                &nm_snap,
                &[],
                Some(&ext_hint),
                Some(&lr_ext_wired)
            ),
            PrimaryUplinkKind::Wired
        );
    }
}
