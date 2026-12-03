//! Security regression tests for Final Review Blocking #5 (strict wired-uplink proof):
//! - Windows enumeration vs pre-write guard share the exact same `wlan_nic_ids` evidence.
//! - Ethernet-typed virtual/unproven NICs (missing `GetIfEntry2` proof on Windows, missing or
//!   virtual sysfs proof on Linux) fail closed to `Unknown`.
//! - Native IPv6 platform addresses (global & link-local with `scope_id`) are preserved end-to-end.
//! - Multi-address pre-WS setup resolution requires ALL resolved peers to route via physical wired.
//! - Dual default routes (wired + wireless) fail closed to `Wireless`.
//! - Loopback/local platform peer falls back to default internet routes (wired -> `Wired`,
//!   wireless/unknown -> closed).
//! - Linux live Netlink peer route overrides a stale active wired `platform_local_ip`.

use crate::wifi::{
    Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiError,
    uplink::{apply_ws_uplink_addrs, derive_uplink_hint_for_resolved_addrs},
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, DefaultRouteV6Entry, IF_TYPE_IEEE80211_CONST,
        Ipv4CidrSerde, WindowsPeerRouteProbe,
        guard::{UplinkProtectionSnapshot, guard_windows_connect, guard_windows_scan},
        uplink_kind::{
            IF_TYPE_ETHERNET_CSMACD, NDIS_PHYSICAL_MEDIUM_NATIVE_802_11,
            classify_windows_adapter_medium, classify_windows_primary_uplink,
        },
    },
};
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
};

const ETH_GUID: &str = "{AAAAAAAA-1111-2222-3333-444444444444}";
const WLAN_PRIMARY_GUID: &str = "{11111111-1111-1111-1111-111111111111}";
const WLAN_SPARE_GUID: &str = "{22222222-2222-2222-2222-222222222222}";

fn mk_wired_adapter(guid: &str, if_index: u32, ipv6_if_index: u32) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: guid.to_owned(),
        friendly_name: "Ethernet".to_owned(),
        description: "Intel(R) Ethernet Connection".to_owned(),
        if_index,
        ipv6_if_index,
        oper_up: true,
        ipv4_addrs: vec![Ipv4CidrSerde {
            addr: Ipv4Addr::new(203, 0, 113, 10),
            prefix_len: 24,
        }],
        ipv6_addrs: vec!["2001:db8::10".parse().unwrap(), "fe80::10".parse().unwrap()],
        ipv4_metric: 25,
        ipv6_metric: 25,
        ..AdapterIpSnapshot::default()
    }
    .with_physical_wired_proof()
}

fn mk_wifi_adapter(guid: &str, name: &str, if_index: u32, oper_up: bool) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: guid.to_owned(),
        friendly_name: name.to_owned(),
        description: format!("{name} Wireless Adapter"),
        if_index,
        ipv6_if_index: if_index,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up,
        ipv4_metric: 25,
        ipv6_metric: 25,
        ..AdapterIpSnapshot::default()
    }
}

