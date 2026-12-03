//! Regression and scenario tests for fail-closed primary-uplink protection on Windows
//! when uplink hints are empty, IPv4 default routes are absent, or only IPv6 default routes exist.

use super::*;
use crate::wifi::{
    WifiNicRole,
    windows_ip::{
        IF_TYPE_IEEE80211_CONST, Ipv4CidrSerde, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
        WindowsNicRestoreEntry, WindowsNicRestoreStore, enrich_uplink_hint_from_adapters,
    },
    windows_profile::{WLAN_STATE_CONNECTED, WLAN_STATE_DISCONNECTED},
};
use std::{
    collections::HashSet,
    fs,
    net::{Ipv4Addr, Ipv6Addr},
    sync::Mutex,
};

const PRIMARY_GUID: &str = "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}";
const SECONDARY_GUID: &str = "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Op {
    DisconnectWlan(String),
    DeleteDefaultRoutes(u32),
    RestoreIp(u32, String),
    RestoreDns(String),
}

struct TestWindowsOps {
    adapters: Vec<AdapterIpSnapshot>,
    default_routes_v4: Vec<DefaultRouteEntry>,
    default_routes_v6: Vec<DefaultRouteV6Entry>,
    best_platform_if: Option<u32>,
    ops: Mutex<Vec<Op>>,
}

impl TestWindowsOps {
    fn new(
        adapters: Vec<AdapterIpSnapshot>,
        default_routes_v4: Vec<DefaultRouteEntry>,
        default_routes_v6: Vec<DefaultRouteV6Entry>,
        best_platform_if: Option<u32>,
    ) -> Self {
        Self {
            adapters,
            default_routes_v4,
            default_routes_v6,
            best_platform_if,
            ops: Mutex::new(Vec::new()),
        }
    }

    fn recorded(&self) -> Vec<Op> {
        self.ops.lock().unwrap().clone()
    }
}

impl WindowsNicOps for TestWindowsOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        Ok(UplinkProtectionSnapshot::build_with_v6(
            hint.clone(),
            self.adapters.clone(),
            self.default_routes_v4.clone(),
            self.default_routes_v6.clone(),
            self.best_platform_if,
        ))
    }

    fn query_current_association(&self, _canonical_nic: &str) -> WindowsLiveAssociation {
        WindowsLiveAssociation::Associated {
            is_temporary_profile: true,
            profile_name: "lp-agent-wd-test-DIRECT-TEST".into(),
            ssid: "DIRECT-TEST".into(),
            bssid: None,
        }
    }

    fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()> {
        self.ops
            .lock()
            .unwrap()
            .push(Op::DisconnectWlan(canonical_nic.to_owned()));
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        self.ops
            .lock()
            .unwrap()
            .push(Op::DeleteDefaultRoutes(if_index));
    }

    fn restore_ip(
        &self,
        if_index: u32,
        canonical_nic: &str,
        _settings: &WindowsIpInterfaceSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.ops
            .lock()
            .unwrap()
            .push(Op::RestoreIp(if_index, canonical_nic.to_owned()));
        WindowsRestoreOpOutcome::Applied
    }

    fn restore_dns(
        &self,
        canonical_nic: &str,
        _settings: &WindowsDnsSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.ops
            .lock()
            .unwrap()
            .push(Op::RestoreDns(canonical_nic.to_owned()));
        WindowsRestoreOpOutcome::Applied
    }
}

fn mk_adapter(
    nic_id: &str,
    name: &str,
    if_index: u32,
    ipv6_if_index: u32,
    ip: Option<Ipv4Addr>,
    metric: u32,
) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: nic_id.to_owned(),
        friendly_name: name.to_owned(),
        description: format!("{name} Adapter"),
        if_index,
        ipv6_if_index,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: ip.is_some() || ipv6_if_index != 0,
        mac_address: Some("02:00:00:00:00:11".into()),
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
        ipv4_metric: metric,
        ipv6_metric: metric,
        ..AdapterIpSnapshot::default()
    }
}

