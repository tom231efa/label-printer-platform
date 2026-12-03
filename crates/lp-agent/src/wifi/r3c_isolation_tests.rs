//! Regression tests for Round 3 Blocking #7:
//! - Every required Windows isolation step failing (`capture_baseline_and_record` DNS baseline,
//!   `apply_ip_isolation`, `apply_dns_isolation`, post-DHCP `delete_default_routes`, IPv6 default
//!   route, post-DHCP `reapply_dns_after_dhcp`) MUST fail `execute_guarded_windows_connect` and
//!   trigger Rule-2 reclamation via the pool's single cleanup owner.
//! - Linux post-activation isolation verification rejects any IPv4/IPv6 default route or DNS
//!   nameserver on the secondary NIC.
//! - `WindowsNicRestoreStore` serializes all read-merge-write/remove/quarantine operations under a
//!   shared lock so 2 concurrent NIC saves ALWAYS produce 2 persisted entries.

use crate::wifi::{
    PrimaryUplinkKind, UplinkHint, WifiConnectRequest, WifiDirectBackend, WifiDisconnectOutcome,
    WifiError, WifiFuture, WifiHostSnapshot, WifiInterfaceInfo, WifiInterfaceStatus, WifiLease,
    WifiLinkState, WifiNicRole, WifiResult,
    permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit, WifiWritePermit},
    pool::{
        PoolSlotSummary, PoolWriteCap, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool,
    },
    secrets::WifiSecretStore,
    uplink::WifiDirectConfig,
    windows_connect_flow::{
        WindowsConnectOps, WindowsDhcpPollResult, execute_guarded_windows_connect,
    },
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, DefaultRouteV6Entry, IF_TYPE_IEEE80211_CONST,
        Ipv4CidrSerde, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, WindowsNicRestoreEntry,
        WindowsNicRestoreStore,
        guard::{
            UplinkHintCache, UplinkProtectionSnapshot, WindowsExpectedAssociation,
            WindowsLiveAssociation, WindowsNicOps, WindowsRestoreOpOutcome,
            execute_guarded_disconnect, execute_guarded_recover,
        },
    },
};
use lp_agent_proto::{ScannedWifiAp, WifiSecurityKind};
use std::{
    collections::HashSet,
    fs,
    net::{Ipv4Addr, Ipv6Addr},
    sync::{Arc, Barrier, Mutex},
    time::Duration,
};

const ETH_GUID: &str = "{EEEEEEEE-EEEE-EEEE-EEEE-EEEEEEEEEEEE}";
const SEC_GUID: &str = "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}";
const SEC2_GUID: &str = "{CCCCCCCC-CCCC-CCCC-CCCC-CCCCCCCCCCCC}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InjectFailure {
    None,
    MissingDnsBaseline,
    BaselineError,
    ApplyIpError,
    ApplyDnsError,
    DeleteDefaultRoutesError,
    Ipv6DefaultRouteLeak,
    ReapplyDnsError,
}

struct ConfigurableWinConnectOps {
    snap: UplinkProtectionSnapshot,
    post_dhcp_snap: UplinkProtectionSnapshot,
    failure: InjectFailure,
    restore_store: Option<WindowsNicRestoreStore>,
    steps: Mutex<Vec<&'static str>>,
}

impl ConfigurableWinConnectOps {
    fn steps(&self) -> Vec<&'static str> {
        self.steps.lock().unwrap().clone()
    }
}

impl WindowsConnectOps for ConfigurableWinConnectOps {
    fn snapshot_uplink(&self, _hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        if self.steps.lock().unwrap().contains(&"dhcp_poll") {
            Ok(self.post_dhcp_snap.clone())
        } else {
            Ok(self.snap.clone())
        }
    }

    fn capture_baseline_and_record(&self, canonical: &str, if_index: u32) -> WifiResult<bool> {
        self.steps.lock().unwrap().push("baseline");
        match self.failure {
            InjectFailure::MissingDnsBaseline => Ok(false),
            InjectFailure::BaselineError => {
                Err(WifiError::Io("GetInterfaceDnsSettings failed".into()))
            }
            _ => {
                if let Some(ref store) = self.restore_store {
                    store
                        .record_if_absent(sample_entry(canonical, if_index))
                        .map_err(|e| WifiError::Io(e.to_string()))?;
                }
                Ok(true)
            }
        }
    }