/// Blocking #5 core repro: Windows enumeration vs pre-write guard must share `wlan_nic_ids`, and
/// Ethernet-typed adapters without physical `GetIfEntry2` hardware proof must fail closed.
#[test]
fn repro_b5_windows_shared_wlan_evidence_and_no_unproven_ethernet() {
    let adapters = vec![
        AdapterIpSnapshot {
            nic_id: WLAN_PRIMARY_GUID.to_owned(),
            friendly_name: "USB Network Adapter".to_owned(),
            description: "Generic Network Adapter".to_owned(),
            if_index: 10,
            ipv6_if_index: 10,
            if_type: IF_TYPE_ETHERNET_CSMACD,
            oper_up: true,
            gateway_ips: vec![Ipv4Addr::new(203, 0, 113, 1)],
            ipv4_metric: 10,
            ipv6_metric: 10,
            ..AdapterIpSnapshot::default()
        },
        mk_wifi_adapter(WLAN_SPARE_GUID, "Wi-Fi 2", 11, false),
    ];
    let routes = vec![DefaultRouteEntry {
        if_index: 10,
        next_hop: Ipv4Addr::new(203, 0, 113, 1),
        route_metric: 10,
        interface_metric: 10,
    }];

    // Case A: Even without `wlan_nic_ids`, an Ethernet-typed adapter lacking `GetIfEntry2`
    // hardware proof MUST fail closed to `Unknown` (never `Wired`).
    let snap_no_proof = UplinkProtectionSnapshot::build(
        UplinkHint::default(),
        adapters.clone(),
        routes.clone(),
        Some(10),
    );
    assert_eq!(
        snap_no_proof.classify_primary_uplink(&HashSet::new()),
        PrimaryUplinkKind::Unknown
    );
    assert_eq!(
        guard_windows_scan(WLAN_SPARE_GUID, Ok(&snap_no_proof)),
        Err(WifiError::UplinkUnknown)
    );

    // Case B: Even if the adapter happened to carry full wired-looking MIB fields, once it is in
    // `snap.wlan_nic_ids` (shared from `WlanEnumInterfaces`), BOTH enumeration AND pre-write guard
    // (`guard_windows_scan` / `guard_windows_connect`) MUST agree on `Wireless`!
    let mut wired_looking_wlan = adapters.clone();
    wired_looking_wlan[0] = wired_looking_wlan[0].clone().with_physical_wired_proof();
    let wlan_set: HashSet<String> = [WLAN_PRIMARY_GUID.to_owned(), WLAN_SPARE_GUID.to_owned()]
        .into_iter()
        .collect();
    let snap_shared = UplinkProtectionSnapshot::build(
        UplinkHint::default(),
        wired_looking_wlan,
        routes,
        Some(10),
    )
    .with_wlan_nic_ids(wlan_set.clone());

    assert_eq!(
        snap_shared.classify_primary_uplink(&wlan_set),
        PrimaryUplinkKind::Wireless
    );
    assert_eq!(
        guard_windows_scan(WLAN_SPARE_GUID, Ok(&snap_shared)),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        guard_windows_connect(WLAN_SPARE_GUID, Ok(&snap_shared)),
        Err(WifiError::WirelessUplinkDisabled)
    );
}

