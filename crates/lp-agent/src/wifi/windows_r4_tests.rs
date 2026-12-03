//! Round-4 Blocking #6 regression tests for Windows secondary-NIC restore responsibility.

use super::{
    AdapterIpSnapshot, DefaultRouteEntry, HostNetAuditPoint, IF_TYPE_IEEE80211_CONST,
    Ipv4CidrSerde, LocationConsentState, WIFI_NIC_RESTORE_CORRUPT_INFIX, WIFI_NIC_RESTORE_FILE,
    WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, WindowsNicRestoreEntry, WindowsNicRestoreStore,
    WindowsRestoreEntryState,
    guard::{
        UplinkHintCache, UplinkProtectionSnapshot, WindowsExpectedAssociation,
        WindowsLiveAssociation, WindowsNicOps, WindowsRestoreOpOutcome, execute_guarded_disconnect,
        execute_guarded_recover,
    },
};
use crate::{
    cli::wifi_diag::{
        DiagHostInspector, DiagInterfaceRow, LiveLocationProbe, WifiDiagCommand,
        basic_interface_row, run_wifi_diag_with,
    },
    service::recover_wifi_and_clear_local_state_with,
    state::StateStore,
    wifi::{
        Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiCleanupStatus, WifiConnectRequest,
        WifiDirectBackend, WifiDisconnectOutcome, WifiError, WifiFuture, WifiHostSnapshot,
        WifiInterfaceInfo, WifiInterfaceStatus, WifiLease, WifiLinkState, WifiNicRole, WifiResult,
        permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit},
        pool::{PoolWriteCap, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
        secrets::{WIFI_SECRETS_FILE, WifiSecretStore},
        uplink::WifiDirectConfig,
        windows_profile::build_unique_temp_profile_name,
    },
};
use lp_agent_proto::{ScannedWifiAp, WifiSecurityKind};
use std::{
    collections::{HashMap, HashSet},
    fs,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

const ETH_GUID: &str = "{EEEEEEEE-EEEE-EEEE-EEEE-EEEEEEEEEEEE}";
const NIC1_GUID: &str = "{11111111-1111-1111-1111-111111111111}";

fn sample_baseline_entry(profile: &str) -> WindowsNicRestoreEntry {
    WindowsNicRestoreEntry {
        nic_id: NIC1_GUID.into(),
        if_index: Some(14),
        ip_interface: WindowsIpInterfaceSnapshot {
            use_automatic_metric: true,
            metric: 35,
            disable_default_routes: false,
        },
        dns: Some(WindowsDnsSnapshot {
            domain: Some("example.invalid".into()),
            name_server: Some("203.0.113.53".into()),
            search_list: Some("example.invalid".into()),
            registration_enabled: 1,
            register_adapter_name: 0,
            enable_llmnr: 1,
            query_adapter_name: 1,
            profile_name_server: None,
        }),
        profile_name: Some(profile.into()),
        ssid: Some("DIRECT-12345_QL-810W".into()),
        bssid: Some("02:00:00:02:00:01".into()),
        restore_state: WindowsRestoreEntryState::ActiveAgentAssociation,
        captured_at: 1_750_000_000,
    }
}

fn find_corrupt_backups(dir: &Path) -> Vec<PathBuf> {
    let prefix = format!("{WIFI_NIC_RESTORE_FILE}{WIFI_NIC_RESTORE_CORRUPT_INFIX}");
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    found.sort();
    found
}

struct FakeOps {
    adapters: Vec<AdapterIpSnapshot>,
    routes: Vec<DefaultRouteEntry>,
    best_if: Option<u32>,
    live_assoc: Mutex<HashMap<String, WindowsLiveAssociation>>,
    writes: Mutex<Vec<String>>,
    restored_ip: Mutex<Vec<WindowsIpInterfaceSnapshot>>,
    restored_dns: Mutex<Vec<WindowsDnsSnapshot>>,
}

impl FakeOps {
    fn wired_with_assoc(assoc: WindowsLiveAssociation) -> Self {
        let eth = AdapterIpSnapshot {
            nic_id: ETH_GUID.into(),
            friendly_name: "Ethernet".into(),
            description: "Intel Ethernet".into(),
            if_index: 7,
            ipv6_if_index: 7,
            if_type: 6,
            oper_up: true,
            mac_address: Some("02:00:00:00:00:07".into()),
            ipv4_addrs: vec![Ipv4CidrSerde {
                addr: Ipv4Addr::new(203, 0, 113, 10),
                prefix_len: 24,
            }],
            ipv4_metric: 25,
            ipv6_metric: 25,
            ..AdapterIpSnapshot::default()
        }
        .with_physical_wired_proof();
        let nic1 = AdapterIpSnapshot {
            nic_id: NIC1_GUID.into(),
            friendly_name: "Wi-Fi 2".into(),
            description: "USB Wi-Fi".into(),
            if_index: 14,
            ipv6_if_index: 14,
            if_type: IF_TYPE_IEEE80211_CONST,
            oper_up: true,
            mac_address: Some("02:00:00:00:00:14".into()),
            ipv4_addrs: vec![Ipv4CidrSerde {
                addr: Ipv4Addr::new(192, 0, 2, 40),
                prefix_len: 24,
            }],
            ipv4_metric: 50,
            ipv6_metric: 50,
            ..AdapterIpSnapshot::default()
        };
        let routes = vec![DefaultRouteEntry {
            if_index: 7,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }];
        let mut live = HashMap::new();
        live.insert(NIC1_GUID.to_owned(), assoc);
        Self {
            adapters: vec![eth, nic1],
            routes,
            best_if: Some(7),
            live_assoc: Mutex::new(live),
            writes: Mutex::new(Vec::new()),
            restored_ip: Mutex::new(Vec::new()),
            restored_dns: Mutex::new(Vec::new()),
        }
    }

    fn set_assoc(&self, assoc: WindowsLiveAssociation) {
        self.live_assoc
            .lock()
            .unwrap()
            .insert(NIC1_GUID.to_owned(), assoc);
    }

    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }
}