    fn apply_ip_isolation(&self, _if_index: u32, permit: &dyn WifiWritePermit) -> WifiResult<()> {
        permit.check()?;
        self.steps.lock().unwrap().push("apply_ip");
        if self.failure == InjectFailure::ApplyIpError {
            return Err(WifiError::Io("SetIpInterfaceEntry failed".into()));
        }
        Ok(())
    }

    fn apply_dns_isolation(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        permit.check()?;
        self.steps.lock().unwrap().push("apply_dns");
        if self.failure == InjectFailure::ApplyDnsError {
            return Err(WifiError::Io(
                "SetInterfaceDnsSettings(initial) failed".into(),
            ));
        }
        Ok(())
    }

    fn wlan_connect(
        &self,
        _canonical: &str,
        _ssid: &str,
        _desired_bssid: Option<[u8; 6]>,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        permit.check()?;
        self.steps.lock().unwrap().push("wlan_connect");
        Ok(())
    }

    fn poll_acm_slice(&self, _slice: Duration) -> WifiResult<Option<()>> {
        self.steps.lock().unwrap().push("acm");
        Ok(Some(()))
    }

    fn acm_timeout_error(&self, ssid: &str) -> WifiError {
        WifiError::Timeout(ssid.to_owned())
    }

    fn disable_background_scan(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        permit.check()?;
        self.steps.lock().unwrap().push("disable_bg_scan");
        Ok(())
    }

    fn poll_dhcp_lease(
        &self,
        canonical: &str,
        if_index: u32,
        friendly_name: &str,
        ssid: &str,
        bssid: Option<String>,
    ) -> WifiResult<Option<WindowsDhcpPollResult>> {
        self.steps.lock().unwrap().push("dhcp_poll");
        Ok(Some(WindowsDhcpPollResult {
            lease: WifiLease {
                nic_id: canonical.to_owned(),
                interface_name: Some(friendly_name.to_owned()),
                if_index: Some(if_index),
                ssid: ssid.to_owned(),
                bssid,
                local_ip: Ipv4Addr::new(198, 51, 100, 20),
                prefix_len: 24,
                dhcp_server_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
                gateway_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
                mock_endpoints: None,
            },
            has_dns_servers: true,
        }))
    }

    fn delete_default_routes(
        &self,
        _if_index: u32,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<usize> {
        permit.check()?;
        self.steps.lock().unwrap().push("delete_default_routes");
        if self.failure == InjectFailure::DeleteDefaultRoutesError {
            return Err(WifiError::Io("DeleteIpForwardEntry2 failed".into()));
        }
        Ok(1)
    }

    fn reapply_dns_after_dhcp(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        permit.check()?;
        self.steps.lock().unwrap().push("reapply_dns");
        if self.failure == InjectFailure::ReapplyDnsError {
            return Err(WifiError::Io(
                "SetInterfaceDnsSettings(post-DHCP) failed".into(),
            ));
        }
        Ok(())
    }

    fn sleep_slice(&self, _slice: Duration) {}
}

fn sample_entry(nic_id: &str, if_index: u32) -> WindowsNicRestoreEntry {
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
        profile_name: Some("lp-agent-wd-r3c-DIRECT-TEST".into()),
        ssid: Some("DIRECT-TEST".into()),
        bssid: None,
        restore_state: Default::default(),
        captured_at: 1_700_000_000,
    }
}