#[test]
fn b5_windows_rejects_virtual_bridge_tether_and_wireless_behind_ethernet() {
    let base = mk_wired_adapter(ETH_GUID, 3, 3);
    assert_eq!(
        classify_windows_adapter_medium(&base, &HashSet::new()),
        PrimaryUplinkKind::Wired
    );

    // Non-hardware / filter / no-connector / non-zero tunnel / disconnected media -> Unknown.
    let mut non_hw = base.clone();
    non_hw.hardware_interface = Some(false);
    assert_eq!(
        classify_windows_adapter_medium(&non_hw, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    let mut filter = base.clone();
    filter.filter_interface = Some(true);
    assert_eq!(
        classify_windows_adapter_medium(&filter, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    let mut no_conn = base.clone();
    no_conn.connector_present = Some(false);
    assert_eq!(
        classify_windows_adapter_medium(&no_conn, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    let mut bridge = base.clone();
    bridge.description = "Microsoft Network Adapter Multiplexor Driver (MAC Bridge)".into();
    assert_eq!(
        classify_windows_adapter_medium(&bridge, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    // Wireless PhysicalMedium or USB phone tethering disguised as Ethernet -> Wireless.
    let mut disguised_wifi = base.clone();
    disguised_wifi.physical_medium = Some(NDIS_PHYSICAL_MEDIUM_NATIVE_802_11);
    assert_eq!(
        classify_windows_adapter_medium(&disguised_wifi, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );

    let mut usb_tether = base;
    usb_tether.description = "Remote NDIS based Internet Sharing Device".into();
    assert_eq!(
        classify_windows_adapter_medium(&usb_tether, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );
}

#[test]
fn b5_ipv6_global_and_link_local_scope_id_and_multi_peer_setup_and_loopback_fallback() {
    // 1. Live WS IPv6 link-local with scope_id=27 preserves scope_id and local/peer addresses.
    let mut hint = UplinkHint::default();
    let mut v4 = None;
    let mut v6 = None;
    let mut set = false;
    let local_v6 = SocketAddr::V6(SocketAddrV6::new("fe80::10".parse().unwrap(), 54321, 0, 27));
    let peer_v6 = SocketAddr::V6(SocketAddrV6::new("fe80::1".parse().unwrap(), 18088, 0, 27));
    apply_ws_uplink_addrs(
        &mut hint,
        &mut v4,
        &mut v6,
        &mut set,
        Some(local_v6),
        Some(peer_v6),
    );
    assert_eq!(hint.effective_local_addr(), Some(local_v6));
    assert_eq!(hint.effective_peer_addrs(), vec![peer_v6]);
    assert!(hint.identifies_interface());

    // Windows snapshot protects ipv6_if_index=27 via scope_id and classifies peer probe via 27 as Wired.
    let eth_v6 = mk_wired_adapter(ETH_GUID, 3, 27);
    let wlan_spare = mk_wifi_adapter(WLAN_SPARE_GUID, "Wi-Fi 2", 14, false);
    let snap_v6 = UplinkProtectionSnapshot::build_with_v6(
        hint.clone(),
        vec![eth_v6.clone(), wlan_spare.clone()],
        Vec::new(),
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![WindowsPeerRouteProbe::Interface(27)]);
    assert!(snap_v6.protected_ifs.contains(&27));
    assert!(snap_v6.protected_ifs.contains(&3));
    assert_eq!(
        classify_windows_primary_uplink(&snap_v6, &HashSet::new()),
        PrimaryUplinkKind::Wired
    );

    // 2. Multi-address pre-WS setup resolution preserves BOTH IPv4 and IPv6 addresses.
    let setup_hint = derive_uplink_hint_for_resolved_addrs(vec![
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5)), 443),
        SocketAddr::new(IpAddr::V6("2001:db8::5".parse().unwrap()), 443),
    ]);
    assert_eq!(setup_hint.platform_peer_addrs.len(), 2);

    // When peer 1 routes via Wired (3) and peer 2 routes via Wireless (7) -> Wireless!
    let wlan_primary = mk_wifi_adapter(WLAN_PRIMARY_GUID, "Wi-Fi", 7, true);
    let snap_mixed_peers = UplinkProtectionSnapshot::build_with_v6(
        setup_hint.clone(),
        vec![eth_v6.clone(), wlan_primary.clone(), wlan_spare.clone()],
        Vec::new(),
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![
        WindowsPeerRouteProbe::Interface(3),
        WindowsPeerRouteProbe::Interface(7),
    ]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_mixed_peers, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );

    // When peer 1 routes via Wired (3) and peer 2 is Unresolved -> Unknown (fail closed)!
    let snap_unresolved_peer = UplinkProtectionSnapshot::build_with_v6(
        setup_hint,
        vec![eth_v6.clone(), wlan_spare.clone()],
        Vec::new(),
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![
        WindowsPeerRouteProbe::Interface(3),
        WindowsPeerRouteProbe::Unresolved,
    ]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_unresolved_peer, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );

    // 3. Dual default routes (Wired IPv4 + Wireless IPv6, or equal-metric IPv4) on local platform -> Wireless!
    let snap_dual_default = UplinkProtectionSnapshot::build_with_v6(
        UplinkHint::local_platform(),
        vec![eth_v6.clone(), wlan_primary.clone(), wlan_spare.clone()],
        vec![DefaultRouteEntry {
            if_index: 3,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }],
        vec![DefaultRouteV6Entry {
            if_index: 7,
            next_hop: "fe80::1".parse::<Ipv6Addr>().unwrap(),
            route_metric: 0,
            interface_metric: 25,
        }],
        None,
    );
    assert_eq!(
        classify_windows_primary_uplink(&snap_dual_default, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );

    // 4. Loopback platform peer falls back to default internet routes:
    //    - Wired default route -> Wired
    //    - Wireless default route -> Wireless
    //    - No default route -> Unknown
    let loopback_hint = UplinkHint {
        platform_local_addr: Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 51000)),
        platform_peer_addrs: vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 18088)],
        ..UplinkHint::default()
    };
    let snap_lb_wired = UplinkProtectionSnapshot::build_with_v6(
        loopback_hint.clone(),
        vec![eth_v6.clone(), wlan_spare.clone()],
        vec![DefaultRouteEntry {
            if_index: 3,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }],
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![WindowsPeerRouteProbe::LocalHost]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_lb_wired, &HashSet::new()),
        PrimaryUplinkKind::Wired
    );

    let snap_lb_wifi = UplinkProtectionSnapshot::build_with_v6(
        loopback_hint.clone(),
        vec![wlan_primary, wlan_spare.clone()],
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

    let snap_lb_none = UplinkProtectionSnapshot::build_with_v6(
        loopback_hint,
        vec![eth_v6, wlan_spare],
        Vec::new(),
        Vec::new(),
        None,
    )
    .with_peer_route_probes(vec![WindowsPeerRouteProbe::LocalHost]);
    assert_eq!(
        classify_windows_primary_uplink(&snap_lb_none, &HashSet::new()),
        PrimaryUplinkKind::Unknown
    );
}

#[cfg(target_os = "linux")]
#[test]
fn b5_linux_live_netlink_routes_override_stale_wired_ip_and_enforce_dual_default_and_loopback() {
    use crate::wifi::linux::nm::{
        NM_DEVICE_STATE_ACTIVATED, NM_DEVICE_TYPE_ETHERNET, NM_DEVICE_TYPE_WIFI,
    };
    use crate::wifi::linux::test_helpers::{
        LinuxDefaultRoute, LinuxDeviceSummary, LinuxLiveRouteSnapshot, LinuxPeerRouteOutcome,
        LinuxSysfsNicEvidence, classify_linux_primary_uplink_with_routes, empty_manager_snapshot,
    };

    let eth_up = LinuxDeviceSummary {
        path: "/org/freedesktop/NetworkManager/Devices/1".into(),
        device_type: NM_DEVICE_TYPE_ETHERNET,
        interface: "eth0".into(),
        if_index: Some(2),
        nm_state: NM_DEVICE_STATE_ACTIVATED,
        real: true,
        ipv4_addrs: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
        sysfs_evidence: Some(LinuxSysfsNicEvidence::proven_wired_for_tests("eth0")),
    };
    let wlan_up = LinuxDeviceSummary {
        path: "/org/freedesktop/NetworkManager/Devices/2".into(),
        device_type: NM_DEVICE_TYPE_WIFI,
        interface: "wlan0".into(),
        if_index: Some(3),
        nm_state: NM_DEVICE_STATE_ACTIVATED,
        real: true,
        ipv4_addrs: vec![Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 10), 24)],
        sysfs_evidence: None,
    };
    let snap = empty_manager_snapshot();

    // 1. Stale active wired `platform_local_ip` MUST NOT override a live kernel peer route going
    //    out `wlan0`!
    let stale_wired_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_addrs: vec![SocketAddr::new(
            IpAddr::V6("2001:db8::1".parse().unwrap()),
            443,
        )],
        ..UplinkHint::default()
    };
    let live_wifi_peer = LinuxLiveRouteSnapshot {
        peer_routes: vec![LinuxPeerRouteOutcome::Interface {
            if_index: 3,
            if_name: Some("wlan0".into()),
        }],
        default_routes: Vec::new(),
        sysfs_by_if: Default::default(),
    };
    assert_eq!(
        classify_linux_primary_uplink_with_routes(
            &snap,
            &[eth_up.clone(), wlan_up.clone()],
            Some(&stale_wired_hint),
            Some(&live_wifi_peer),
        ),
        PrimaryUplinkKind::Wireless
    );

    // 2. Dual default routes (wired IPv4 + wireless IPv6) under loopback platform peer -> Wireless.
    let live_loopback_dual = LinuxLiveRouteSnapshot {
        peer_routes: vec![LinuxPeerRouteOutcome::LocalHost],
        default_routes: vec![
            LinuxDefaultRoute {
                family_v6: false,
                if_index: 2,
                if_name: Some("eth0".into()),
                metric: 100,
                table: 254,
            },
            LinuxDefaultRoute {
                family_v6: true,
                if_index: 3,
                if_name: Some("wlan0".into()),
                metric: 600,
                table: 254,
            },
        ],
        sysfs_by_if: Default::default(),
    };
    assert_eq!(
        classify_linux_primary_uplink_with_routes(
            &snap,
            &[eth_up.clone(), wlan_up.clone()],
            None,
            Some(&live_loopback_dual),
        ),
        PrimaryUplinkKind::Wireless
    );

    // 3. Loopback platform peer with ONLY proven physical wired default route -> Wired.
    let live_loopback_wired = LinuxLiveRouteSnapshot {
        peer_routes: vec![LinuxPeerRouteOutcome::LocalHost],
        default_routes: vec![LinuxDefaultRoute {
            family_v6: false,
            if_index: 2,
            if_name: Some("eth0".into()),
            metric: 100,
            table: 254,
        }],
        sysfs_by_if: Default::default(),
    };
    assert_eq!(
        classify_linux_primary_uplink_with_routes(
            &snap,
            &[eth_up.clone(), wlan_up],
            None,
            Some(&live_loopback_wired),
        ),
        PrimaryUplinkKind::Wired
    );

    // 4. Ethernet-typed virtual NIC (missing/virtual sysfs proof) -> Unknown!
    let mut veth = eth_up;
    veth.sysfs_evidence = Some(LinuxSysfsNicEvidence {
        if_name: "eth0".into(),
        sysfs_real_path: Some("/sys/devices/virtual/net/eth0".into()),
        has_device_link: false,
        arphrd_type: Some(1),
        operstate: Some("up".into()),
        carrier: Some(1),
        ..Default::default()
    });
    assert_eq!(
        classify_linux_primary_uplink_with_routes(&snap, &[veth], None, Some(&live_loopback_wired),),
        PrimaryUplinkKind::Unknown
    );
}