impl WindowsNicOps for FakeOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        Ok(UplinkProtectionSnapshot::build(
            hint.clone(),
            self.adapters.clone(),
            self.routes.clone(),
            self.best_if,
        ))
    }

    fn query_current_association(&self, canonical_nic: &str) -> WindowsLiveAssociation {
        self.live_assoc
            .lock()
            .unwrap()
            .get(canonical_nic)
            .cloned()
            .unwrap_or(WindowsLiveAssociation::Disconnected)
    }

    fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()> {
        self.writes
            .lock()
            .unwrap()
            .push(format!("disconnect:{canonical_nic}"));
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        self.writes
            .lock()
            .unwrap()
            .push(format!("del_routes:{if_index}"));
    }

    fn restore_ip(
        &self,
        if_index: u32,
        canonical_nic: &str,
        settings: &WindowsIpInterfaceSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.writes
            .lock()
            .unwrap()
            .push(format!("restore_ip:{if_index}:{canonical_nic}"));
        self.restored_ip.lock().unwrap().push(*settings);
        WindowsRestoreOpOutcome::Applied
    }

    fn restore_dns(
        &self,
        canonical_nic: &str,
        settings: &WindowsDnsSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.writes
            .lock()
            .unwrap()
            .push(format!("restore_dns:{canonical_nic}"));
        self.restored_dns.lock().unwrap().push(settings.clone());
        WindowsRestoreOpOutcome::Applied
    }
}

struct StubWindowsBackend {
    state_dir: PathBuf,
    ops: Arc<FakeOps>,
    hint_cache: UplinkHintCache,
    profile_name: String,
}