fn build_wired_snapshot(with_sec_v6_default: bool) -> (UplinkHint, UplinkProtectionSnapshot) {
    let wired = AdapterIpSnapshot {
        nic_id: ETH_GUID.to_owned(),
        friendly_name: "Ethernet".into(),
        description: "Intel Ethernet".into(),
        if_index: 7,
        ipv6_if_index: 7,
        if_type: 6,
        oper_up: true,
        mac_address: Some("02:00:00:00:00:01".into()),
        ipv4_addrs: vec![Ipv4CidrSerde {
            addr: Ipv4Addr::new(203, 0, 113, 10),
            prefix_len: 24,
        }],
        ipv4_metric: 25,
        ipv6_metric: 25,
        ..AdapterIpSnapshot::default()
    }
    .with_physical_wired_proof();
    let sec = AdapterIpSnapshot {
        nic_id: SEC_GUID.to_owned(),
        friendly_name: "Wi-Fi 2".into(),
        description: "USB Wi-Fi Adapter".into(),
        if_index: 14,
        ipv6_if_index: 14,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: true,
        mac_address: Some("02:00:00:00:00:02".into()),
        ipv4_metric: 50,
        ipv6_metric: 50,
        ..AdapterIpSnapshot::default()
    };
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        ..Default::default()
    };
    let routes_v4 = vec![DefaultRouteEntry {
        if_index: 7,
        next_hop: Ipv4Addr::new(203, 0, 113, 1),
        route_metric: 0,
        interface_metric: 25,
    }];
    let routes_v6 = if with_sec_v6_default {
        vec![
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
        ]
    } else {
        Vec::new()
    };
    let snap = UplinkProtectionSnapshot::build_with_v6(
        hint.clone(),
        vec![wired, sec],
        routes_v4,
        routes_v6,
        Some(7),
    );
    (hint, snap)
}

