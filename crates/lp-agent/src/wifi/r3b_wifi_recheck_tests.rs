//! Reproduction & regression tests for R3b Wi-Fi Direct recheck findings (Blocking #1, #2, #3, #4).

use crate::wifi::{
    Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiError, WifiLease, WifiResult,
    mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent},
    permit::{WifiPermitConfig, WifiPermitLease, WifiWritePermit},
    pool::{PoolSlotSummary, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
    secrets::WifiSecretStore,
    uplink::WifiDirectConfig,
    windows_connect_flow::{
        WindowsConnectOps, WindowsDhcpPollResult, WindowsScanOps, execute_guarded_windows_connect,
        execute_guarded_windows_scan,
    },
    windows_ip::{
        AdapterIpSnapshot, DefaultRouteEntry, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot,
        WindowsNicRestoreEntry, WindowsNicRestoreStore,
        guard::{
            UplinkHintCache, UplinkProtectionSnapshot, WindowsExpectedAssociation,
            WindowsLiveAssociation, WindowsNicOps, WindowsRestoreOpOutcome,
            execute_guarded_disconnect, execute_guarded_recover,
        },
    },
};
use lp_agent_proto::{ScannedWifiAp, WifiSecurityKind};
use std::{
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{sync::Notify, time::timeout};

fn fast_pool_config() -> WifiDirectConfig {
    WifiDirectConfig {
        idle_timeout: Duration::from_secs(60),
        scan_interval: Duration::from_secs(60),
        scan_timeout: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(3),
        ..WifiDirectConfig::default()
    }
}

fn open_acquire<'a>(
    device_key: &'a str,
    ssid: &'a str,
    purpose: WifiAcquirePurpose,
) -> WifiAcquireRequest<'a> {
    WifiAcquireRequest {
        device_key,
        ssid,
        bssid: None,
        security: WifiSecurityKind::Open,
        catalog_rule: None,
        explicit_passphrase: None,
        purpose,
        connect_timeout: Some(Duration::from_secs(2)),
    }
}