impl WifiDirectBackend for StubWindowsBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn inspect_host<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        Box::pin(async move {
            self.hint_cache.replace(&uplink_hint);
            let live = self.ops.query_current_association(NIC1_GUID);
            let (role, link_state, current_ssid) = match live {
                WindowsLiveAssociation::Associated {
                    is_temporary_profile: false,
                    ssid,
                    ..
                } => (
                    WifiNicRole::BusyUserWifi,
                    WifiLinkState::Connected,
                    Some(ssid),
                ),
                WindowsLiveAssociation::Associated { ssid, .. } => {
                    (WifiNicRole::Eligible, WifiLinkState::Connected, Some(ssid))
                }
                _ => (WifiNicRole::Eligible, WifiLinkState::Disconnected, None),
            };
            Ok(WifiHostSnapshot {
                primary_uplink: PrimaryUplinkKind::Wired,
                interfaces: vec![WifiInterfaceInfo {
                    nic_id: NIC1_GUID.into(),
                    display_name: "Wi-Fi 2".into(),
                    if_index: Some(14),
                    mac_address: Some("02:00:00:00:00:14".into()),
                    is_physical_wifi: true,
                    powered: true,
                    is_primary_uplink: false,
                    role,
                    link_state,
                    current_ssid,
                    ipv4_addrs: Vec::new(),
                }],
            })
        })
    }

    fn scan<'a>(
        &'a self,
        _nic_id: &'a str,
        _timeout: Duration,
        _permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>> {
        Box::pin(async move { Ok(Vec::new()) })
    }

    fn connect<'a>(
        &'a self,
        req: WifiConnectRequest<'a>,
        permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiLease>> {
        let nic = req.nic_id.to_owned();
        let ssid = req.ssid.to_owned();
        let bssid = req.bssid.map(str::to_owned);
        Box::pin(async move {
            permit.check()?;
            let store = WindowsNicRestoreStore::new(&self.state_dir);
            store
                .record_if_absent(sample_baseline_entry(&self.profile_name))
                .map_err(|e| WifiError::Io(e.to_string()))?;
            self.ops.set_assoc(WindowsLiveAssociation::Associated {
                is_temporary_profile: true,
                profile_name: self.profile_name.clone(),
                ssid: ssid.clone(),
                bssid: bssid.clone(),
            });
            Ok(WifiLease {
                nic_id: nic,
                interface_name: Some("Wi-Fi 2".into()),
                if_index: Some(14),
                ssid,
                bssid,
                local_ip: Ipv4Addr::new(192, 0, 2, 40),
                prefix_len: 24,
                dhcp_server_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                gateway_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                mock_endpoints: None,
            })
        })
    }

    fn disconnect<'a>(
        &'a self,
        nic_id: &'a str,
        permit: &'a WifiCleanupPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
        let nic = nic_id.to_owned();
        Box::pin(async move {
            let store = WindowsNicRestoreStore::new(&self.state_dir);
            execute_guarded_disconnect(
                &nic,
                Some(14),
                true,
                false,
                WindowsExpectedAssociation {
                    profile_name: Some(&self.profile_name),
                    ssid: Some(permit.record().ssid()),
                    bssid: Some("02:00:00:02:00:01"),
                },
                None,
                &self.hint_cache,
                &store,
                permit,
                self.ops.as_ref(),
            )
        })
    }

    fn query_status<'a>(
        &'a self,
        nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
        let nic = nic_id.to_owned();
        Box::pin(async move {
            Ok(WifiInterfaceStatus {
                nic_id: nic,
                state: WifiLinkState::Disconnected,
                lease: None,
            })
        })
    }

    fn recover_leftover_state<'a>(
        &'a self,
        permit: &'a WifiRecoveryPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async move {
            let store = WindowsNicRestoreStore::new(&self.state_dir);
            let excluded: HashSet<String> = permit.excluded_in_use_nics().iter().cloned().collect();
            execute_guarded_recover(
                &excluded,
                &self.hint_cache,
                &store,
                permit,
                self.ops.as_ref(),
            )
        })
    }
}

struct StubDiagInspector;

impl DiagHostInspector for StubDiagInspector {
    fn machine_location_consent(&self) -> LocationConsentState {
        LocationConsentState::Allowed
    }
    fn probe_location_on_nic(&self, nic_id: &str) -> LiveLocationProbe {
        LiveLocationProbe::Allowed {
            nic_id: nic_id.to_owned(),
            cached_networks: 1,
        }
    }
    fn capture_audit_point(
        &self,
        _nic_id: &str,
        if_index: u32,
        restore_store: &WindowsNicRestoreStore,
    ) -> HostNetAuditPoint {
        HostNetAuditPoint {
            secondary_if_index: if_index,
            secondary_ip_interface: None,
            secondary_dns_settings: None,
            secondary_dns_servers_v4: Vec::new(),
            secondary_ipv4_addrs: Vec::new(),
            default_routes: Vec::new(),
            primary_dns_servers_v4: Vec::new(),
            restore_file_exists: restore_store.exists(),
        }
    }
    fn enrich_interface_row(&self, iface: &WifiInterfaceInfo) -> DiagInterfaceRow {
        basic_interface_row(iface)
    }
    fn system_routes_and_primary_dns(&self) -> (Vec<DefaultRouteEntry>, Vec<Ipv4Addr>, UplinkHint) {
        let hint = UplinkHint {
            platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
            platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
            protected_if_indices: vec![7],
            uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
            ..Default::default()
        };
        (
            vec![DefaultRouteEntry {
                if_index: 7,
                next_hop: Ipv4Addr::new(203, 0, 113, 1),
                route_metric: 0,
                interface_metric: 25,
            }],
            vec![Ipv4Addr::new(203, 0, 113, 53)],
            hint,
        )
    }
    fn post_disconnect_settle_delay(&self) -> Duration {
        Duration::ZERO
    }
}