fn mk_restore_entry(nic_id: &str, if_index: u32) -> WindowsNicRestoreEntry {
    WindowsNicRestoreEntry {
        nic_id: nic_id.to_owned(),
        if_index: Some(if_index),
        ip_interface: WindowsIpInterfaceSnapshot {
            use_automatic_metric: true,
            metric: 35,
            disable_default_routes: false,
        },
        dns: Some(WindowsDnsSnapshot {
            domain: None,
            name_server: Some(String::new()),
            search_list: None,
            registration_enabled: 1,
            register_adapter_name: 0,
            enable_llmnr: 1,
            query_adapter_name: 1,
            profile_name_server: None,
        }),
        profile_name: Some("lp-agent-wd-test-DIRECT-TEST".into()),
        ssid: Some("DIRECT-TEST".into()),
        bssid: None,
        restore_state: Default::default(),
        captured_at: 1_700_000_000,
    }
}

#[test]
fn empty_hint_and_no_default_route_refuses_active_ops_and_unregistered_writes() {
    let dir = std::env::temp_dir().join(format!("lp-win-e1-empty-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    let adapters = vec![
        mk_adapter(
            PRIMARY_GUID,
            "Wi-Fi",
            7,
            7,
            Some(Ipv4Addr::new(203, 0, 113, 10)),
            25,
        ),
        mk_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, 14, None, 50),
    ];
    let ops = TestWindowsOps::new(adapters, Vec::new(), Vec::new(), None);
    let cache = UplinkHintCache::new();
    let snap = ops.snapshot_uplink(&UplinkHint::default()).unwrap();

    assert!(!snap.has_primary_uplink_protection());

    // Enumeration fails closed so the pool will not select any NIC while uplink is unknown.
    let listed_secondary = snap.merge_wlan_interface(
        SECONDARY_GUID.to_owned(),
        "Wi-Fi 2 Adapter".into(),
        WLAN_STATE_DISCONNECTED,
        true,
        None,
    );
    assert!(listed_secondary.is_primary_uplink);
    assert_eq!(listed_secondary.role, WifiNicRole::UplinkProtected);

    // Active operations (scan, location probe, connect, post-DHCP mutation) MUST fail closed.
    assert!(matches!(
        guard_windows_scan(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_windows_location_probe(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_windows_connect(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        verify_post_dhcp_nic_not_protected(SECONDARY_GUID, 14, &UplinkHint::default()),
        Err(WifiError::PermissionDenied(_))
    ));

    // Unregistered NIC disconnect MUST fail closed even when marked agent-managed or rollback.
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);
    for (managed, rollback) in [(true, false), (false, true), (false, false)] {
        let disc = execute_guarded_disconnect(
            SECONDARY_GUID,
            Some(14),
            managed,
            rollback,
            WindowsExpectedAssociation::default(),
            None,
            &cache,
            &store,
            &permit,
            &ops,
        );
        assert!(
            matches!(disc, Err(WifiError::PermissionDenied(_))),
            "unregistered disconnect (managed={managed}, rollback={rollback}) must fail closed: {disc:?}"
        );
    }
    assert!(ops.recorded().is_empty());

    // Even when registered in wifi_nic_restore.json with no default route, BOTH disconnect and
    // startup recovery MUST fail closed with zero OS writes and preserve wifi_nic_restore.json
    // whenever primary-uplink protection evidence is absent (Blocking #4 tightening).
    store
        .record_if_absent(mk_restore_entry(SECONDARY_GUID, 14))
        .unwrap();
    let disc_reg = execute_guarded_disconnect(
        SECONDARY_GUID,
        Some(14),
        true,
        false,
        WindowsExpectedAssociation::default(),
        None,
        &cache,
        &store,
        &permit,
        &ops,
    );
    assert!(
        matches!(disc_reg, Err(WifiError::PermissionDenied(_))),
        "registered disconnect without primary-uplink evidence must fail closed: {disc_reg:?}"
    );
    assert!(ops.recorded().is_empty());
    assert!(store.exists());

    let rec_reg = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops);
    assert_eq!(rec_reg, Err(WifiError::UplinkUnknown));
    assert!(ops.recorded().is_empty());
    assert!(store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ipv6_only_default_route_protects_primary_uplink_and_allows_secondary() {
    let dir = std::env::temp_dir().join(format!("lp-win-e1-ipv6-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(mk_restore_entry(PRIMARY_GUID, 7))
        .unwrap();
    store
        .record_if_absent(mk_restore_entry(SECONDARY_GUID, 14))
        .unwrap();

    // Pure IPv6 primary uplink: IPv4 disabled (if_index = 0), IPv6 index = 27 carrying `::/0`.
    // UplinkHint is empty (as happens on native IPv6 WS or before WS connects).
    let adapters = vec![
        mk_adapter(PRIMARY_GUID, "Wi-Fi IPv6", 0, 27, None, 25),
        mk_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, 14, None, 50),
    ];
    let v6_routes = vec![DefaultRouteV6Entry {
        if_index: 27,
        next_hop: "fe80::1".parse::<Ipv6Addr>().unwrap(),
        route_metric: 0,
        interface_metric: 25,
    }];
    let ops = TestWindowsOps::new(adapters, Vec::new(), v6_routes, None);
    let cache = UplinkHintCache::new();
    cache.replace(&UplinkHint::local_platform());
    let snap = ops.snapshot_uplink(&UplinkHint::local_platform()).unwrap();

    assert!(snap.has_primary_uplink_protection());
    assert!(snap.protected_ifs.contains(&27));
    assert!(snap.protected_ids.contains(PRIMARY_GUID));

    let primary_info = snap.merge_wlan_interface(
        PRIMARY_GUID.to_owned(),
        "Wi-Fi IPv6 Adapter".into(),
        WLAN_STATE_CONNECTED,
        true,
        None,
    );
    assert!(primary_info.is_primary_uplink);
    assert_eq!(primary_info.role, WifiNicRole::UplinkProtected);

    let secondary_info = snap.merge_wlan_interface(
        SECONDARY_GUID.to_owned(),
        "Wi-Fi 2 Adapter".into(),
        WLAN_STATE_DISCONNECTED,
        true,
        None,
    );
    assert!(!secondary_info.is_primary_uplink);
    assert_eq!(secondary_info.role, WifiNicRole::Eligible);

    // Primary is refused across scan, location probe, connect, and even rollback disconnect.
    assert!(matches!(
        guard_windows_scan(PRIMARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_windows_location_probe(PRIMARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_windows_connect(PRIMARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);
    assert!(matches!(
        execute_guarded_disconnect(
            PRIMARY_GUID,
            Some(27),
            true,
            true,
            WindowsExpectedAssociation::default(),
            None,
            &cache,
            &store,
            &permit,
            &ops
        ),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(ops.recorded().is_empty());

    // Enriched hint preserves IPv6 protection for post-DHCP defense-in-depth.
    let enriched = enrich_uplink_hint_from_adapters(
        &UplinkHint::default(),
        &snap.protected_ifs,
        &snap.adapters,
    );
    assert!(matches!(
        verify_post_dhcp_nic_not_protected(PRIMARY_GUID, 27, &enriched),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(verify_post_dhcp_nic_not_protected(SECONDARY_GUID, 14, &enriched).is_ok());

    // Because PRIMARY_GUID is Wi-Fi (if_type 71), the LAN+WLAN gate refuses scan/probe/connect AND
    // startup recovery on SECONDARY_GUID with WirelessUplinkDisabled while preserving restore records.
    assert_eq!(
        guard_windows_scan(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        guard_windows_location_probe(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        guard_windows_connect(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert_eq!(
        execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops),
        Err(WifiError::WirelessUplinkDisabled)
    );
    assert!(ops.recorded().is_empty());
    assert!(store.get(PRIMARY_GUID).unwrap().is_some());
    assert!(store.get(SECONDARY_GUID).unwrap().is_some());

    // When the IPv6-only primary uplink is wired Ethernet, SECONDARY_GUID is recovered while
    // PRIMARY_GUID is skipped and preserved, so recover returns Err (Blocking #3).
    let eth_v6 =
        mk_adapter(PRIMARY_GUID, "Ethernet IPv6", 0, 27, None, 25).with_physical_wired_proof();
    let wired_v6_adapters = vec![
        eth_v6,
        mk_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, 14, None, 50),
    ];
    let wired_v6_routes = vec![DefaultRouteV6Entry {
        if_index: 27,
        next_hop: "fe80::1".parse::<Ipv6Addr>().unwrap(),
        route_metric: 0,
        interface_metric: 25,
    }];
    let snap_wired_v6 = UplinkProtectionSnapshot::build_with_v6(
        UplinkHint::local_platform(),
        wired_v6_adapters.clone(),
        Vec::new(),
        wired_v6_routes.clone(),
        None,
    );
    assert!(guard_windows_scan(SECONDARY_GUID, Ok(&snap_wired_v6)).is_ok());
    assert!(guard_windows_location_probe(SECONDARY_GUID, Ok(&snap_wired_v6)).is_ok());
    assert!(guard_windows_connect(SECONDARY_GUID, Ok(&snap_wired_v6)).is_ok());

    let ops_wired_v6 = TestWindowsOps::new(wired_v6_adapters, Vec::new(), wired_v6_routes, None);
    let rec_wired_v6 =
        execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops_wired_v6);
    assert!(
        matches!(rec_wired_v6, Err(WifiError::PermissionDenied(_))),
        "skipping PRIMARY_GUID record must return Err so retry flag stays set: {rec_wired_v6:?}"
    );
    assert_eq!(
        ops_wired_v6.recorded(),
        vec![
            Op::DisconnectWlan(SECONDARY_GUID.to_owned()),
            Op::RestoreIp(14, SECONDARY_GUID.to_owned()),
            Op::RestoreDns(SECONDARY_GUID.to_owned()),
        ]
    );
    assert!(store.get(PRIMARY_GUID).unwrap().is_some());
    assert!(store.get(SECONDARY_GUID).unwrap().is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn same_subnet_lan_best_route_and_loopback_hint_behave_fail_closed() {
    let wired_primary = mk_adapter(
        PRIMARY_GUID,
        "Ethernet",
        7,
        7,
        Some(Ipv4Addr::new(203, 0, 113, 10)),
        25,
    )
    .with_physical_wired_proof();
    let adapters = vec![
        wired_primary,
        mk_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, 14, None, 50),
    ];

    // 1. Same-subnet LAN without default route, identified via GetBestInterfaceEx -> Primary protected,
    //    Secondary allowed.
    let snap_best = UplinkProtectionSnapshot::build_with_v6(
        UplinkHint::default(),
        adapters.clone(),
        Vec::new(),
        Vec::new(),
        Some(7),
    );
    assert!(snap_best.has_primary_uplink_protection());
    assert!(matches!(
        guard_windows_connect(PRIMARY_GUID, Ok(&snap_best)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(guard_windows_connect(SECONDARY_GUID, Ok(&snap_best)).is_ok());

    // 1b. Reconnect gap after an IPv4 WS session on the same-subnet LAN: passing an empty hint
    //     retains the cached hint in UplinkHintCache, keeping Primary protected and Secondary usable.
    let cache = UplinkHintCache::new();
    let ws_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    cache.remember(&ws_hint);
    let reconnect_hint = cache.effective(Some(&UplinkHint::default()));
    let snap_reconnect = UplinkProtectionSnapshot::build_with_v6(
        reconnect_hint,
        adapters.clone(),
        Vec::new(),
        Vec::new(),
        None,
    );
    assert!(snap_reconnect.has_primary_uplink_protection());
    assert!(matches!(
        guard_windows_scan(PRIMARY_GUID, Ok(&snap_reconnect)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(guard_windows_scan(SECONDARY_GUID, Ok(&snap_reconnect)).is_ok());

    // 2. Loopback-only hint (e.g. local platform) without default routes or best_if -> fail-closed.
    let loopback_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::LOCALHOST),
        platform_peer_ip: Some(Ipv4Addr::LOCALHOST),
        ..Default::default()
    };
    let snap_loopback = UplinkProtectionSnapshot::build_with_v6(
        loopback_hint.clone(),
        adapters.clone(),
        Vec::new(),
        Vec::new(),
        None,
    );
    assert!(!snap_loopback.has_primary_uplink_protection());
    assert!(matches!(
        guard_windows_scan(SECONDARY_GUID, Ok(&snap_loopback)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_windows_connect(SECONDARY_GUID, Ok(&snap_loopback)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        verify_post_dhcp_nic_not_protected(SECONDARY_GUID, 14, &loopback_hint),
        Err(WifiError::PermissionDenied(_))
    ));

    // 3. Stale unmatched IPv4 hint with no default routes -> protected sets empty -> fail-closed.
    let stale_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 99)),
        ..Default::default()
    };
    let snap_stale =
        UplinkProtectionSnapshot::build_with_v6(stale_hint, adapters, Vec::new(), Vec::new(), None);
    assert!(!snap_stale.has_primary_uplink_protection());
    assert!(matches!(
        guard_windows_connect(SECONDARY_GUID, Ok(&snap_stale)),
        Err(WifiError::PermissionDenied(_))
    ));
}

#[test]
fn registered_nic_carrying_any_v4_or_v6_default_route_is_skipped_on_recover_and_refused_on_disconnect()
 {
    let dir = std::env::temp_dir().join(format!("lp-win-e1-defroute-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(mk_restore_entry(SECONDARY_GUID, 14))
        .unwrap();

    let wired_primary = mk_adapter(
        PRIMARY_GUID,
        "Ethernet",
        7,
        7,
        Some(Ipv4Addr::new(203, 0, 113, 10)),
        25,
    )
    .with_physical_wired_proof();
    let adapters = vec![
        wired_primary,
        // Secondary is NOT isolated (metric 50) and currently carries a higher-metric default route.
        mk_adapter(
            SECONDARY_GUID,
            "Wi-Fi 2",
            14,
            14,
            Some(Ipv4Addr::new(198, 51, 100, 20)),
            50,
        ),
    ];

    // Case A: Secondary carries a higher-metric IPv4 default route (primary has metric 25).
    let v4_routes = vec![
        DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        },
        DefaultRouteEntry {
            if_index: 14,
            next_hop: Ipv4Addr::new(198, 51, 100, 1),
            route_metric: 0,
            interface_metric: 50,
        },
    ];
    let ops_v4 = TestWindowsOps::new(adapters.clone(), v4_routes, Vec::new(), Some(7));
    let cache = UplinkHintCache::new();
    cache.replace(&UplinkHint::local_platform());
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);

    let disc_v4 = execute_guarded_disconnect(
        SECONDARY_GUID,
        Some(14),
        false,
        false,
        WindowsExpectedAssociation::default(),
        None,
        &cache,
        &store,
        &permit,
        &ops_v4,
    );
    assert!(matches!(disc_v4, Err(WifiError::PermissionDenied(_))));
    assert!(ops_v4.recorded().is_empty());
    assert!(store.get(SECONDARY_GUID).unwrap().is_some());

    let rec_v4 = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops_v4);
    assert!(matches!(rec_v4, Err(WifiError::PermissionDenied(_))));
    assert!(ops_v4.recorded().is_empty());
    assert!(store.get(SECONDARY_GUID).unwrap().is_some());

    // Case B: Secondary carries a higher-metric IPv6 default route -> refused even on rollback.
    let v6_routes = vec![
        DefaultRouteV6Entry {
            if_index: 7,
            next_hop: "fe80::1".parse::<Ipv6Addr>().unwrap(),
            route_metric: 0,
            interface_metric: 25,
        },
        DefaultRouteV6Entry {
            if_index: 14,
            next_hop: "fe80::2".parse::<Ipv6Addr>().unwrap(),
            route_metric: 0,
            interface_metric: 50,
        },
    ];
    let ops_v6 = TestWindowsOps::new(adapters, Vec::new(), v6_routes, None);
    let disc_v6 = execute_guarded_disconnect(
        SECONDARY_GUID,
        Some(14),
        true,
        true,
        WindowsExpectedAssociation::default(),
        None,
        &cache,
        &store,
        &permit,
        &ops_v6,
    );
    assert!(matches!(disc_v6, Err(WifiError::PermissionDenied(_))));
    assert!(ops_v6.recorded().is_empty());

    let rec_v6 = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops_v6);
    assert!(matches!(rec_v6, Err(WifiError::PermissionDenied(_))));
    assert!(ops_v6.recorded().is_empty());
    assert!(store.get(SECONDARY_GUID).unwrap().is_some());

    let _ = fs::remove_dir_all(&dir);
}
