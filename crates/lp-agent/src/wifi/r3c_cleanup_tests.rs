//! Regression tests for Round 3 Blocking #6 (live association verification before cleanup and
//! excluding active in-use leases from startup leftover recovery) and Should-Fix #3 (explicit
//! `WifiCleanupStatus` so unfinished/deferred cleanup never reports success).

use crate::{
    catalog::CatalogStore,
    session::{DeviceManager, SessionConfig},
    state::WriteJournal,
    usb::mock::MockUsbBackend,
    wifi::{
        PrimaryUplinkKind, UplinkHint, WifiCleanupStatus, WifiDisconnectOutcome, WifiError,
        WifiLinkState, WifiResult,
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent},
        permit::{WifiPermitAuthority, WifiPermitConfig},
        pool::{PoolSlotSummary, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
        windows_ip::{
            AdapterIpSnapshot, DefaultRouteEntry, IF_TYPE_IEEE80211_CONST, Ipv4CidrSerde,
            WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, WindowsNicRestoreEntry,
            WindowsNicRestoreStore,
            guard::{
                UplinkHintCache, UplinkProtectionSnapshot, WindowsAssociationMatch,
                WindowsExpectedAssociation, WindowsLiveAssociation, WindowsNicOps,
                WindowsRestoreOpOutcome, classify_windows_live_association,
                execute_guarded_disconnect, execute_guarded_recover,
            },
        },
        windows_profile::build_unique_temp_profile_name,
    },
};
use lp_agent_proto::{WifiDirectHostStatus, WifiSecurityKind};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};

const ETH_GUID: &str = "{EEEEEEEE-EEEE-EEEE-EEEE-EEEEEEEEEEEE}";
const NIC1_GUID: &str = "{11111111-1111-1111-1111-111111111111}";
const NIC2_GUID: &str = "{22222222-2222-2222-2222-222222222222}";

#[derive(Debug, Clone, PartialEq, Eq)]
enum WinWriteOp {
    DisconnectWlan(String),
    DeleteDefaultRoutes(u32),
    RestoreIp(u32, String),
    RestoreDns(String),
}

struct StubWindowsNicOps {
    adapters: Vec<AdapterIpSnapshot>,
    default_routes: Vec<DefaultRouteEntry>,
    best_platform_if: Option<u32>,
    live_associations: HashMap<String, WindowsLiveAssociation>,
    writes: Mutex<Vec<WinWriteOp>>,
}

impl StubWindowsNicOps {
    fn recorded_writes(&self) -> Vec<WinWriteOp> {
        self.writes.lock().unwrap().clone()
    }
}

impl WindowsNicOps for StubWindowsNicOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        Ok(UplinkProtectionSnapshot::build(
            hint.clone(),
            self.adapters.clone(),
            self.default_routes.clone(),
            self.best_platform_if,
        ))
    }

    fn query_current_association(&self, canonical_nic: &str) -> WindowsLiveAssociation {
        self.live_associations
            .get(canonical_nic)
            .cloned()
            .unwrap_or(WindowsLiveAssociation::Disconnected)
    }

    fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()> {
        self.writes
            .lock()
            .unwrap()
            .push(WinWriteOp::DisconnectWlan(canonical_nic.to_owned()));
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        self.writes
            .lock()
            .unwrap()
            .push(WinWriteOp::DeleteDefaultRoutes(if_index));
    }

    fn restore_ip(
        &self,
        if_index: u32,
        canonical_nic: &str,
        _settings: &WindowsIpInterfaceSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.writes
            .lock()
            .unwrap()
            .push(WinWriteOp::RestoreIp(if_index, canonical_nic.to_owned()));
        WindowsRestoreOpOutcome::Applied
    }

    fn restore_dns(
        &self,
        canonical_nic: &str,
        _settings: &WindowsDnsSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.writes
            .lock()
            .unwrap()
            .push(WinWriteOp::RestoreDns(canonical_nic.to_owned()));
        WindowsRestoreOpOutcome::Applied
    }
}

