use super::*;
use crate::{
    catalog::load_embedded_catalog,
    logging::{RollingFileLogger, read_recent_logs, set_global_logger, test_global_logger_lock},
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiNic},
        uplink::WifiUplinkPolicy,
    },
};
use lp_agent_proto::CatalogWifiDirectRule;
use std::{net::Ipv4Addr, time::Duration};

fn rule_for_model(model: &str) -> CatalogWifiDirectRule {
    let catalog = load_embedded_catalog();
    catalog
        .models
        .into_iter()
        .find(|m| m.model == model)
        .and_then(|m| m.wifi_direct)
        .unwrap_or_else(|| panic!("missing wifi_direct rule for {model}"))
}

fn acquire_req<'a>(
    device_key: &'a str,
    ssid: &'a str,
    security: WifiSecurityKind,
    rule: Option<&'a CatalogWifiDirectRule>,
    purpose: WifiAcquirePurpose,
) -> WifiAcquireRequest<'a> {
    WifiAcquireRequest {
        device_key,
        ssid,
        bssid: None,
        security,
        catalog_rule: rule,
        explicit_passphrase: None,
        purpose,
        connect_timeout: Some(Duration::from_secs(5)),
    }
}

#[tokio::test]
async fn single_wifi_primary_uplink_is_never_touched_and_disables_wifi_direct() {
    let (backend, hint) = MockWifiDirectBackend::with_single_wifi_uplink_only();
    backend.add_ap(MockWifiAp::brother_vc500w(1, "1234"));
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    let assessment = pool.assess_host().await.unwrap();
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert!(!assessment.can_connect());
    assert_eq!(pool.scan().await, Err(WifiError::WirelessUplinkDisabled));

    let vc_rule = rule_for_model("VC-500W");
    let err = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 1234",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .err()
        .expect("must refuse on pure WLAN");
    assert_eq!(err, WifiError::WirelessUplinkDisabled);
    assert!(!backend.nic_snapshot("wlan0").unwrap().touched_by_agent);
}

#[tokio::test]
async fn wired_uplink_plus_secondary_wifi_uses_only_secondary_nic() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_vc500w(1, "4321"));
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    let assessment = pool.assess_host().await.unwrap();
    assert_eq!(assessment.host_status, WifiDirectHostStatus::Ready);
    assert_eq!(assessment.eligible_nic_ids, vec!["wlan0"]);

    let scan = pool.scan().await.unwrap();
    assert_eq!(scan.scanned_nic_id, "wlan0");
    assert_eq!(scan.aps.len(), 1);

    let vc_rule = rule_for_model("VC-500W");
    let guard = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 4321",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(guard.nic_id(), "wlan0");
    assert_eq!(guard.adapter_id(), "wifi:wlan0");
    guard.finish().await;

    pool.disconnect_all_and_restore().await.unwrap();
    assert!(backend.all_nics_clean());
}

#[tokio::test]
async fn user_occupied_secondary_wifi_not_preempted_unless_explicitly_allowed() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(0);
    // Secondary NIC `wlan1` is currently connected to user's own Wi-Fi (SSID hidden by location).
    backend.add_nic(MockWifiNic::user_occupied_secondary(
        1,
        None,
        Ipv4Addr::new(192, 0, 2, 55),
    ));
    backend.add_ap(MockWifiAp::brother_vc500w(1, "1111"));
    let vc_rule = rule_for_model("VC-500W");

    // Default D3 policy: must refuse and leave user Wi-Fi untouched.
    let pool_default = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint.clone(),
    );
    assert_eq!(
        pool_default.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::UserWifiBusy
    );
    assert_eq!(
        pool_default
            .acquire(acquire_req(
                "020000020001",
                "Brother VC-500W 1111",
                WifiSecurityKind::Open,
                Some(&vc_rule),
                WifiAcquirePurpose::PrintJob,
            ))
            .await
            .err(),
        Some(WifiError::UserWifiBusy)
    );
    assert!(!backend.nic_snapshot("wlan1").unwrap().touched_by_agent);

    // Explicit allowlist (`wlan1`): explicitly authorized secondary NIC is permitted under wired uplink.
    let cfg = WifiDirectConfig {
        uplink_policy: WifiUplinkPolicy {
            allowed_interfaces: vec!["wlan1".into()],
        },
        ..Default::default()
    };
    let pool_allowed = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        cfg,
        hint,
    );
    let guard = pool_allowed
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 1111",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(guard.nic_id(), "wlan1");
    guard.finish().await;
    pool_allowed.disconnect_all_and_restore().await.unwrap();
}