/// Blocking #2/#3 repro: when `assess_host()` fails or times out, protection evidence is absent
/// (`has_fresh_protection_evidence == false`, `protected_nic_ids` empty). `disconnect_slot_guarded`
/// MUST NOT treat an empty protected set as "not protected" and MUST NOT call `backend.disconnect()`.
#[tokio::test]
async fn r3b_repro_inspect_error_without_protection_evidence_must_not_disconnect() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_vc500w(1, "4001"));
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint,
    );

    let g = pool
        .acquire(open_acquire(
            "020000040001",
            "Brother VC-500W 4001",
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    g.finish().await;
    assert_eq!(backend.disconnect_count_for_nic("wlan0"), 0);

    // Inject inspect error so protection evidence is lost (`protected_nic_ids` becomes empty).
    backend.set_list_error(Some(WifiError::Timeout("inspect failed".into())));
    let res = pool.assess_host().await;
    assert!(res.is_err());

    assert_eq!(
        backend.disconnect_count_for_nic("wlan0"),
        0,
        "MUST NOT call backend.disconnect() without fresh protection evidence"
    );
    assert!(
        matches!(
            pool.slot_summaries().get("wlan0"),
            Some(PoolSlotSummary::DirtyUncleaned { .. })
        ),
        "slot must be marked DirtyUncleaned until fresh protection evidence returns: {:?}",
        pool.slot_summaries()
    );

    // Once inspect recovers with fresh wired protection evidence, retry cleans up the dirty NIC.
    backend.set_list_error(None);
    let _ = pool.assess_host().await.unwrap();
    assert_eq!(backend.disconnect_count_for_nic("wlan0"), 1);
    assert_eq!(
        pool.slot_summaries().get("wlan0"),
        Some(&PoolSlotSummary::Idle)
    );
    assert!(backend.all_nics_clean());
}

/// Blocking #3 repro: cancelling a future while a slot is in `Cleaning` (inside `backend.disconnect`)
/// MUST revert the slot back to `DirtyUncleaned` (retryable), never leaving it permanently stuck
/// in `Cleaning`.
#[tokio::test]
async fn r3b_repro_cancelled_cleaning_must_revert_to_dirty_uncleaned() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_vc500w(1, "4002"));
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint,
    );

    let g = pool
        .acquire(open_acquire(
            "020000040002",
            "Brother VC-500W 4002",
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    g.finish().await;

    let disc_started = Arc::new(Notify::new());
    let disc_release = Arc::new(Notify::new());
    backend.set_disconnect_gate(Some((disc_started.clone(), disc_release.clone())));

    let pool_clone = pool.clone();
    let disc_task =
        tokio::spawn(async move { pool_clone.disconnect(Some("020000040002"), None).await });
    timeout(Duration::from_secs(2), disc_started.notified())
        .await
        .expect("disconnect should enter backend");

    // Cancel the disconnect task mid-flight while slot is in Cleaning!
    disc_task.abort();
    let _ = disc_task.await;
    backend.set_disconnect_gate(None);
    disc_release.notify_waiters();

    assert!(
        matches!(
            pool.slot_summaries().get("wlan0"),
            Some(PoolSlotSummary::DirtyUncleaned { .. })
        ),
        "cancelled disconnect MUST revert Cleaning -> DirtyUncleaned, got: {:?}",
        pool.slot_summaries()
    );

    // Subsequent assess_host retries cleanup and makes the NIC Idle + clean.
    let _ = pool.assess_host().await.unwrap();
    assert_eq!(
        pool.slot_summaries().get("wlan0"),
        Some(&PoolSlotSummary::Idle)
    );
    assert!(backend.all_nics_clean());
}

/// Blocking #1 repro: an earlier-started `Wired` inspect that completes AFTER a later-started
/// `Wireless` inspect (or error revocation) MUST NOT overwrite the newer revoked permit back to
/// `Wired/Ready`.
#[tokio::test]
async fn r3b_repro_stale_earlier_wired_check_must_not_overwrite_newer_wireless_revocation() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint,
    );
    pool.set_permit_config(WifiPermitConfig {
        check_interval: Duration::from_secs(5),
        evidence_ttl: Duration::from_secs(30),
        inspect_timeout: Duration::from_secs(5),
    });

    // Hold check #1 (started while Wired) at inspect_gate.
    let started1 = Arc::new(Notify::new());
    let release1 = Arc::new(Notify::new());
    backend.set_inspect_gate(Some((started1.clone(), release1.clone())));

    let pool1 = pool.clone();
    let check1 = tokio::spawn(async move { pool1.assess_host().await });
    timeout(Duration::from_secs(2), started1.notified())
        .await
        .expect("check #1 should start inspect_host");

    // Switch host to pure wireless and remove gate so check #2 completes immediately.
    backend.set_inspect_gate(None);
    backend.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let check2_res = pool.assess_host().await.unwrap();
    assert_eq!(check2_res.primary_uplink, PrimaryUplinkKind::Wireless);
    assert!(!pool.permit_snapshot().allowed);

    // Release check #1 returning stale Wired -> MUST be discarded!
    backend.set_primary_uplink(PrimaryUplinkKind::Wired);
    release1.notify_waiters();
    let check1_res = timeout(Duration::from_secs(2), check1)
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    assert!(
        !pool.permit_snapshot().allowed,
        "stale earlier check #1 must NOT re-grant permit after newer check #2 revoked it"
    );
    assert_eq!(
        check1_res.primary_uplink,
        PrimaryUplinkKind::Wireless,
        "stale check #1 must return authoritative current assessment, not discarded Wired result"
    );
}

/// Blocking #1 repro (peer change): when `set_uplink_hint` changes the platform peer while a
/// check is in flight, the in-flight check for the old peer epoch MUST be discarded.
#[tokio::test]
async fn r3b_repro_peer_change_discards_in_flight_check_from_old_peer_epoch() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint,
    );

    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    backend.set_inspect_gate(Some((started.clone(), release.clone())));

    let pool1 = pool.clone();
    let check1 = tokio::spawn(async move { pool1.assess_host().await });
    timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("check #1 should start");

    // Change platform peer hint while check #1 is in flight.
    pool.set_uplink_hint(UplinkHint {
        platform_peer_ip: Some(Ipv4Addr::new(198, 51, 100, 99)),
        ..UplinkHint::default()
    });
    release.notify_waiters();

    let res = timeout(Duration::from_secs(2), check1)
        .await
        .unwrap()
        .unwrap();
    assert!(
        res.is_err(),
        "stale check from old peer epoch must not grant permit when current permit is closed: {res:?}"
    );
    assert!(!pool.permit_snapshot().allowed);
}