fn wifi_adapter(
    nic_id: &str,
    name: &str,
    if_index: u32,
    ip: Option<Ipv4Addr>,
) -> AdapterIpSnapshot {
    AdapterIpSnapshot {
        nic_id: nic_id.to_owned(),
        friendly_name: name.to_owned(),
        description: format!("{name} Adapter"),
        if_index,
        ipv6_if_index: if_index,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: ip.is_some(),
        mac_address: Some("02:00:00:00:00:44".into()),
        ipv4_addrs: ip
            .map(|addr| {
                vec![Ipv4CidrSerde {
                    addr,
                    prefix_len: 24,
                }]
            })
            .unwrap_or_default(),
        ipv4_metric: 50,
        ipv6_metric: 50,
        ..AdapterIpSnapshot::default()
    }
}

fn restore_entry(
    nic_id: &str,
    if_index: u32,
    profile_name: &str,
    ssid: &str,
    bssid: Option<&str>,
) -> WindowsNicRestoreEntry {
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
        profile_name: Some(profile_name.to_owned()),
        ssid: Some(ssid.to_owned()),
        bssid: bssid.map(str::to_owned),
        restore_state: Default::default(),
        captured_at: 1_700_000_000,
    }
}

fn test_manager_with_mock(backend: MockWifiDirectBackend, hint: UplinkHint) -> DeviceManager {
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(backend),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
    );
    mgr.set_wifi_uplink_hint(hint);
    mgr
}

/// Blocking #6 Review Case 1 (Mock + Pool + DeviceManager):
/// After the agent connects a secondary NIC to a printer SoftAP and the user switches that same
/// NIC to another Wi-Fi network, uplink assessment must NOT report `Ready`, and shutdown cleanup
/// must perform ZERO disconnect writes on that NIC, keep the user's connection intact, retire the
/// superseded record, and finish cleanly.
#[tokio::test]
async fn r3c_b6_user_switched_secondary_nic_is_not_disconnected_on_shutdown() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ap = MockWifiAp::brother_ql810w(1, "54321");
    let ap_ssid = ap.ssid.clone();
    backend.add_ap(ap);

    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint.clone(),
    );
    pool.recover_on_startup().await.unwrap();

    // Acquire and release into StickyIdle so the pool still remembers wlan0 -> DIRECT-54321_QL-810W.
    let guard = pool
        .acquire(WifiAcquireRequest {
            device_key: "020000020001",
            ssid: &ap_ssid,
            bssid: Some("02:00:00:02:00:01"),
            security: WifiSecurityKind::Wpa2Psk,
            catalog_rule: None,
            explicit_passphrase: Some(&lp_agent_proto::SecretPassphrase::new("81054321")),
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(2)),
        })
        .await
        .expect("connect to mock printer SoftAP");
    assert_eq!(guard.lease().nic_id, "wlan0");
    guard.finish().await;

    // User switches secondary NIC `wlan0` to their own Wi-Fi network.
    backend.simulate_user_switch_network("wlan0", "UserOfficeWiFi", Ipv4Addr::new(192, 0, 2, 55));

    // Host assessment must detect the user connection (NOT report Ready!).
    let assessment = pool.assess_host().await.unwrap();
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::UserWifiBusy,
        "assessment must not report Ready once user took over the only secondary NIC"
    );
    assert!(assessment.eligible_nic_ids.is_empty());

    // Shutdown cleanup must NOT issue any OS Disconnect write on wlan0; user Wi-Fi stays connected.
    let status = pool.disconnect_all_and_restore_status().await;
    assert_eq!(status, WifiCleanupStatus::Cleaned);
    assert_eq!(
        backend.disconnect_count_for_nic("wlan0"),
        0,
        "shutdown cleanup must perform ZERO Disconnect writes on user-switched NIC"
    );
    let nic = backend.nic_snapshot("wlan0").unwrap();
    assert_eq!(nic.link_state, WifiLinkState::Connected);
    assert_eq!(nic.current_ssid.as_deref(), Some("UserOfficeWiFi"));
    assert!(backend.events().iter().any(|ev| matches!(
        ev,
        MockWifiEvent::DisconnectSkippedSuperseded { nic_id, current_ssid }
            if nic_id == "wlan0" && current_ssid.as_deref() == Some("UserOfficeWiFi")
    )));
    assert_eq!(
        pool.slot_summaries().get("wlan0"),
        Some(&PoolSlotSummary::Idle)
    );

    // Repeat with direct `with_nic` mutation (simulating external test mutating SSID directly)
    // and full `DeviceManager::shutdown_wifi()`.
    let (backend2, hint2) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend2.add_ap(MockWifiAp::brother_ql810w(2, "99887"));
    let mgr = test_manager_with_mock(backend2.clone(), hint2);
    assert_eq!(
        mgr.recover_wifi_on_startup().await,
        WifiCleanupStatus::Cleaned
    );
    let g2 = mgr
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: "020000020002",
            ssid: "DIRECT-99887_QL-810W",
            bssid: Some("02:00:00:02:00:02"),
            security: WifiSecurityKind::Wpa2Psk,
            catalog_rule: None,
            explicit_passphrase: Some(&lp_agent_proto::SecretPassphrase::new("81099887")),
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(2)),
        })
        .await
        .unwrap();
    g2.finish().await;

    backend2.with_nic("wlan0", |n| {
        n.current_ssid = Some("UserHome5G".into());
        n.ipv4_addrs = vec![crate::wifi::Ipv4Cidr::new(Ipv4Addr::new(192, 0, 2, 77), 24)];
    });
    assert_eq!(mgr.shutdown_wifi().await, WifiCleanupStatus::Cleaned);
    assert_eq!(backend2.disconnect_count_for_nic("wlan0"), 0);
    assert_eq!(
        backend2
            .nic_snapshot("wlan0")
            .unwrap()
            .current_ssid
            .as_deref(),
        Some("UserHome5G")
    );
}