#[tokio::test]
async fn r4_b6_user_takeover_preserves_restore_record_and_restores_once_user_disconnects() {
    let dir = std::env::temp_dir().join(format!("lp-r4-b6-takeover-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    let profile = build_unique_temp_profile_name("DIRECT-12345_QL-810W");
    let baseline = sample_baseline_entry(&profile);

    let ops = Arc::new(FakeOps::wired_with_assoc(
        WindowsLiveAssociation::Disconnected,
    ));
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    let backend = Arc::new(StubWindowsBackend {
        state_dir: dir.clone(),
        ops: Arc::clone(&ops),
        hint_cache: UplinkHintCache::new(),
        profile_name: profile.clone(),
    });
    let pool = WifiConnectionPool::new(
        backend.clone(),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint.clone(),
    );

    // 1. Agent acquires secondary NIC (persisting baseline snapshot), then finishes into StickyIdle.
    let guard = pool
        .acquire(WifiAcquireRequest {
            device_key: "020000020001",
            ssid: "DIRECT-12345_QL-810W",
            bssid: Some("02:00:00:02:00:01"),
            security: WifiSecurityKind::Open,
            catalog_rule: None,
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(2)),
        })
        .await
        .unwrap();
    guard.finish().await;
    assert!(store.exists());

    // 2. User takes over secondary NIC with their own profile.
    ops.set_assoc(WindowsLiveAssociation::Associated {
        is_temporary_profile: false,
        profile_name: "UserOfficeWiFi".into(),
        ssid: "UserOfficeWiFi".into(),
        bssid: Some("02:00:00:AA:BB:CC".into()),
    });

    // 3. Pool shutdown MUST perform 0 OS writes, keep restore entry marked pending interface
    //    restore, and report PendingCleanup (NEVER Cleaned).
    let status = pool.disconnect_all_and_restore_status().await;
    assert!(
        matches!(status, WifiCleanupStatus::PendingCleanup { .. }),
        "pool shutdown under user takeover must report PendingCleanup, got {status:?}"
    );
    assert!(
        ops.writes().is_empty(),
        "user takeover must perform 0 writes"
    );
    let kept = store
        .get(NIC1_GUID)
        .unwrap()
        .expect("wifi_nic_restore.json entry must stay on disk");
    assert_eq!(
        kept.restore_state,
        WindowsRestoreEntryState::AssociationSupersededPendingInterfaceRestore
    );
    assert_eq!(kept.ip_interface, baseline.ip_interface);
    assert_eq!(kept.dns, baseline.dns);

    // 4. `wifi-diag status` visibly surfaces superseded pending-interface-restore NIC.
    let diag_status = run_wifi_diag_with(
        WifiDiagCommand::Status {
            state_dir: dir.clone(),
            json: true,
        },
        backend.clone(),
        &StubDiagInspector,
    )
    .await
    .unwrap();
    assert!(
        diag_status.contains(
            "\"superseded_restore_nics\": [\n    \"{11111111-1111-1111-1111-111111111111}\""
        ),
        "diag status must report superseded_restore_nics: {diag_status}"
    );

    // 5. Once user disconnects, pool shutdown restores original IP+DNS, deletes record -> Cleaned!
    ops.set_assoc(WindowsLiveAssociation::Disconnected);
    let _ = pool.assess_host().await;
    let final_status = pool.disconnect_all_and_restore_status().await;
    assert_eq!(final_status, WifiCleanupStatus::Cleaned);
    assert!(!store.exists());
    assert_eq!(
        *ops.restored_ip.lock().unwrap(),
        vec![baseline.ip_interface]
    );
    assert_eq!(
        *ops.restored_dns.lock().unwrap(),
        vec![baseline.dns.unwrap()]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn r4_b6_corrupt_and_unknown_version_restore_files_report_unfinished_and_survive_uninstall() {
    for (case_name, payload) in [
        (
            "truncated",
            b"{\"version\":1,\"entries\":{\"{111".as_slice(),
        ),
        (
            "unknown_version",
            br#"{"version":99,"entries":{}}"#.as_slice(),
        ),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "lp-r4-b6-corrupt-{case_name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        let store = WindowsNicRestoreStore::new(&dir);
        fs::write(store.file_path(), payload).unwrap();

        let ops = Arc::new(FakeOps::wired_with_assoc(
            WindowsLiveAssociation::Disconnected,
        ));
        let backend = Arc::new(StubWindowsBackend {
            state_dir: dir.clone(),
            ops: Arc::clone(&ops),
            hint_cache: UplinkHintCache::new(),
            profile_name: build_unique_temp_profile_name("DIRECT-12345_QL-810W"),
        });

        // 1. Read-only `wifi-diag status` MUST surface parse error WITHOUT deleting live file.
        let status_json = run_wifi_diag_with(
            WifiDiagCommand::Status {
                state_dir: dir.clone(),
                json: true,
            },
            backend.clone(),
            &StubDiagInspector,
        )
        .await
        .unwrap();
        assert!(
            status_json.contains("\"restore_file_error\""),
            "{case_name}: status must surface restore_file_error: {status_json}"
        );
        assert!(store.exists(), "read-only status must not mutate live file");

        // 2. `wifi-diag recover` quarantines file, does 0 OS writes, MUST report ok=false, failed,
        //    and list the quarantined corrupt backup file.
        let rec_json = run_wifi_diag_with(
            WifiDiagCommand::Recover {
                state_dir: dir.clone(),
                json: true,
            },
            backend.clone(),
            &StubDiagInspector,
        )
        .await
        .unwrap();
        assert!(
            rec_json.contains("\"ok\": false") && rec_json.contains("\"status\": \"failed\""),
            "{case_name}: diag recover must report unfinished/failed: {rec_json}"
        );
        assert!(
            rec_json.contains("wifi_nic_restore.json.corrupt."),
            "{case_name}: diag recover must surface quarantined backup: {rec_json}"
        );
        assert!(ops.writes().is_empty());
        assert_eq!(find_corrupt_backups(&dir).len(), 1);

        // 3. Subsequent direct recover MUST STILL report unfinished while .corrupt.* remains.
        let permit = WifiPermitLease::always_valid_for_unit_tests(NIC1_GUID);
        let cache = UplinkHintCache::new();
        let rec2 = execute_guarded_recover(&HashSet::new(), &cache, &store, &permit, ops.as_ref());
        assert!(
            matches!(rec2, Err(WifiError::Io(_))),
            "{case_name}: subsequent recover must stay unfinished while .corrupt.* remains"
        );

        // 4. Uninstall cleanup MUST remove credentials/secrets while preserving .corrupt.* backup!
        let creds_path = StateStore::new(&dir).credentials_path();
        fs::write(&creds_path, b"{\"agent_id\":\"dummy\"}").unwrap();
        fs::write(dir.join(WIFI_SECRETS_FILE), b"{}").unwrap();

        let uninstall_dir = dir.clone();
        let uninstall_backend: Arc<dyn WifiDirectBackend> = backend.clone();
        let uninstall_res = tokio::task::spawn_blocking(move || {
            recover_wifi_and_clear_local_state_with(&uninstall_dir, uninstall_backend)
        })
        .await
        .unwrap();
        assert!(
            uninstall_res.is_err(),
            "{case_name}: uninstall recovery must report unfinished on quarantined corrupt backup"
        );
        assert!(!creds_path.exists(), "credentials must still be removed");
        assert!(
            !dir.join(WIFI_SECRETS_FILE).exists(),
            "wifi secrets must still be removed"
        );
        assert_eq!(
            find_corrupt_backups(&dir).len(),
            1,
            "{case_name}: uninstall MUST preserve quarantined .corrupt.* backup!"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