/// Blocking #3 repro: concurrent startup recovery and monitor maintenance recovery must NOT enter
/// `backend.recover_leftover_state()` more than once / concurrently when the first succeeds.
#[tokio::test]
async fn r3b_repro_concurrent_recovery_serialized_and_deduplicated() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.set_leftover_dirty_state("wlan0", true);
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint,
    );

    pool.refresh_permit_and_maintain().await;
    let count_after_monitor = backend
        .events()
        .iter()
        .filter(|e| matches!(e, MockWifiEvent::RecoverLeftoverState))
        .count();
    assert_eq!(count_after_monitor, 1);

    pool.recover_on_startup().await.unwrap();
    let count_after_startup = backend
        .events()
        .iter()
        .filter(|e| matches!(e, MockWifiEvent::RecoverLeftoverState))
        .count();
    assert_eq!(
        count_after_startup, 1,
        "recover_on_startup must not re-run backend recovery after monitor already completed it"
    );
}

/// Blocking #3 repro: when recovery skips a protected leftover NIC, `recover_leftover_state`
/// returns `Err`, so `recovery_pending` stays `true` and a subsequent retry cleans it once safe.
#[tokio::test]
async fn r3b_repro_skipped_protected_recovery_keeps_retry_pending() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(2);
    backend.set_leftover_dirty_state("wlan0", true);
    backend.set_leftover_dirty_state("wlan1", true);
    backend.set_nic_primary_uplink("wlan0", true);
    backend.set_primary_uplink(PrimaryUplinkKind::Wired);

    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint,
    );

    // First recovery cleans wlan1 but skips protected wlan0 -> MUST return Err!
    let err = pool.recover_on_startup().await.unwrap_err();
    assert!(matches!(err, WifiError::PermissionDenied(_)));
    assert!(!backend.nic_snapshot("wlan1").unwrap().leftover_dirty_state);
    assert!(backend.nic_snapshot("wlan0").unwrap().leftover_dirty_state);

    // Protection lifted -> monitor retry runs recovery again and finishes wlan0!
    backend.set_nic_primary_uplink("wlan0", false);
    pool.refresh_permit_and_maintain().await;
    assert!(!backend.nic_snapshot("wlan0").unwrap().leftover_dirty_state);
    assert!(backend.all_nics_clean());
}

