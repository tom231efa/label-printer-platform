use super::*;
use crate::wifi::{
    WifiDisconnectOutcome,
    windows_ip::{
        IF_TYPE_IEEE80211_CONST, Ipv4CidrSerde, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
        WindowsNicRestoreEntry, WindowsNicRestoreStore,
    },
};
use std::{collections::HashSet, fs, net::Ipv4Addr, sync::Mutex};

const PRIMARY_GUID: &str = "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}";
const SECONDARY_GUID: &str = "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}";

#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordedOp {
    DisconnectWlan(String),
    DeleteDefaultRoutes(u32),
    RestoreIp(u32, String),
    RestoreDns(String),
}

struct FakeWindowsNicOps {
    snapshot_result: Mutex<WifiResult<UplinkProtectionSnapshot>>,
    observed_hints: Mutex<Vec<UplinkHint>>,
    ops: Mutex<Vec<RecordedOp>>,
}

impl FakeWindowsNicOps {
    fn failing(err: WifiError) -> Self {
        Self {
            snapshot_result: Mutex::new(Err(err)),
            observed_hints: Mutex::new(Vec::new()),
            ops: Mutex::new(Vec::new()),
        }
    }

    fn with_adapters_and_routes(
        adapters: Vec<AdapterIpSnapshot>,
        default_routes: Vec<DefaultRouteEntry>,
        best_platform_if: Option<u32>,
    ) -> DynamicFakeWindowsNicOps {
        DynamicFakeWindowsNicOps {
            adapters,
            default_routes,
            best_platform_if,
            observed_hints: Mutex::new(Vec::new()),
            ops: Mutex::new(Vec::new()),
        }
    }

    fn recorded_ops(&self) -> Vec<RecordedOp> {
        self.ops.lock().unwrap().clone()
    }
}

impl WindowsNicOps for FakeWindowsNicOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        self.observed_hints.lock().unwrap().push(hint.clone());
        self.snapshot_result.lock().unwrap().clone()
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
            .push(RecordedOp::DisconnectWlan(canonical_nic.to_owned()));
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        self.ops
            .lock()
            .unwrap()
            .push(RecordedOp::DeleteDefaultRoutes(if_index));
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
            .push(RecordedOp::RestoreIp(if_index, canonical_nic.to_owned()));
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
            .push(RecordedOp::RestoreDns(canonical_nic.to_owned()));
        WindowsRestoreOpOutcome::Applied
    }
}

struct DynamicFakeWindowsNicOps {
    adapters: Vec<AdapterIpSnapshot>,
    default_routes: Vec<DefaultRouteEntry>,
    best_platform_if: Option<u32>,
    observed_hints: Mutex<Vec<UplinkHint>>,
    ops: Mutex<Vec<RecordedOp>>,
}

impl DynamicFakeWindowsNicOps {
    fn recorded_ops(&self) -> Vec<RecordedOp> {
        self.ops.lock().unwrap().clone()
    }

    fn observed_hints(&self) -> Vec<UplinkHint> {
        self.observed_hints.lock().unwrap().clone()
    }
}

impl WindowsNicOps for DynamicFakeWindowsNicOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        self.observed_hints.lock().unwrap().push(hint.clone());
        Ok(UplinkProtectionSnapshot::build(
            hint.clone(),
            self.adapters.clone(),
            self.default_routes.clone(),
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
            .push(RecordedOp::DisconnectWlan(canonical_nic.to_owned()));
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        self.ops
            .lock()
            .unwrap()
            .push(RecordedOp::DeleteDefaultRoutes(if_index));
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
            .push(RecordedOp::RestoreIp(if_index, canonical_nic.to_owned()));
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
            .push(RecordedOp::RestoreDns(canonical_nic.to_owned()));
        WindowsRestoreOpOutcome::Applied
    }
}

fn sample_adapter(
    nic_id: &str,
    name: &str,
    if_index: u32,
    ip: Option<Ipv4Addr>,
    metric: u32,
) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: nic_id.to_owned(),
        friendly_name: name.to_owned(),
        description: format!("{name} Adapter"),
        if_index,
        ipv6_if_index: if_index,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: ip.is_some(),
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