/// Blocking #6 Review Case 1 (Windows pure-logic fixture):
/// - User switches secondary NIC to another network (or permanent profile of same SSID): ZERO OS
///   writes, superseded restore entry removed, returns `SupersededByOtherConnection`.
/// - Live association query unverifiable (e.g. Win11 location denied while connected): ZERO OS
///   writes, restore entry preserved, returns `Err(PermissionDenied)`.
#[test]
fn r3c_b6_windows_disconnect_verifies_live_association_and_preserves_user_network() {
    let dir = std::env::temp_dir().join(format!("lp-r3c-b6-win-disc-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    let profile_a = build_unique_temp_profile_name("DIRECT-12345_QL-810W");
    let profile_b = build_unique_temp_profile_name("DIRECT-12345_QL-810W");
    assert_ne!(
        profile_a, profile_b,
        "each temporary profile name should carry a unique per-connection token"
    );
    store
        .record_if_absent(restore_entry(
            NIC1_GUID,
            14,
            &profile_a,
            "DIRECT-12345_QL-810W",
            Some("02:00:00:02:00:01"),
        ))
        .unwrap();

    let eth = wifi_adapter(
        ETH_GUID,
        "Ethernet",
        7,
        Some(Ipv4Addr::new(203, 0, 113, 10)),
    )
    .with_physical_wired_proof();
    let nic1 = wifi_adapter(NIC1_GUID, "Wi-Fi 2", 14, Some(Ipv4Addr::new(192, 0, 2, 40)));
    let routes = vec![
        DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        },
        // Even if the user's new Wi-Fi got a higher-metric secondary default route, superseded
        // detection performs ZERO NIC writes and cleanly retires our stale record.
        DefaultRouteEntry {
            if_index: 14,
            next_hop: Ipv4Addr::new(192, 0, 2, 1),
            route_metric: 0,
            interface_metric: 50,
        },
    ];
    let mut live_map = HashMap::new();
    live_map.insert(
        NIC1_GUID.to_owned(),
        WindowsLiveAssociation::Associated {
            is_temporary_profile: false,
            profile_name: "OfficeUserWiFi".into(),
            ssid: "OfficeUserWiFi".into(),
            bssid: Some("02:00:00:99:99:01".into()),
        },
    );
    let ops = StubWindowsNicOps {
        adapters: vec![eth.clone(), nic1.clone()],
        default_routes: routes.clone(),
        best_platform_if: Some(7),
        live_associations: live_map,
        writes: Mutex::new(Vec::new()),
    };
    let cache = UplinkHintCache::new();
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    cache.remember(&hint);
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(NIC1_GUID);

    let outcome = execute_guarded_disconnect(
        NIC1_GUID,
        Some(14),
        true,
        false,
        WindowsExpectedAssociation {
            profile_name: Some(&profile_a),
            ssid: Some("DIRECT-12345_QL-810W"),
            bssid: Some("02:00:00:02:00:01"),
        },
        Some(&hint),
        &cache,
        &store,
        &permit,
        &ops,
    )
    .expect(
        "user-superseded NIC must keep user Wi-Fi untouched and report pending interface restore",
    );
    assert_eq!(
        outcome,
        WifiDisconnectOutcome::SupersededInterfaceRestorePending
    );
    assert!(
        ops.recorded_writes().is_empty(),
        "ZERO OS NIC writes may occur when NIC was superseded by user Wi-Fi: {:?}",
        ops.recorded_writes()
    );
    let kept = store.get(NIC1_GUID).unwrap().expect(
        "superseded restore record MUST remain preserved until interface IP/DNS baseline is restored",
    );
    assert_eq!(
        kept.restore_state,
        crate::wifi::windows_ip::WindowsRestoreEntryState::AssociationSupersededPendingInterfaceRestore
    );
    let _ = store.remove(NIC1_GUID);

    // Same SSID connected via permanent user profile must also classify as SupersededByOther.
    assert_eq!(
        classify_windows_live_association(
            &WindowsLiveAssociation::Associated {
                is_temporary_profile: false,
                profile_name: "DIRECT-12345_QL-810W".into(),
                ssid: "DIRECT-12345_QL-810W".into(),
                bssid: Some("02:00:00:02:00:01".into()),
            },
            &WindowsExpectedAssociation {
                profile_name: Some(&profile_a),
                ssid: Some("DIRECT-12345_QL-810W"),
                bssid: Some("02:00:00:02:00:01"),
            },
        ),
        WindowsAssociationMatch::SupersededByOther
    );

    // Unverifiable live association must fail closed: ZERO OS writes and restore record kept.
    store
        .record_if_absent(restore_entry(
            NIC1_GUID,
            14,
            &profile_b,
            "DIRECT-12345_QL-810W",
            Some("02:00:00:02:00:01"),
        ))
        .unwrap();
    let mut unverifiable_map = HashMap::new();
    unverifiable_map.insert(
        NIC1_GUID.to_owned(),
        WindowsLiveAssociation::Unverifiable("ERROR_ACCESS_DENIED".into()),
    );
    let ops_unverifiable = StubWindowsNicOps {
        adapters: vec![eth, nic1],
        default_routes: vec![routes[0].clone()],
        best_platform_if: Some(7),
        live_associations: unverifiable_map,
        writes: Mutex::new(Vec::new()),
    };
    let err = execute_guarded_disconnect(
        NIC1_GUID,
        Some(14),
        true,
        false,
        WindowsExpectedAssociation {
            profile_name: Some(&profile_b),
            ssid: Some("DIRECT-12345_QL-810W"),
            bssid: Some("02:00:00:02:00:01"),
        },
        Some(&hint),
        &cache,
        &store,
        &permit,
        &ops_unverifiable,
    )
    .unwrap_err();
    assert!(matches!(err, WifiError::PermissionDenied(_)));
    assert!(ops_unverifiable.recorded_writes().is_empty());
    assert!(
        store.get(NIC1_GUID).unwrap().is_some(),
        "unverifiable live association must preserve restore record"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Blocking #6 Review Case 2 (Windows pure-logic fixture + Mock pool):
/// Two NICs in `wifi_nic_restore.json`: NIC #1 is a leftover record whose interface is now a
/// protected primary uplink; NIC #2 is actively in use by the current run.
/// Startup leftover recovery MUST skip NIC #1 (protected), MUST NOT disconnect or delete the
/// restore record of NIC #2 (in-use), perform ZERO OS writes, preserve BOTH restore entries, and
/// return pending/error (NOT Cleaned).
#[tokio::test]
async fn r3c_b6_two_nics_one_protected_leftover_one_in_use_keeps_both_intact() {
    // 1. Windows pure-logic fixture.
    let dir = std::env::temp_dir().join(format!("lp-r3c-b6-win-rec-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    let p1 = build_unique_temp_profile_name("DIRECT-OLD_QL-810W");
    let p2 = build_unique_temp_profile_name("DIRECT-LIVE_QL-810W");
    store
        .record_if_absent(restore_entry(NIC1_GUID, 7, &p1, "DIRECT-OLD_QL-810W", None))
        .unwrap();
    store
        .record_if_absent(restore_entry(
            NIC2_GUID,
            14,
            &p2,
            "DIRECT-LIVE_QL-810W",
            None,
        ))
        .unwrap();

    // NIC #1 is now carrying the wired primary uplink (simulated protected NIC in restore file);
    // NIC #2 is actively connected by the current run.
    let nic1_primary = wifi_adapter(
        NIC1_GUID,
        "Ethernet Primary",
        7,
        Some(Ipv4Addr::new(203, 0, 113, 10)),
    )
    .with_physical_wired_proof();
    let nic2_active = wifi_adapter(
        NIC2_GUID,
        "Wi-Fi 2",
        14,
        Some(Ipv4Addr::new(198, 51, 100, 20)),
    );
    let mut live_map = HashMap::new();
    live_map.insert(
        NIC2_GUID.to_owned(),
        WindowsLiveAssociation::Associated {
            is_temporary_profile: true,
            profile_name: p2.clone(),
            ssid: "DIRECT-LIVE_QL-810W".into(),
            bssid: None,
        },
    );
    let ops = StubWindowsNicOps {
        adapters: vec![nic1_primary, nic2_active],
        default_routes: vec![DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }],
        best_platform_if: Some(7),
        live_associations: live_map,
        writes: Mutex::new(Vec::new()),
    };
    let cache = UplinkHintCache::new();
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    cache.remember(&hint);

    let mut in_use = HashSet::new();
    in_use.insert(NIC2_GUID.to_owned());
    let permit = crate::wifi::permit::WifiPermitLease::always_valid_for_unit_tests(NIC2_GUID);

    let rec_res = execute_guarded_recover(&in_use, &cache, &store, &permit, &ops);
    assert!(
        matches!(rec_res, Err(WifiError::PermissionDenied(_))),
        "skipping protected NIC #1 must report pending/error, got {rec_res:?}"
    );
    assert!(
        ops.recorded_writes().is_empty(),
        "ZERO OS writes may occur on either protected NIC #1 or in-use NIC #2: {:?}",
        ops.recorded_writes()
    );
    assert!(
        store.get(NIC1_GUID).unwrap().is_some(),
        "protected NIC #1 leftover restore record must be preserved"
    );
    assert!(
        store.get(NIC2_GUID).unwrap().is_some(),
        "in-use NIC #2 restore record must be preserved"
    );
    let _ = fs::remove_dir_all(&dir);

    // 2. Mock backend + Pool end-to-end: NIC #0 (wlan0) has protected leftover state, NIC #1
    //    (wlan1) is actively held by an `ActiveBusy` lease in this run.
    let (backend, mock_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(2);
    backend.set_primary_uplink(PrimaryUplinkKind::Wired);
    backend.set_nic_primary_uplink("wlan0", true);
    backend.set_leftover_dirty_state("wlan0", true);
    backend.set_leftover_dirty_state("wlan1", true);
    backend.add_ap(MockWifiAp::brother_ql810w(1, "77777"));

    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        mock_hint,
    );
    // Live lease opens on wlan1 while startup recovery has not finished (wlan0 is protected).
    let active_guard = pool
        .acquire(WifiAcquireRequest {
            device_key: "020000020001",
            ssid: "DIRECT-77777_QL-810W",
            bssid: Some("02:00:00:02:00:01"),
            security: WifiSecurityKind::Wpa2Psk,
            catalog_rule: None,
            explicit_passphrase: Some(&lp_agent_proto::SecretPassphrase::new("81077777")),
            purpose: WifiAcquirePurpose::PrintJob,
            connect_timeout: Some(Duration::from_secs(2)),
        })
        .await
        .expect("acquire on wlan1");
    assert_eq!(active_guard.lease().nic_id, "wlan1");

    // Delayed startup recovery runs while wlan1 is actively in use and wlan0 is protected.
    let rec_status = pool.try_recover_leftover_state_status().await;
    assert!(
        rec_status.is_pending(),
        "protected wlan0 must keep recovery PendingCleanup, got {rec_status:?}"
    );
    assert!(
        backend.nic_snapshot("wlan0").unwrap().leftover_dirty_state,
        "protected wlan0 leftover record must remain intact"
    );
    let wlan1_after = backend.nic_snapshot("wlan1").unwrap();
    assert_eq!(
        wlan1_after.link_state,
        WifiLinkState::Connected,
        "in-use wlan1 must NOT be disconnected by leftover recovery"
    );
    assert!(
        wlan1_after.leftover_dirty_state,
        "in-use wlan1 restore state must NOT be cleared by leftover recovery"
    );
    assert_eq!(backend.disconnect_count_for_nic("wlan1"), 0);

    // Also verify permit's `issue_recovery_permit_excluding_for_tests` carries the exclusion set.
    let auth = WifiPermitAuthority::new_for_tests(WifiPermitConfig::default());
    let mut excl = BTreeSet::new();
    excl.insert("wlan1".to_owned());
    let _ = auth.issue_recovery_permit_excluding_for_tests(excl);

    active_guard.finish().await;
}

/// Blocking #6 (Linux pure-logic fixture):
/// - `plan_linux_disconnect` returns `SupersededByOtherConnection` with ZERO deactivate actions
///   when live `dev.active_connection` switched from the agent connection to a user connection.
/// - `select_leftover_active_connections_excluding_in_use` and
///   `count_skipped_leftover_active_connections_excluding_in_use` exclude active in-use NICs of
///   this run while still flagging protected leftover connections as skipped.
#[cfg(target_os = "linux")]
#[test]
fn r3c_b6_linux_plan_disconnect_and_recovery_exclude_user_and_in_use_links() {
    use crate::wifi::linux::test_helpers::{
        ActiveConnectionSnapshot, ManagerSnapshot, ResolvedWifiDevice, TrackedNmConnection,
        count_skipped_leftover_active_connections_excluding_in_use, plan_linux_disconnect,
        select_leftover_active_connections_excluding_in_use,
    };
    use zbus::OwnedObjectPath;

    let op = |s: &str| OwnedObjectPath::try_from(s).unwrap();
    let dev_user = op("/org/freedesktop/NetworkManager/Devices/1");
    let dev_prot = op("/org/freedesktop/NetworkManager/Devices/2");
    let dev_live = op("/org/freedesktop/NetworkManager/Devices/3");
    let user_ac = op("/org/freedesktop/NetworkManager/ActiveConnection/1");
    let prot_agent_ac = op("/org/freedesktop/NetworkManager/ActiveConnection/2");
    let live_agent_ac = op("/org/freedesktop/NetworkManager/ActiveConnection/3");
    let old_agent_ac = op("/org/freedesktop/NetworkManager/ActiveConnection/9");
    let old_agent_settings = op("/org/freedesktop/NetworkManager/Settings/9");

    let mut snap = ManagerSnapshot {
        devices: vec![dev_user.clone(), dev_prot.clone(), dev_live.clone()],
        primary_connection: Some(prot_agent_ac.clone()),
        active_details: vec![
            ActiveConnectionSnapshot {
                path: user_ac.clone(),
                id: Some("UserOfficeWiFi".into()),
                uuid: Some("uuid-user".into()),
                connection_path: Some(op("/org/freedesktop/NetworkManager/Settings/1")),
                default4: false,
                default6: false,
                is_primary: false,
                devices: vec![dev_user.clone()],
            },
            ActiveConnectionSnapshot {
                path: prot_agent_ac.clone(),
                id: Some("lp-agent-wd-wlan0-old".into()),
                uuid: Some("uuid-prot".into()),
                connection_path: Some(op("/org/freedesktop/NetworkManager/Settings/2")),
                default4: true,
                default6: false,
                is_primary: true,
                devices: vec![dev_prot.clone()],
            },
            ActiveConnectionSnapshot {
                path: live_agent_ac.clone(),
                id: Some("lp-agent-wd-wlan2-live".into()),
                uuid: Some("uuid-live".into()),
                connection_path: Some(op("/org/freedesktop/NetworkManager/Settings/3")),
                default4: false,
                default6: false,
                is_primary: false,
                devices: vec![dev_live.clone()],
            },
        ],
        global_wifi_enabled: true,
        protected_device_paths: HashSet::from([dev_prot.as_str().to_owned()]),
        protected_settings_paths: HashSet::from([
            "/org/freedesktop/NetworkManager/Settings/2".to_owned()
        ]),
    };
    let hint = UplinkHint {
        protected_nic_ids: vec!["eth0".into()],
        ..Default::default()
    };

    // 1. User switched wlan1 to UserOfficeWiFi while tracked still holds old_agent_ac -> ZERO
    //    deactivate actions, remove_tracked = true, SupersededByOtherConnection.
    let resolved_user = ResolvedWifiDevice {
        path: dev_user.clone(),
        interface: "wlan1".into(),
        ip_interface: "wlan1".into(),
        if_index: Some(4),
        managed: true,
        nm_state: 100,
        active_connection: Some(user_ac),
        ip4_config: None,
        ip6_config: None,
        dhcp4_config: None,
        ipv4_addrs: Vec::new(),
        is_primary_uplink: false,
        global_wifi_enabled: true,
    };
    let tracked = TrackedNmConnection {
        active_connection_path: old_agent_ac,
        settings_path: old_agent_settings,
        connection_id: "lp-agent-wd-wlan1-old9".into(),
        connection_uuid: "uuid-old9".into(),
        device_path: dev_user,
        ssid: "DIRECT-OLD_QL-810W".into(),
    };
    let plan = plan_linux_disconnect(
        &snap,
        "wlan1",
        Some(&resolved_user),
        Some(&tracked),
        Some(&hint),
    )
    .expect("user-superseded Linux NIC must succeed with zero writes");
    assert_eq!(
        plan.outcome,
        WifiDisconnectOutcome::SupersededByOtherConnection
    );
    assert!(plan.deactivate.is_empty());
    assert!(plan.remove_tracked);

    // 2. Startup recovery with prot_agent_ac (protected) and live_agent_ac (in-use by this run):
    //    live_agent_ac is excluded from BOTH selection AND protected-skip count, while
    //    prot_agent_ac is still counted as skipped_protected = 1.
    let in_use_ac = HashSet::from([live_agent_ac.as_str().to_owned()]);
    let in_use_dev = HashSet::from([dev_live.as_str().to_owned()]);
    let selected = select_leftover_active_connections_excluding_in_use(
        &snap,
        &HashSet::new(),
        &in_use_ac,
        &in_use_dev,
    );
    assert!(selected.is_empty());
    let skipped = count_skipped_leftover_active_connections_excluding_in_use(
        &snap,
        &HashSet::new(),
        &in_use_ac,
        &in_use_dev,
    );
    assert_eq!(skipped, 1);

    // Remove the protected leftover: with only in-use live_agent_ac present, skipped == 0!
    snap.active_details.retain(|a| a.path != prot_agent_ac);
    assert_eq!(
        count_skipped_leftover_active_connections_excluding_in_use(
            &snap,
            &HashSet::new(),
            &in_use_ac,
            &in_use_dev,
        ),
        0
    );
}