/// Blocking #2 cross-platform Windows pure-logic test: cancelling the outer guard mid-connect
/// (after `apply_ip_isolation`, before `apply_dns_isolation` / `wlan_connect` / post-DHCP writes)
/// MUST stop the blocking worker before issuing any subsequent OS NIC write.
#[test]
fn r3b_windows_connect_flow_stops_immediately_on_outer_cancellation() {
    const PRIMARY_GUID: &str = "{11111111-1111-1111-1111-111111111111}";
    const SECONDARY_GUID: &str = "{22222222-2222-2222-2222-222222222222}";

    struct FakeWinConnectOps {
        steps: Mutex<Vec<&'static str>>,
        cancel_on_step: &'static str,
        cancel_guard: Mutex<Option<crate::wifi::permit::CancelOnDrop>>,
        snap: UplinkProtectionSnapshot,
    }

    impl FakeWinConnectOps {
        fn record(&self, step: &'static str) {
            self.steps.lock().unwrap().push(step);
            if step == self.cancel_on_step {
                // Simulate outer async future being dropped/cancelled while worker is mid-step!
                let _ = self.cancel_guard.lock().unwrap().take();
            }
        }
    }

    impl WindowsConnectOps for FakeWinConnectOps {
        fn snapshot_uplink(&self, _hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
            Ok(self.snap.clone())
        }
        fn capture_baseline_and_record(
            &self,
            _canonical: &str,
            _if_index: u32,
        ) -> WifiResult<bool> {
            self.record("baseline");
            Ok(true)
        }
        fn apply_ip_isolation(
            &self,
            _if_index: u32,
            permit: &dyn WifiWritePermit,
        ) -> WifiResult<()> {
            permit.check()?;
            self.record("apply_ip");
            Ok(())
        }
        fn apply_dns_isolation(
            &self,
            _canonical: &str,
            permit: &dyn WifiWritePermit,
        ) -> WifiResult<()> {
            permit.check()?;
            self.record("apply_dns");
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
            self.record("wlan_connect");
            Ok(())
        }
        fn poll_acm_slice(&self, _slice: Duration) -> WifiResult<Option<()>> {
            self.record("acm");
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
            self.record("disable_bg_scan");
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
            self.record("dhcp_poll");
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
            self.record("delete_default_routes");
            Ok(1)
        }
        fn reapply_dns_after_dhcp(
            &self,
            _canonical: &str,
            permit: &dyn WifiWritePermit,
        ) -> WifiResult<()> {
            permit.check()?;
            self.record("reapply_dns");
            Ok(())
        }
        fn sleep_slice(&self, _slice: Duration) {}
    }

    let wired = AdapterIpSnapshot {
        nic_id: PRIMARY_GUID.to_owned(),
        friendly_name: "Ethernet".into(),
        description: "Intel Ethernet".into(),
        if_index: 7,
        ipv6_if_index: 7,
        if_type: 6,
        oper_up: true,
        mac_address: None,
        ipv4_addrs: vec![crate::wifi::windows_ip::Ipv4CidrSerde::from(Ipv4Cidr::new(
            Ipv4Addr::new(203, 0, 113, 10),
            24,
        ))],
        ipv6_addrs: Vec::new(),
        gateway_ips: vec![Ipv4Addr::new(203, 0, 113, 1)],
        dhcp_server_ip: None,
        dns_servers_v4: Vec::new(),
        ipv4_metric: 25,
        ..AdapterIpSnapshot::default()
    }
    .with_physical_wired_proof();
    let secondary = AdapterIpSnapshot {
        nic_id: SECONDARY_GUID.to_owned(),
        friendly_name: "Wi-Fi 2".into(),
        description: "USB Wi-Fi".into(),
        if_index: 14,
        ipv6_if_index: 14,
        if_type: 71,
        oper_up: true,
        mac_address: None,
        ipv4_addrs: Vec::new(),
        ipv6_addrs: Vec::new(),
        gateway_ips: Vec::new(),
        dhcp_server_ip: None,
        dns_servers_v4: Vec::new(),
        ipv4_metric: 50,
        ..AdapterIpSnapshot::default()
    };
    let routes = vec![DefaultRouteEntry {
        if_index: 7,
        next_hop: Ipv4Addr::new(203, 0, 113, 1),
        route_metric: 0,
        interface_metric: 25,
    }];
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
        protected_if_indices: vec![7],
        ..Default::default()
    };
    let snap = UplinkProtectionSnapshot::build_with_v6(
        hint.clone(),
        vec![wired, secondary],
        routes,
        Vec::new(),
        Some(7),
    );

    // Cancel immediately after `apply_ip` -> MUST NOT run `apply_dns`, `wlan_connect`, or DHCP!
    let base_permit = WifiPermitLease::always_valid_for_unit_tests(SECONDARY_GUID);
    let (worker_permit, cancel_guard) = base_permit.with_cancel_on_drop();
    let ops = FakeWinConnectOps {
        steps: Mutex::new(Vec::new()),
        cancel_on_step: "apply_ip",
        cancel_guard: Mutex::new(Some(cancel_guard)),
        snap: snap.clone(),
    };
    let err = execute_guarded_windows_connect(
        SECONDARY_GUID,
        "Brother VC-500W 4001",
        None,
        None,
        Duration::from_secs(2),
        &hint,
        &worker_permit,
        &ops,
    )
    .unwrap_err();
    assert!(matches!(err, WifiError::Disconnected(_)));
    assert_eq!(*ops.steps.lock().unwrap(), vec!["baseline", "apply_ip"]);

    // Cancel during ACM wait -> MUST NOT call `disable_background_scan` or post-DHCP writes!
    let (worker_permit2, cancel_guard2) = base_permit.with_cancel_on_drop();
    let ops2 = FakeWinConnectOps {
        steps: Mutex::new(Vec::new()),
        cancel_on_step: "acm",
        cancel_guard: Mutex::new(Some(cancel_guard2)),
        snap: snap.clone(),
    };
    let err2 = execute_guarded_windows_connect(
        SECONDARY_GUID,
        "Brother VC-500W 4001",
        None,
        None,
        Duration::from_secs(2),
        &hint,
        &worker_permit2,
        &ops2,
    )
    .unwrap_err();
    assert!(matches!(err2, WifiError::Disconnected(_)));
    assert_eq!(
        *ops2.steps.lock().unwrap(),
        vec!["baseline", "apply_ip", "apply_dns", "wlan_connect", "acm"]
    );

    // Cancel during scan polling -> MUST NOT read APs after cancellation!
    struct FakeWinScanOps {
        snap: UplinkProtectionSnapshot,
        cancel_guard: Mutex<Option<crate::wifi::permit::CancelOnDrop>>,
        read_called: AtomicUsize,
    }
    impl WindowsScanOps for FakeWinScanOps {
        fn snapshot_uplink(&self, _hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
            Ok(self.snap.clone())
        }
        fn issue_wlan_scan(
            &self,
            _canonical: &str,
            permit: &dyn WifiWritePermit,
        ) -> WifiResult<()> {
            permit.check()
        }
        fn poll_scan_slice(&self, _slice: Duration) -> WifiResult<Option<()>> {
            let _ = self.cancel_guard.lock().unwrap().take();
            Ok(None)
        }
        fn read_scanned_aps(&self, _canonical: &str) -> WifiResult<Vec<ScannedWifiAp>> {
            self.read_called.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
    }
    let (scan_permit, scan_cancel) = base_permit.with_cancel_on_drop();
    let scan_ops = FakeWinScanOps {
        snap: snap.clone(),
        cancel_guard: Mutex::new(Some(scan_cancel)),
        read_called: AtomicUsize::new(0),
    };
    let scan_err = execute_guarded_windows_scan(
        SECONDARY_GUID,
        &hint,
        Duration::from_secs(2),
        &scan_permit,
        &scan_ops,
    )
    .unwrap_err();
    assert!(matches!(scan_err, WifiError::Disconnected(_)));
    assert_eq!(scan_ops.read_called.load(Ordering::SeqCst), 0);

    // Cancelled permit on Windows disconnect/recover performs ZERO OS writes and keeps restore file.
    let dir = std::env::temp_dir().join(format!("lp-win-cancel-disc-{}", uuid::Uuid::new_v4()));
    let store = WindowsNicRestoreStore::new(&dir);
    store
        .record_if_absent(WindowsNicRestoreEntry {
            nic_id: SECONDARY_GUID.to_owned(),
            if_index: Some(14),
            ip_interface: WindowsIpInterfaceSnapshot {
                use_automatic_metric: true,
                metric: 50,
                disable_default_routes: false,
            },
            dns: Some(crate::wifi::windows_ip::isolated_dns_target()),
            profile_name: Some("lp-agent-wd-test-DIRECT-TEST".into()),
            ssid: Some("DIRECT-TEST".into()),
            bssid: None,
            restore_state: Default::default(),
            captured_at: 1,
        })
        .unwrap();
    struct CountingNicOps {
        snap: UplinkProtectionSnapshot,
        writes: AtomicUsize,
    }
    impl WindowsNicOps for CountingNicOps {
        fn snapshot_uplink(&self, _hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
            Ok(self.snap.clone())
        }
        fn query_current_association(&self, _canonical_nic: &str) -> WindowsLiveAssociation {
            WindowsLiveAssociation::Associated {
                is_temporary_profile: true,
                profile_name: "lp-agent-wd-test-DIRECT-TEST".into(),
                ssid: "DIRECT-TEST".into(),
                bssid: None,
            }
        }
        fn disconnect_wlan(&self, _canonical_nic: &str) -> WifiResult<()> {
            self.writes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn delete_default_routes(&self, _if_index: u32) {
            self.writes.fetch_add(1, Ordering::SeqCst);
        }
        fn restore_ip(
            &self,
            _if_index: u32,
            _canonical_nic: &str,
            _settings: &WindowsIpInterfaceSnapshot,
        ) -> WindowsRestoreOpOutcome {
            self.writes.fetch_add(1, Ordering::SeqCst);
            WindowsRestoreOpOutcome::Applied
        }
        fn restore_dns(
            &self,
            _canonical_nic: &str,
            _settings: &WindowsDnsSnapshot,
        ) -> WindowsRestoreOpOutcome {
            self.writes.fetch_add(1, Ordering::SeqCst);
            WindowsRestoreOpOutcome::Applied
        }
    }
    let (cancelled_permit, cancel_now) = base_permit.with_cancel_on_drop();
    drop(cancel_now);
    let nic_ops = CountingNicOps {
        snap,
        writes: AtomicUsize::new(0),
    };
    let cache = UplinkHintCache::new();
    assert!(
        execute_guarded_disconnect(
            SECONDARY_GUID,
            Some(14),
            true,
            false,
            WindowsExpectedAssociation::default(),
            Some(&hint),
            &cache,
            &store,
            &cancelled_permit,
            &nic_ops,
        )
        .is_err()
    );
    assert!(
        execute_guarded_recover(
            &std::collections::HashSet::new(),
            &cache,
            &store,
            &cancelled_permit,
            &nic_ops
        )
        .is_err()
    );
    assert_eq!(nic_ops.writes.load(Ordering::SeqCst), 0);
    assert!(store.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