/// Blocking #7: every required Windows isolation failure aborts `execute_guarded_windows_connect`
/// and NEVER returns a usable lease; when executed through `WifiConnectionPool`, Rule-2 cleanup
/// immediately disconnects, restores IP & DNS, and removes `wifi_nic_restore.json`.
#[tokio::test]
async fn r3c_b7_windows_every_isolation_failure_fails_connect_and_triggers_reclamation() {
    let (hint, base_snap) = build_wired_snapshot(false);
    let (_, v6_leak_snap) = build_wired_snapshot(true);
    let permit = WifiPermitLease::always_valid_for_unit_tests(SEC_GUID);

    for (failure, forbidden_after) in [
        (InjectFailure::MissingDnsBaseline, "apply_ip"),
        (InjectFailure::BaselineError, "apply_ip"),
        (InjectFailure::ApplyIpError, "apply_dns"),
        (InjectFailure::ApplyDnsError, "wlan_connect"),
        (InjectFailure::DeleteDefaultRoutesError, "reapply_dns"),
        (InjectFailure::Ipv6DefaultRouteLeak, "reapply_dns"),
        (InjectFailure::ReapplyDnsError, ""),
    ] {
        let ops = ConfigurableWinConnectOps {
            snap: base_snap.clone(),
            post_dhcp_snap: if failure == InjectFailure::Ipv6DefaultRouteLeak {
                v6_leak_snap.clone()
            } else {
                base_snap.clone()
            },
            failure,
            restore_store: None,
            steps: Mutex::new(Vec::new()),
        };
        let res = execute_guarded_windows_connect(
            SEC_GUID,
            "DIRECT-TEST",
            None,
            None,
            Duration::from_secs(2),
            &hint,
            &permit,
            &ops,
        );
        assert!(
            res.is_err(),
            "isolation failure {failure:?} MUST fail connect, got {res:?}"
        );
        if !forbidden_after.is_empty() {
            assert!(
                !ops.steps().contains(&forbidden_after),
                "after {failure:?}, step {forbidden_after} must not run: {:?}",
                ops.steps()
            );
        }
    }

    // Happy path: all isolation steps succeed -> returns lease.
    let ok_ops = ConfigurableWinConnectOps {
        snap: base_snap.clone(),
        post_dhcp_snap: base_snap.clone(),
        failure: InjectFailure::None,
        restore_store: None,
        steps: Mutex::new(Vec::new()),
    };
    let lease = execute_guarded_windows_connect(
        SEC_GUID,
        "DIRECT-TEST",
        None,
        None,
        Duration::from_secs(2),
        &hint,
        &permit,
        &ok_ops,
    )
    .expect("all isolation steps ok should succeed");
    assert_eq!(lease.nic_id, SEC_GUID);
    assert_eq!(
        ok_ops.steps(),
        vec![
            "baseline",
            "apply_ip",
            "apply_dns",
            "wlan_connect",
            "acm",
            "disable_bg_scan",
            "dhcp_poll",
            "delete_default_routes",
            "reapply_dns"
        ]
    );

    // End-to-end pool integration: post-DHCP `reapply_dns_after_dhcp` fails -> pool aborts connect
    // and runs Rule-2 cleanup (`execute_guarded_disconnect`), restoring IP & DNS and deleting the
    // restore entry cleanly.
    let dir = std::env::temp_dir().join(format!("lp-r3c-b7-pool-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    let cleanup_ops_log = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    struct WinFlowBackend {
        snap: UplinkProtectionSnapshot,
        store: WindowsNicRestoreStore,
        cache: UplinkHintCache,
        cleanup_log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl WindowsNicOps for WinFlowBackend {
        fn snapshot_uplink(&self, _hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
            Ok(self.snap.clone())
        }
        fn query_current_association(&self, _canonical_nic: &str) -> WindowsLiveAssociation {
            WindowsLiveAssociation::Associated {
                is_temporary_profile: true,
                profile_name: "lp-agent-wd-r3c-DIRECT-TEST".into(),
                ssid: "DIRECT-TEST".into(),
                bssid: None,
            }
        }
        fn disconnect_wlan(&self, _canonical_nic: &str) -> WifiResult<()> {
            self.cleanup_log.lock().unwrap().push("disconnect_wlan");
            Ok(())
        }
        fn delete_default_routes(&self, _if_index: u32) {
            self.cleanup_log
                .lock()
                .unwrap()
                .push("delete_default_routes");
        }
        fn restore_ip(
            &self,
            _if_index: u32,
            _canonical_nic: &str,
            _settings: &WindowsIpInterfaceSnapshot,
        ) -> WindowsRestoreOpOutcome {
            self.cleanup_log.lock().unwrap().push("restore_ip");
            WindowsRestoreOpOutcome::Applied
        }
        fn restore_dns(
            &self,
            _canonical_nic: &str,
            _settings: &WindowsDnsSnapshot,
        ) -> WindowsRestoreOpOutcome {
            self.cleanup_log.lock().unwrap().push("restore_dns");
            WindowsRestoreOpOutcome::Applied
        }
    }

    impl WifiDirectBackend for WinFlowBackend {
        fn is_supported(&self) -> bool {
            true
        }
        fn inspect_host<'a>(
            &'a self,
            uplink_hint: UplinkHint,
        ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
            self.cache.replace(&uplink_hint);
            Box::pin(async move {
                Ok(WifiHostSnapshot {
                    primary_uplink: PrimaryUplinkKind::Wired,
                    interfaces: vec![WifiInterfaceInfo {
                        nic_id: SEC_GUID.to_owned(),
                        display_name: "Wi-Fi 2".into(),
                        if_index: Some(14),
                        mac_address: Some("02:00:00:00:00:02".into()),
                        is_physical_wifi: true,
                        powered: true,
                        is_primary_uplink: false,
                        link_state: WifiLinkState::Disconnected,
                        current_ssid: None,
                        ipv4_addrs: Vec::new(),
                        role: WifiNicRole::Eligible,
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
            Box::pin(async { Ok(Vec::new()) })
        }
        fn connect<'a>(
            &'a self,
            req: WifiConnectRequest<'a>,
            permit: &'a WifiPermitLease,
            _cap: PoolWriteCap,
        ) -> WifiFuture<'a, WifiResult<WifiLease>> {
            let ops = ConfigurableWinConnectOps {
                snap: self.snap.clone(),
                post_dhcp_snap: self.snap.clone(),
                failure: InjectFailure::ReapplyDnsError,
                restore_store: Some(self.store.clone()),
                steps: Mutex::new(Vec::new()),
            };
            let res = execute_guarded_windows_connect(
                req.nic_id,
                req.ssid,
                None,
                None,
                req.timeout,
                req.uplink_hint,
                permit,
                &ops,
            );
            Box::pin(async move { res })
        }
        fn disconnect<'a>(
            &'a self,
            nic_id: &'a str,
            permit: &'a WifiCleanupPermit,
            _cap: PoolWriteCap,
        ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
            let res = execute_guarded_disconnect(
                nic_id,
                Some(14),
                true,
                true,
                WindowsExpectedAssociation {
                    profile_name: Some("lp-agent-wd-r3c-DIRECT-TEST"),
                    ssid: Some("DIRECT-TEST"),
                    bssid: None,
                },
                None,
                &self.cache,
                &self.store,
                permit,
                self,
            );
            Box::pin(async move { res })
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
            let excl: HashSet<String> = permit.excluded_in_use_nics().iter().cloned().collect();
            let res = execute_guarded_recover(&excl, &self.cache, &self.store, permit, self);
            Box::pin(async move { res })
        }
    }

    let backend = Arc::new(WinFlowBackend {
        snap: base_snap,
        store: store.clone(),
        cache: UplinkHintCache::new(),
        cleanup_log: Arc::clone(&cleanup_ops_log),
    });
    let pool = WifiConnectionPool::new(
        backend,
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );
    pool.recover_on_startup().await.unwrap();
    let acquire_res = pool
        .acquire(WifiAcquireRequest {
            device_key: "020000020099",
            ssid: "DIRECT-TEST",
            bssid: None,
            security: WifiSecurityKind::Open,
            catalog_rule: None,
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(2)),
        })
        .await;
    assert!(acquire_res.is_err());
    assert_eq!(
        *cleanup_ops_log.lock().unwrap(),
        vec![
            "disconnect_wlan",
            "delete_default_routes",
            "restore_ip",
            "restore_dns"
        ],
        "isolation failure must immediately reclaim the connection via Rule-2 disconnect"
    );
    assert!(
        !store.exists(),
        "reclaimed connect failure must clean up wifi_nic_restore.json"
    );
    assert_eq!(
        pool.slot_summaries().get(SEC_GUID),
        Some(&PoolSlotSummary::Idle)
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Blocking #7 (Linux audit): post-activation isolation check MUST fail if the secondary NIC
/// acquired an IPv4 default route, IPv6 default route, or any DNS nameserver.
#[cfg(target_os = "linux")]
#[test]
fn r3c_b7_linux_post_activation_isolation_verification_rejects_leaks() {
    use crate::wifi::linux::{
        nm::parse_ip4_nameservers,
        test_helpers::{LinuxActivationIsolationEvidence, verify_linux_isolation_evidence},
    };
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedVariant, Variant};

    let clean = LinuxActivationIsolationEvidence {
        default4: false,
        default6: false,
        ip4_nameservers: Vec::new(),
        ip4_routes: Vec::new(),
        ip6_nameservers: Vec::new(),
        ip6_routes: Vec::new(),
    };
    assert!(verify_linux_isolation_evidence(&clean, None, None).is_ok());
    let mut d4 = clean.clone();
    d4.default4 = true;
    assert!(verify_linux_isolation_evidence(&d4, None, None).is_err());
    let mut d6 = clean.clone();
    d6.default6 = true;
    assert!(verify_linux_isolation_evidence(&d6, None, None).is_err());
    let mut ns_leaked = clean.clone();
    ns_leaked.ip4_nameservers = vec!["198.51.100.1".into()];
    assert!(verify_linux_isolation_evidence(&ns_leaked, None, None).is_err());

    let mut ns_entry = HashMap::new();
    ns_entry.insert(
        "address".to_owned(),
        OwnedVariant::try_from(Variant::from("198.51.100.1".to_owned())).unwrap(),
    );
    let mut props = HashMap::new();
    props.insert(
        "NameserverData".to_owned(),
        OwnedVariant::try_from(Variant::from(vec![ns_entry])).unwrap(),
    );
    let parsed = parse_ip4_nameservers(&props).unwrap();
    assert_eq!(parsed, vec!["198.51.100.1".to_owned()]);
    let mut from_props = clean;
    from_props.ip4_nameservers = parsed;
    assert!(verify_linux_isolation_evidence(&from_props, None, None).is_err());
}

/// Blocking #7: two NICs saving restore snapshots concurrently MUST always produce 2 persisted
/// entries across repeated contention rounds (never losing one NIC due to read-modify-write race).
#[test]
fn r3c_b7_concurrent_restore_store_saves_preserve_both_nics_every_round() {
    for round in 0..20 {
        let dir =
            std::env::temp_dir().join(format!("lp-r3c-b7-conc-{round}-{}", uuid::Uuid::new_v4()));
        let store_a = WindowsNicRestoreStore::new(&dir);
        let store_b = WindowsNicRestoreStore::new(&dir);
        let barrier = Arc::new(Barrier::new(2));

        let b1 = Arc::clone(&barrier);
        let t1 = std::thread::spawn(move || {
            b1.wait();
            store_a
                .record_if_absent(sample_entry(SEC_GUID, 14))
                .expect("record NIC A")
        });
        let b2 = Arc::clone(&barrier);
        let t2 = std::thread::spawn(move || {
            b2.wait();
            store_b
                .record_if_absent(sample_entry(SEC2_GUID, 15))
                .expect("record NIC B")
        });

        assert!(t1.join().unwrap(), "round {round}: NIC A inserted");
        assert!(t2.join().unwrap(), "round {round}: NIC B inserted");

        let verify_store = WindowsNicRestoreStore::new(&dir);
        let entries = verify_store.list_entries().unwrap();
        assert_eq!(
            entries.len(),
            2,
            "round {round}: concurrent 2-NIC saves must yield 2 entries, got {entries:?}"
        );
        assert!(verify_store.get(SEC_GUID).unwrap().is_some());
        assert!(verify_store.get(SEC2_GUID).unwrap().is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}

/// Should-Fix #3:
/// Shutdown cleanup without valid protection evidence (or while slots remain `DirtyUncleaned`)
/// MUST return `PendingCleanup` (and `disconnect_all_and_restore()` MUST return `Err`), NEVER
/// `Cleaned` / `Ok(())`. `WifiError::NmUnavailable` also maps to `PendingCleanup`.
#[tokio::test]
async fn r3c_sf3_unfinished_shutdown_and_nm_unavailable_never_report_cleaned() {
    use crate::{
        catalog::CatalogStore,
        session::{DeviceManager, SessionConfig},
        state::WriteJournal,
        usb::mock::MockUsbBackend,
        wifi::{
            WifiCleanupStatus,
            mock::{MockWifiAp, MockWifiDirectBackend},
        },
    };

    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_ql810w(1, "22222"));

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
    );
    mgr.set_wifi_uplink_hint(hint);
    assert_eq!(
        mgr.recover_wifi_on_startup().await,
        WifiCleanupStatus::Cleaned
    );

    let g = mgr
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: "020000020001",
            ssid: "DIRECT-22222_QL-810W",
            bssid: Some("02:00:00:02:00:01"),
            security: WifiSecurityKind::Wpa2Psk,
            catalog_rule: None,
            explicit_passphrase: Some(&lp_agent_proto::SecretPassphrase::new("81022222")),
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(2)),
        })
        .await
        .unwrap();
    g.finish().await;

    backend.set_list_error(Some(WifiError::UplinkUnknown));
    let shutdown_status = mgr.shutdown_wifi().await;
    assert!(
        shutdown_status.is_pending(),
        "shutdown without protection evidence while NIC dirty must be PendingCleanup, got {shutdown_status:?}"
    );
    assert!(!shutdown_status.is_cleaned());
    assert!(matches!(
        mgr.wifi_pool().slot_summaries().get("wlan0"),
        Some(PoolSlotSummary::DirtyUncleaned { .. })
    ));
    assert!(
        mgr.wifi_pool().disconnect_all_and_restore().await.is_err(),
        "Result-returning wrapper must also return Err when cleanup is PendingCleanup"
    );

    let nm_status = WifiCleanupStatus::from_error(&WifiError::NmUnavailable(
        "NetworkManager service stopped".into(),
    ));
    assert!(nm_status.is_pending());
    assert!(!nm_status.is_cleaned());
    assert_eq!(nm_status.status_tag(), "pending_cleanup");
}