fn sample_restore_entry(nic_id: &str, if_index: u32) -> WindowsNicRestoreEntry {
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
fn disconnect_fails_closed_on_uplink_snapshot_error_and_preserves_restore_file() {
    let dir = std::env::temp_dir().join(format!("lp-win-w01-disc-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(sample_restore_entry(SECONDARY_GUID, 14))
        .unwrap();

    let cache = UplinkHintCache::new();
    let ops = FakeWindowsNicOps::failing(WifiError::Io("GetIpForwardTable2 failed".into()));
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);

    let res = execute_guarded_disconnect(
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
        matches!(res, Err(WifiError::Io(_))),
        "expected fail-closed Err when uplink snapshot fails, got {res:?}"
    );
    assert!(
        ops.recorded_ops().is_empty(),
        "no OS NIC writes may occur on snapshot error: {:?}",
        ops.recorded_ops()
    );
    assert!(
        store.exists(),
        "restore snapshot file must remain intact for later retry"
    );
    assert!(store.get(SECONDARY_GUID).unwrap().is_some());

    // Even in-flight connect rollback MUST fail closed when uplink snapshot fails.
    let rb_res = execute_guarded_disconnect(
        SECONDARY_GUID,
        Some(14),
        false,
        true,
        WindowsExpectedAssociation::default(),
        None,
        &cache,
        &store,
        &permit,
        &ops,
    );
    assert!(matches!(rb_res, Err(WifiError::Io(_))));
    assert!(ops.recorded_ops().is_empty());
    assert!(store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn recover_fails_closed_on_uplink_snapshot_error_and_preserves_restore_file() {
    let dir = std::env::temp_dir().join(format!("lp-win-w01-rec-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(sample_restore_entry(SECONDARY_GUID, 14))
        .unwrap();

    let cache = UplinkHintCache::new();
    let ops = FakeWindowsNicOps::failing(WifiError::Io("GetAdaptersAddresses failed".into()));
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);

    let res = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops);
    assert!(
        matches!(res, Err(WifiError::Io(_))),
        "expected fail-closed Err on recover when uplink snapshot fails, got {res:?}"
    );
    assert!(
        ops.recorded_ops().is_empty(),
        "no OS NIC writes may occur on recover snapshot error: {:?}",
        ops.recorded_ops()
    );
    assert!(
        store.exists(),
        "restore file must be preserved when recover cannot verify primary uplink"
    );
    assert_eq!(store.list_entries().unwrap().len(), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn remembered_uplink_hint_protects_scan_disconnect_and_recover_without_default_route() {
    let dir = std::env::temp_dir().join(format!("lp-win-w01-hint-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(sample_restore_entry(PRIMARY_GUID, 7))
        .unwrap();

    // Host has NO default route (e.g. isolated LAN), so ONLY the remembered platform WS local IP
    // identifies PRIMARY_GUID as the primary uplink.
    let adapters = vec![
        sample_adapter(
            PRIMARY_GUID,
            "Wi-Fi",
            7,
            Some(Ipv4Addr::new(203, 0, 113, 10)),
            25,
        ),
        sample_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, None, 50),
    ];
    let ops = FakeWindowsNicOps::with_adapters_and_routes(adapters, Vec::new(), None);
    let cache = UplinkHintCache::new();
    let ws_hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    cache.remember(&ws_hint);
    // An empty hint later must NOT wipe out the remembered non-empty hint.
    assert_eq!(cache.effective(Some(&UplinkHint::default())), ws_hint);

    // Scan guard must refuse PRIMARY_GUID using the remembered hint; because PRIMARY_GUID is Wi-Fi,
    // SECONDARY_GUID is also refused with WirelessUplinkDisabled under the LAN+WLAN gate.
    let snap = ops.snapshot_uplink(&cache.effective(None)).unwrap();
    assert!(matches!(
        guard_windows_scan(PRIMARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(matches!(
        guard_windows_location_probe(PRIMARY_GUID, Ok(&snap)),
        Err(WifiError::PermissionDenied(_))
    ));
    assert_eq!(
        guard_windows_scan(SECONDARY_GUID, Ok(&snap)),
        Err(WifiError::WirelessUplinkDisabled)
    );

    // When the remembered WS uplink is wired Ethernet, SECONDARY_GUID is allowed while PRIMARY_GUID
    // remains protected.
    let wired_primary = sample_adapter(
        PRIMARY_GUID,
        "Ethernet",
        7,
        Some(Ipv4Addr::new(203, 0, 113, 10)),
        25,
    )
    .with_physical_wired_proof();
    let wired_ops = FakeWindowsNicOps::with_adapters_and_routes(
        vec![
            wired_primary,
            sample_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, None, 50),
        ],
        Vec::new(),
        None,
    );
    let wired_snap = wired_ops.snapshot_uplink(&cache.effective(None)).unwrap();
    assert!(guard_windows_scan(SECONDARY_GUID, Ok(&wired_snap)).is_ok());

    // Disconnect must reuse the remembered hint and refuse PRIMARY_GUID without touching it.
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);
    let disc = execute_guarded_disconnect(
        PRIMARY_GUID,
        Some(7),
        false,
        false,
        WindowsExpectedAssociation::default(),
        None,
        &cache,
        &store,
        &permit,
        &ops,
    );
    assert!(
        matches!(disc, Err(WifiError::PermissionDenied(_))),
        "expected PermissionDenied for remembered WS uplink, got {disc:?}"
    );
    assert!(ops.recorded_ops().is_empty());
    assert_eq!(
        ops.observed_hints().last().unwrap().platform_local_ip,
        Some(Ipv4Addr::new(203, 0, 113, 10))
    );

    // Recover under wireless primary uplink must refuse with WirelessUplinkDisabled, perform zero
    // OS writes, and preserve the restore file.
    let rec_wireless = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops);
    assert_eq!(rec_wireless, Err(WifiError::WirelessUplinkDisabled));
    assert!(
        ops.recorded_ops().is_empty(),
        "recover must perform zero OS writes under wireless uplink: {:?}",
        ops.recorded_ops()
    );
    assert!(store.exists());

    // Under wired primary uplink, recover skips PRIMARY_GUID (identified by remembered hint) and
    // MUST return Err so retry markers and the restore file are preserved (Blocking #3).
    let rec_wired = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &wired_ops);
    assert!(
        matches!(rec_wired, Err(WifiError::PermissionDenied(_))),
        "skipping any protected restore record must return Err, got: {rec_wired:?}"
    );
    assert!(
        wired_ops.recorded_ops().is_empty(),
        "recover must skip primary uplink identified by remembered hint: {:?}",
        wired_ops.recorded_ops()
    );
    assert!(store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scan_connect_and_post_dhcp_guards_fail_closed_and_allow_colliding_secondary_rollback() {
    let dir = std::env::temp_dir().join(format!("lp-win-w01-rb-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(sample_restore_entry(SECONDARY_GUID, 14))
        .unwrap();

    // Error propagation on scan/connect/location probe.
    let err = WifiError::Io("iphlpapi failed".into());
    assert!(matches!(
        guard_windows_scan(SECONDARY_GUID, Err(err.clone())),
        Err(WifiError::Io(_))
    ));
    assert!(matches!(
        guard_windows_connect(SECONDARY_GUID, Err(err.clone())),
        Err(WifiError::Io(_))
    ));
    assert!(matches!(
        guard_windows_location_probe(SECONDARY_GUID, Err(err)),
        Err(WifiError::Io(_))
    ));

    // ExactLocalIpConflict rollback: PRIMARY_GUID (if 7) and colliding SECONDARY_GUID (if 14,
    // isolated metric 9999) both hold 198.51.100.10. Rollback must unwind SECONDARY_GUID cleanly
    // while refusing PRIMARY_GUID.
    let primary_ip = Ipv4Addr::new(198, 51, 100, 10);
    let adapters = vec![
        sample_adapter(PRIMARY_GUID, "Wi-Fi", 7, Some(primary_ip), 25),
        sample_adapter(
            SECONDARY_GUID,
            "Wi-Fi 2",
            14,
            Some(primary_ip),
            ISOLATED_INTERFACE_METRIC,
        ),
    ];
    let routes = vec![DefaultRouteEntry {
        if_index: 7,
        next_hop: Ipv4Addr::new(198, 51, 100, 1),
        route_metric: 0,
        interface_metric: 25,
    }];
    let ops = FakeWindowsNicOps::with_adapters_and_routes(adapters, routes, Some(7));
    let cache = UplinkHintCache::new();
    let hint = UplinkHint {
        platform_local_ip: Some(primary_ip),
        protected_if_indices: vec![7],
        ..Default::default()
    };
    cache.remember(&hint);

    assert!(matches!(
        verify_post_dhcp_nic_not_protected(PRIMARY_GUID, 7, &hint),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(verify_post_dhcp_nic_not_protected(SECONDARY_GUID, 14, &hint).is_ok());

    // Even with `in_flight_rollback = true`, PRIMARY_GUID is still protected and refused!
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);
    assert!(matches!(
        execute_guarded_disconnect(
            PRIMARY_GUID,
            Some(7),
            false,
            true,
            WindowsExpectedAssociation::default(),
            Some(&hint),
            &cache,
            &store,
            &permit,
            &ops,
        ),
        Err(WifiError::PermissionDenied(_))
    ));
    assert!(ops.recorded_ops().is_empty());

    // Colliding SECONDARY_GUID rolls back cleanly and removes its restore entry.
    let did = execute_guarded_disconnect(
        SECONDARY_GUID,
        Some(14),
        false,
        true,
        WindowsExpectedAssociation::default(),
        Some(&hint),
        &cache,
        &store,
        &permit,
        &ops,
    )
    .unwrap();
    assert_eq!(did, WifiDisconnectOutcome::Cleaned);
    assert_eq!(
        ops.recorded_ops(),
        vec![
            RecordedOp::DisconnectWlan(SECONDARY_GUID.to_owned()),
            RecordedOp::DeleteDefaultRoutes(14),
            RecordedOp::RestoreIp(14, SECONDARY_GUID.to_owned()),
            RecordedOp::RestoreDns(SECONDARY_GUID.to_owned()),
        ]
    );
    assert!(!store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_restore_file_quarantines_without_touching_uncertain_nics_on_recover_and_disconnect() {
    let dir = std::env::temp_dir().join(format!("lp-win-w08-guard-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let store = WindowsNicRestoreStore::new(&dir);
    let adapters = vec![
        sample_adapter(
            PRIMARY_GUID,
            "Wi-Fi",
            7,
            Some(Ipv4Addr::new(203, 0, 113, 10)),
            25,
        ),
        sample_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, None, 50),
    ];
    let routes = vec![DefaultRouteEntry {
        if_index: 7,
        next_hop: Ipv4Addr::new(203, 0, 113, 1),
        route_metric: 0,
        interface_metric: 25,
    }];
    let ops = FakeWindowsNicOps::with_adapters_and_routes(adapters, routes, Some(7));
    let cache = UplinkHintCache::new();

    // 1. Startup recovery with corrupt restore file: quarantines file, touches ZERO NICs, and
    //    reports explicit unfinished error (NEVER Cleaned).
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);
    fs::write(store.file_path(), b"{broken-restore-file").unwrap();
    let rec_err = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops)
        .expect_err("recover must quarantine corrupt restore file and report unfinished");
    assert!(matches!(rec_err, WifiError::Io(_)));
    assert!(ops.recorded_ops().is_empty());
    assert!(!store.exists());

    // 2. Disconnect on an NIC with uncertain ownership after corrupt restore file:
    //    quarantines file, touches ZERO NICs, and reports explicit unfinished error.
    fs::write(store.file_path(), b"{broken-restore-file-2").unwrap();
    let disc_err = execute_guarded_disconnect(
        SECONDARY_GUID,
        Some(14),
        false,
        false,
        WindowsExpectedAssociation::default(),
        None,
        &cache,
        &store,
        &permit,
        &ops,
    )
    .expect_err("disconnect must quarantine corrupt file and report unfinished");
    assert!(matches!(disc_err, WifiError::Io(_)));
    assert!(ops.recorded_ops().is_empty());
    assert!(!store.exists());

    // 3. Disconnect on a known in-process agent-managed NIC with corrupt restore file:
    //    quarantines file, disconnects WLAN + clears default route, does NOT apply unknown IP/DNS,
    //    and reports explicit unfinished error because baseline IP/DNS could not be restored.
    fs::write(store.file_path(), b"{broken-restore-file-3").unwrap();
    let managed_err = execute_guarded_disconnect(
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
    )
    .expect_err(
        "managed disconnect must report unfinished when corrupt baseline cannot be restored",
    );
    assert!(matches!(managed_err, WifiError::Io(_)));
    assert_eq!(
        ops.recorded_ops(),
        vec![
            RecordedOp::DisconnectWlan(SECONDARY_GUID.to_owned()),
            RecordedOp::DeleteDefaultRoutes(14),
        ]
    );
    assert!(!store.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn failed_wlan_disconnect_preserves_restore_file_on_disconnect_and_recover() {
    struct FailingDisconnectOps {
        inner: DynamicFakeWindowsNicOps,
    }
    impl WindowsNicOps for FailingDisconnectOps {
        fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
            self.inner.snapshot_uplink(hint)
        }
        fn query_current_association(&self, canonical_nic: &str) -> WindowsLiveAssociation {
            self.inner.query_current_association(canonical_nic)
        }
        fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()> {
            let _ = self.inner.disconnect_wlan(canonical_nic);
            Err(WifiError::Io("WlanDisconnect failed".into()))
        }
        fn delete_default_routes(&self, if_index: u32) {
            self.inner.delete_default_routes(if_index);
        }
        fn restore_ip(
            &self,
            if_index: u32,
            canonical_nic: &str,
            settings: &WindowsIpInterfaceSnapshot,
        ) -> WindowsRestoreOpOutcome {
            self.inner.restore_ip(if_index, canonical_nic, settings)
        }
        fn restore_dns(
            &self,
            canonical_nic: &str,
            settings: &WindowsDnsSnapshot,
        ) -> WindowsRestoreOpOutcome {
            self.inner.restore_dns(canonical_nic, settings)
        }
    }

    let dir = std::env::temp_dir().join(format!("lp-win-disc-fail-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(sample_restore_entry(SECONDARY_GUID, 14))
        .unwrap();

    let wired_primary = sample_adapter(
        PRIMARY_GUID,
        "Ethernet",
        7,
        Some(Ipv4Addr::new(203, 0, 113, 10)),
        25,
    )
    .with_physical_wired_proof();
    let ops = FailingDisconnectOps {
        inner: FakeWindowsNicOps::with_adapters_and_routes(
            vec![
                wired_primary,
                sample_adapter(SECONDARY_GUID, "Wi-Fi 2", 14, None, 50),
            ],
            vec![DefaultRouteEntry {
                if_index: 7,
                next_hop: Ipv4Addr::new(203, 0, 113, 1),
                route_metric: 0,
                interface_metric: 25,
            }],
            Some(7),
        ),
    };
    let cache = UplinkHintCache::new();
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);

    let disc = execute_guarded_disconnect(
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
    assert!(matches!(disc, Err(WifiError::Io(_))));
    assert!(
        store.exists(),
        "failed WlanDisconnect must preserve wifi_nic_restore.json for retry"
    );

    let rec = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, &ops);
    assert!(matches!(rec, Err(WifiError::Io(_))));
    assert!(
        store.exists(),
        "failed WlanDisconnect during recover must preserve wifi_nic_restore.json for retry"
    );

    let _ = fs::remove_dir_all(&dir);
}