#[tokio::test]
async fn location_permission_denied_blocks_scan_but_direct_connect_by_known_ssid_succeeds() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "ERROR_ACCESS_DENIED".into(),
    )));
    // Mark AP hidden from scan to double-verify zero dependency on scan results.
    let mut ap = MockWifiAp::brother_ql810w(1, "12345");
    ap.visible_in_scan = false;
    backend.add_ap(ap);

    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    assert!(matches!(
        pool.scan().await,
        Err(WifiError::LocationPermissionDenied(_))
    ));
    let assessment = pool.assess_host().await.unwrap();
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::LocationPermissionDenied
    );
    assert!(assessment.can_connect());

    // Direct connect by known SSID works seamlessly even while scan is blocked.
    let ql_rule = rule_for_model("QL-810W");
    let guard = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-12345_QL-810W",
            WifiSecurityKind::Wpa2Psk,
            Some(&ql_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(guard.lease().ssid, "DIRECT-12345_QL-810W");
    guard.finish().await;

    // Once location permission is re-enabled and NIC is idle, scan succeeds and restores Ready.
    pool.disconnect(None, None).await.unwrap();
    backend.set_scan_error(None);
    let scan_ok = pool.scan().await.unwrap();
    assert_eq!(scan_ok.host_status, WifiDirectHostStatus::Ready);
    assert_eq!(
        pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::Ready
    );
}

#[tokio::test(start_paused = true)]
async fn sticky_reuse_avoids_reconnect_and_auto_disconnects_after_90s_idle() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_pt_p950nw(1, "54321"));
    let rule = rule_for_model("PT-P950NW");
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    // Job 1 connects and enters StickyIdle (90 s timer starts).
    let g1 = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-54321_PT-P950NW",
            WifiSecurityKind::Wpa2Psk,
            Some(&rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(
        backend.connect_attempts_for_ssid("DIRECT-54321_PT-P950NW"),
        1
    );
    g1.finish().await;
    assert!(pool.is_device_connected("020000020001"));

    // 50 s later: Job 2 reuses the live sticky connection with 0 new connect calls and refreshes
    // the 90 s timer (new expiry = t + 140 s).
    tokio::time::advance(Duration::from_secs(50)).await;
    tokio::task::yield_now().await;
    let g2 = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-54321_PT-P950NW",
            WifiSecurityKind::Wpa2Psk,
            Some(&rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(
        backend.connect_attempts_for_ssid("DIRECT-54321_PT-P950NW"),
        1
    );
    g2.finish().await;

    // 89 s after Job 2 (past Job 1's original 90 s timer): MUST still be connected.
    tokio::time::advance(Duration::from_secs(89)).await;
    tokio::task::yield_now().await;
    assert!(pool.is_device_connected("020000020001"));
    assert_eq!(backend.disconnect_count_for_nic("wlan0"), 0);

    // 2 s later (91 s after Job 2): one-shot timer disconnects automatically and restores OS state.
    tokio::time::advance(Duration::from_secs(2)).await;
    tokio::task::yield_now().await;
    assert!(!pool.is_device_connected("020000020001"));
    assert_eq!(backend.disconnect_count_for_nic("wlan0"), 1);
    assert!(backend.all_nics_clean());
}

#[tokio::test(start_paused = true)]
async fn background_poll_never_connects_never_switches_and_never_extends_sticky_timer() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_vc500w(1, "1001"));
    backend.add_ap(MockWifiAp::brother_vc500w(2, "1002"));
    let vc_rule = rule_for_model("VC-500W");
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    // While disconnected: background poll must NOT connect.
    assert_eq!(
        pool.acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 1001",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::BackgroundPoll,
        ))
        .await
        .err(),
        Some(WifiError::NotConnected)
    );
    assert_eq!(backend.connect_attempts_for_ssid("Brother VC-500W 1001"), 0);

    // Print job connects Printer A -> enters StickyIdle (expires at t = 90 s).
    let g_a = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 1001",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    g_a.finish().await;

    // Background poll for Printer B must NOT switch Wi-Fi or preempt Printer A.
    assert_eq!(
        pool.acquire(acquire_req(
            "020000020002",
            "Brother VC-500W 1002",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::BackgroundPoll,
        ))
        .await
        .err(),
        Some(WifiError::NotConnected)
    );
    assert_eq!(backend.connect_attempts_for_ssid("Brother VC-500W 1002"), 0);
    assert!(pool.is_device_connected("020000020001"));

    // Repeated background polls for Printer A at t=40 s and t=75 s succeed WITHOUT extending the
    // original 90 s sticky deadline.
    for delta in [40u64, 35u64] {
        tokio::time::advance(Duration::from_secs(delta)).await;
        tokio::task::yield_now().await;
        let poll_guard = pool
            .acquire(acquire_req(
                "020000020001",
                "Brother VC-500W 1001",
                WifiSecurityKind::Open,
                Some(&vc_rule),
                WifiAcquirePurpose::BackgroundPoll,
            ))
            .await
            .unwrap();
        poll_guard.finish().await;
    }
    assert_eq!(backend.connect_attempts_for_ssid("Brother VC-500W 1001"), 1);

    // At t = 91 s (only 16 s after the last background poll), sticky timer MUST still expire!
    tokio::time::advance(Duration::from_secs(16)).await;
    tokio::task::yield_now().await;
    assert!(!pool.is_device_connected("020000020001"));
    assert!(backend.all_nics_clean());
}

#[tokio::test(start_paused = true)]
async fn preemption_respects_active_jobs_and_evicts_lru_sticky_on_multi_nic() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(2);
    backend.add_ap(MockWifiAp::brother_vc500w(1, "2001"));
    backend.add_ap(MockWifiAp::brother_vc500w(2, "2002"));
    backend.add_ap(MockWifiAp::brother_vc500w(3, "2003"));
    let vc_rule = rule_for_model("VC-500W");
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    // Dual secondary NICs allow Printer A and Printer B to print concurrently without preemption.
    let g_a = pool
        .acquire(acquire_req(
            "020000020001",
            "Brother VC-500W 2001",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    let g_b = pool
        .acquire(acquire_req(
            "020000020002",
            "Brother VC-500W 2002",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_ne!(g_a.nic_id(), g_b.nic_id());
    assert_eq!(g_a.nic_id(), "wlan0");
    assert_eq!(g_b.nic_id(), "wlan1");

    // While both NICs are ActiveBusy, Printer C is rejected with NicBusy (never preempts printing).
    assert!(matches!(
        pool.acquire(acquire_req(
            "020000020003",
            "Brother VC-500W 2003",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await,
        Err(WifiError::NicBusy(_))
    ));

    // Printer A finishes first (t = 0), Printer B finishes later (t = 10 s).
    g_a.finish().await;
    tokio::time::advance(Duration::from_secs(10)).await;
    g_b.finish().await;

    // Printer C arrives -> preempts LRU sticky slot (`wlan0` holding A), leaving B untouched on `wlan1`.
    let g_c = pool
        .acquire(acquire_req(
            "020000020003",
            "Brother VC-500W 2003",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(g_c.nic_id(), "wlan0");
    assert!(!pool.is_device_connected("020000020001"));
    assert!(pool.is_device_connected("020000020002"));
    assert!(pool.is_device_connected("020000020003"));

    g_c.finish().await;
    pool.disconnect_all_and_restore().await.unwrap();
    assert!(backend.all_nics_clean());
}

#[tokio::test]
async fn documented_default_password_tries_once_then_stops_until_admin_sets_password() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    // Simulate a new-batch QL-810W whose per-unit passphrase differs from documented `81012345`.
    backend.add_ap(MockWifiAp::brother_ql810w(1, "12345").with_passphrase("synth-wdp-99"));
    backend.add_ap(MockWifiAp::brother_td2350d(2, "67890", "synth-td-88"));

    let ql_rule = rule_for_model("QL-810W");
    let td_rule = rule_for_model("TD-2350D (203 dpi)");
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig::default(),
        hint,
    );

    // 1. TD-2350D (UserRequired) makes ZERO connect attempts until password is set.
    assert_eq!(
        pool.acquire(acquire_req(
            "020000020002",
            "DIRECT-67890_TD-2350D",
            WifiSecurityKind::Wpa2Psk,
            Some(&td_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .err(),
        Some(WifiError::CredentialRequired)
    );
    assert_eq!(
        backend.connect_attempts_for_ssid("DIRECT-67890_TD-2350D"),
        0
    );

    // 2. QL-810W tries documented default ONCE, fails AuthFailed, and refuses further retries.
    assert!(matches!(
        pool.acquire(acquire_req(
            "020000020001",
            "DIRECT-12345_QL-810W",
            WifiSecurityKind::Wpa2Psk,
            Some(&ql_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await,
        Err(WifiError::AuthFailed(_))
    ));
    assert_eq!(backend.connect_attempts_for_ssid("DIRECT-12345_QL-810W"), 1);
    assert_eq!(
        pool.credential_state(
            "020000020001",
            "DIRECT-12345_QL-810W",
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk
        ),
        WifiCredentialState::AuthFailed
    );

    // Second acquire MUST fail locally without touching the AP again.
    assert!(matches!(
        pool.acquire(acquire_req(
            "020000020001",
            "DIRECT-12345_QL-810W",
            WifiSecurityKind::Wpa2Psk,
            Some(&ql_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await,
        Err(WifiError::AuthFailed(_))
    ));
    assert_eq!(backend.connect_attempts_for_ssid("DIRECT-12345_QL-810W"), 1);

    // 3. After administrator sets the real synthetic passphrase, connection succeeds.
    pool.set_credential(
        "020000020001",
        "DIRECT-12345_QL-810W",
        SecretPassphrase::new("synth-wdp-99"),
    )
    .unwrap();
    let guard = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-12345_QL-810W",
            WifiSecurityKind::Wpa2Psk,
            Some(&ql_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    assert_eq!(backend.connect_attempts_for_ssid("DIRECT-12345_QL-810W"), 2);
    guard.finish().await;
    assert_eq!(
        pool.credential_state(
            "020000020001",
            "DIRECT-12345_QL-810W",
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk
        ),
        WifiCredentialState::Configured
    );
    pool.disconnect_all_and_restore().await.unwrap();
}

#[tokio::test]
async fn mid_connection_drop_subnet_conflict_disconnect_protection_and_recovery() {
    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.set_leftover_dirty_state("wlan0", true);
    backend.add_ap(MockWifiAp::epson_lw_z5000(1, "0001"));
    let epson_rule = rule_for_model("LW-Z5000");

    let state_dir = std::env::temp_dir().join(format!("lp-agent-wd-pool-{}", uuid::Uuid::new_v4()));
    let secrets = Arc::new(WifiSecretStore::open(&state_dir).unwrap());
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        secrets,
        WifiDirectConfig::default(),
        hint.clone(),
    );

    // 1. Startup recovery cleans leftover crash isolation state.
    assert!(!backend.all_nics_clean());
    pool.recover_on_startup().await.unwrap();
    assert!(backend.all_nics_clean());

    // 2. Connect -> while ActiveBusy(PrintJob), manual disconnect & clear_credential are refused.
    pool.set_credential(
        "020000020001",
        "DIRECT-LW-Z50000001",
        SecretPassphrase::new("12345678"),
    )
    .unwrap();
    let mut g = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-LW-Z50000001",
            WifiSecurityKind::Wpa2Psk,
            Some(&epson_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    assert_eq!(
        pool.disconnect(Some("020000020001"), None).await,
        Err(WifiError::DeviceBusyPrinting)
    );
    assert_eq!(
        pool.clear_credential("020000020001").await,
        Err(WifiError::DeviceBusyPrinting)
    );

    // 3. Marking link broken disconnects immediately on finish (does NOT enter StickyIdle).
    g.mark_link_broken();
    g.finish().await;
    assert!(!pool.is_device_connected("020000020001"));
    assert!(backend.all_nics_clean());

    // 4. Reconnect -> simulate sudden external link drop during StickyIdle.
    let g2 = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-LW-Z50000001",
            WifiSecurityKind::Wpa2Psk,
            Some(&epson_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    g2.finish().await;
    backend.simulate_disconnect("wlan0");

    // BackgroundPoll sees the drop via `query_status` and returns NotConnected without reconnecting.
    assert_eq!(
        pool.acquire(acquire_req(
            "020000020001",
            "DIRECT-LW-Z50000001",
            WifiSecurityKind::Wpa2Psk,
            Some(&epson_rule),
            WifiAcquirePurpose::BackgroundPoll,
        ))
        .await
        .err(),
        Some(WifiError::NotConnected)
    );
    assert!(!pool.is_device_connected("020000020001"));

    // 5. Overlapping subnet with distinct IP succeeds (interface-bound sockets isolate traffic),
    // while scanning skips the sticky NIC with NicBusy instead of disrupting it.
    let mut overlap_ok = MockWifiAp::brother_vc500w(3, "8888");
    overlap_ok.assigned_local_ip = Ipv4Addr::new(203, 0, 113, 42);
    backend.add_ap(overlap_ok);
    let vc_rule = rule_for_model("VC-500W");
    let g_overlap = pool
        .acquire(acquire_req(
            "020000020003",
            "Brother VC-500W 8888",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::InteractiveOp,
        ))
        .await
        .unwrap();
    assert_eq!(g_overlap.lease().local_ip, Ipv4Addr::new(203, 0, 113, 42));
    g_overlap.finish().await;
    assert!(matches!(pool.scan().await, Err(WifiError::NicBusy(_))));
    pool.disconnect(Some("020000020003"), None).await.unwrap();

    // Exact local IP collision with primary uplink (`203.0.113.10`) is aborted & cleaned up.
    let mut colliding = MockWifiAp::brother_vc500w(2, "9999");
    colliding.assigned_local_ip = hint.platform_local_ip.unwrap();
    backend.add_ap(colliding);
    assert!(matches!(
        pool.acquire(acquire_req(
            "020000020002",
            "Brother VC-500W 9999",
            WifiSecurityKind::Open,
            Some(&vc_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await,
        Err(WifiError::SubnetConflict(_))
    ));
    assert!(backend.all_nics_clean());

    // Reconnect after external drop works for PrintJob; clear_credential disconnects & removes file.
    let g_reconn = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-LW-Z50000001",
            WifiSecurityKind::Wpa2Psk,
            Some(&epson_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    g_reconn.finish().await;
    assert_eq!(
        pool.slot_summaries().get("wlan0"),
        Some(&PoolSlotSummary::StickyIdle {
            device_key: "020000020001".into(),
            ssid: "DIRECT-LW-Z50000001".into(),
        })
    );
    assert!(pool.clear_credential("020000020001").await.unwrap());
    assert!(!pool.is_device_connected("020000020001"));
    assert!(
        !state_dir
            .join(crate::wifi::secrets::WIFI_SECRETS_FILE)
            .exists()
    );
    let _ = std::fs::remove_dir_all(&state_dir);
}

#[tokio::test]
async fn pool_and_mock_events_and_logs_never_leak_passphrases() {
    const SYNTH_SECRET: &str = "synth-zero-leak-pw-7744";

    let _lock = test_global_logger_lock().lock().await;
    let dir = std::env::temp_dir().join(format!("lp-agent-wd-log-{}", uuid::Uuid::new_v4()));
    let logger = Arc::new(RollingFileLogger::new(&dir, false));
    let prev = set_global_logger(Some(logger.clone()));

    let (backend, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    backend.add_ap(MockWifiAp::brother_td2350d(1, "11111", SYNTH_SECRET));
    let td_rule = rule_for_model("TD-2350D (300 dpi)");
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::open(&dir).unwrap()),
        WifiDirectConfig::default(),
        hint,
    );

    pool.set_credential(
        "020000020001",
        "DIRECT-11111_TD-2350D",
        SecretPassphrase::new(SYNTH_SECRET),
    )
    .unwrap();
    let g = pool
        .acquire(acquire_req(
            "020000020001",
            "DIRECT-11111_TD-2350D",
            WifiSecurityKind::Wpa2Psk,
            Some(&td_rule),
            WifiAcquirePurpose::PrintJob,
        ))
        .await
        .unwrap();
    g.finish().await;
    pool.disconnect_all_and_restore().await.unwrap();

    let events_dbg = format!("{:?}", backend.events());
    assert!(!events_dbg.contains(SYNTH_SECRET));

    logger.close_file_sink();
    set_global_logger(prev);
    if let Some(log_text) = read_recent_logs(&dir, 200).unwrap() {
        assert!(!log_text.contains(SYNTH_SECRET));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
