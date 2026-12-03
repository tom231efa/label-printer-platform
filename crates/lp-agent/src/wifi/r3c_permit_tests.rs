//! Round-3 regression tests for Blocking #5 (permit evidence carries `peer_epoch` premise and
//! Windows diagnostic entry derives missing credentials as `PlatformPeerState::Unknown`).

use crate::{
    state::{StateStore, StoredCredentials},
    wifi::{
        PlatformPeerState, PrimaryUplinkKind, UplinkHint, WifiError,
        mock::MockWifiDirectBackend,
        permit::{WifiPermitAuthority, WifiPermitConfig},
        pool::WifiConnectionPool,
        secrets::WifiSecretStore,
        uplink::{
            WifiDirectConfig, WifiHostAssessment, derive_uplink_hint_for_optional_server,
            derive_uplink_hint_from_state_dir,
        },
        windows_ip::{
            AdapterIpSnapshot, DefaultRouteEntry, IF_TYPE_IEEE80211_CONST, Ipv4CidrSerde,
            guard::UplinkProtectionSnapshot,
        },
    },
};
use lp_agent_proto::WifiDirectHostStatus;
use std::{collections::HashSet, fs, net::Ipv4Addr, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout};

fn fast_pool_config() -> WifiDirectConfig {
    WifiDirectConfig {
        idle_timeout: Duration::from_secs(30),
        scan_interval: Duration::from_secs(60),
        scan_timeout: Duration::from_secs(2),
        connect_timeout: Duration::from_secs(2),
        offline_miss_threshold: 2,
        uplink_policy: Default::default(),
    }
}

fn wired_assessment(nics: &[&str]) -> WifiHostAssessment {
    WifiHostAssessment {
        primary_uplink: PrimaryUplinkKind::Wired,
        host_status: WifiDirectHostStatus::Ready,
        interfaces: Vec::new(),
        eligible_nic_ids: nics.iter().map(|s| (*s).to_owned()).collect(),
        scan_restricted_by_location: false,
    }
}

/// Blocking #5 repro #1: changing the platform peer MUST immediately invalidate every already
/// issued permit handle (`WifiPermitLease`, `WifiCleanupPermit`, `WifiRecoveryPermit`) and
/// prevent minting any new permit until a fresh check under the new peer epoch proves `Wired`.
#[tokio::test]
async fn r3c_blocking5_peer_change_immediately_invalidates_existing_and_new_permits() {
    let (backend, hint_a) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let pool = WifiConnectionPool::new(
        Arc::new(backend.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_pool_config(),
        hint_a,
    );

    let first = pool.assess_host().await.expect("initial wired assess");
    assert_eq!(first.host_status, WifiDirectHostStatus::Ready);
    let old_permit = pool.issue_general_permit().expect("old permit issued");
    let old_gen = old_permit.generation();
    let old_epoch = old_permit.peer_epoch();
    assert_eq!(old_epoch, 1);
    assert!(old_permit.check().is_ok());

    // Switch platform peer WITHOUT re-assessing yet.
    pool.set_uplink_hint(UplinkHint {
        peer_state: PlatformPeerState::Resolved,
        platform_peer_ip: Some(Ipv4Addr::new(198, 51, 100, 42)),
        ..UplinkHint::default()
    });

    // 1. Existing handle MUST fail immediately and wake `wait_revoked()`.
    assert!(
        matches!(old_permit.check(), Err(WifiError::UplinkUnknown)),
        "old permit must immediately fail check() with UplinkUnknown after peer change"
    );
    let revoked_err = timeout(Duration::from_millis(200), old_permit.wait_revoked())
        .await
        .expect("old permit wait_revoked must wake immediately on peer change");
    assert!(
        matches!(revoked_err, WifiError::UplinkUnknown),
        "expected UplinkUnknown after peer change, got {revoked_err:?}"
    );

    // 2. Pool snapshot must be closed with no fresh protection evidence and cannot mint new permits.
    let snap = pool.permit_snapshot();
    assert!(!snap.allowed, "permit snapshot must close on peer change");
    assert!(snap.peer_epoch > old_epoch);
    assert!(
        !snap.has_fresh_protection_evidence,
        "old-peer protection evidence must not carry over to new peer"
    );
    assert!(
        pool.issue_general_permit().is_err(),
        "must refuse to mint new permit before fresh check under new peer"
    );
    assert!(
        pool.verify_permit_generation(old_gen, Some("wlan0"))
            .is_err(),
        "old generation must fail verify_permit_generation after peer change"
    );

    // 3. Authority-level check: on_uplink_hint_changed invalidates lease, cleanup, AND recovery permits.
    let auth = WifiPermitAuthority::new_for_tests(WifiPermitConfig::default());
    let _ = auth.update_from_assessment_for_tests(wired_assessment(&["wlan0"]), Instant::now());
    let nic_handle = auth.issue_nic_handle_for_tests("wlan0").unwrap();
    let cleanup_permit = auth
        .issue_cleanup_permit_for_tests("wlan0", "020000aa1122", "DIRECT-TEST_QL-810W")
        .unwrap();
    let recovery_permit = auth.issue_recovery_permit_for_tests().unwrap();
    assert_eq!(nic_handle.peer_epoch(), 1);
    assert_eq!(cleanup_permit.peer_epoch(), 1);
    assert_eq!(recovery_permit.peer_epoch(), 1);
    assert!(nic_handle.check().is_ok());
    assert!(cleanup_permit.check().is_ok());
    assert!(recovery_permit.check().is_ok());

    let new_epoch = auth.on_uplink_hint_changed_for_tests();
    assert_eq!(new_epoch, 2);
    assert!(matches!(nic_handle.check(), Err(WifiError::UplinkUnknown)));
    assert!(matches!(
        cleanup_permit.check(),
        Err(WifiError::UplinkUnknown)
    ));
    assert!(matches!(
        recovery_permit.check(),
        Err(WifiError::UplinkUnknown)
    ));
    assert!(auth.issue_nic_handle_for_tests("wlan0").is_err());
    assert!(
        auth.issue_cleanup_permit_for_tests("wlan0", "020000aa1122", "DIRECT-TEST_QL-810W")
            .is_err()
    );
    assert!(auth.issue_recovery_permit_for_tests().is_err());

    // 4. Fresh check under the new peer restores permits; old permit stays permanently invalid.
    let second = pool.assess_host().await.expect("fresh wired assess");
    assert_eq!(second.host_status, WifiDirectHostStatus::Ready);
    let new_permit = pool
        .issue_general_permit()
        .expect("new permit after fresh check");
    assert_eq!(new_permit.peer_epoch(), snap.peer_epoch);
    assert!(new_permit.check().is_ok());
    assert!(
        old_permit.check().is_err(),
        "old-epoch permit must remain invalid even after new peer proves wired"
    );
}

/// Blocking #5 repro #2: Windows diagnostic entry (`wifi-diag`) without pairing credentials MUST
/// derive `PlatformPeerState::Unknown` (NOT `LocalHost`) and classify the host uplink as `Unknown`
/// rather than falling back to the default wired route.
#[test]
fn r3c_blocking5_diag_missing_credentials_derives_unknown_peer_not_localhost() {
    let dir = std::env::temp_dir().join(format!("lp-r3c-diag-peer-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();

    // 1. Missing credentials.json -> Unknown (never LocalHost).
    let missing_hint = derive_uplink_hint_from_state_dir(&dir);
    assert_eq!(
        missing_hint.effective_peer_state(),
        PlatformPeerState::Unknown
    );
    assert_eq!(
        derive_uplink_hint_for_optional_server(None).effective_peer_state(),
        PlatformPeerState::Unknown
    );
    assert_eq!(
        derive_uplink_hint_for_optional_server(Some("   ")).effective_peer_state(),
        PlatformPeerState::Unknown
    );

    let wired_eth = AdapterIpSnapshot {
        nic_id: "{11111111-1111-1111-1111-111111111111}".into(),
        friendly_name: "Ethernet".into(),
        description: "Intel Ethernet".into(),
        if_index: 5,
        oper_up: true,
        ipv4_addrs: vec![Ipv4CidrSerde {
            addr: Ipv4Addr::new(192, 0, 2, 10),
            prefix_len: 24,
        }],
        ipv4_metric: 10,
        ..AdapterIpSnapshot::default()
    }
    .with_physical_wired_proof();
    let sec_wlan = AdapterIpSnapshot {
        nic_id: "{22222222-2222-2222-2222-222222222222}".into(),
        friendly_name: "Wi-Fi 2".into(),
        description: "USB Wi-Fi Adapter".into(),
        if_index: 12,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: false,
        ipv4_metric: 50,
        ..AdapterIpSnapshot::default()
    };
    let routes = vec![DefaultRouteEntry {
        if_index: 5,
        next_hop: Ipv4Addr::new(192, 0, 2, 1),
        route_metric: 0,
        interface_metric: 10,
    }];
    let wlan_ids: HashSet<String> = [sec_wlan.nic_id.clone()].into_iter().collect();

    let snap_missing = UplinkProtectionSnapshot::build(
        missing_hint,
        vec![wired_eth.clone(), sec_wlan.clone()],
        routes.clone(),
        None,
    )
    .with_wlan_nic_ids(wlan_ids.clone());
    assert_eq!(
        snap_missing.classify_primary_uplink(&wlan_ids),
        PrimaryUplinkKind::Unknown,
        "missing credentials in wifi-diag must fail closed as Unknown, never Wired"
    );

    // 2. Explicit loopback credentials -> LocalHost -> Wired via physical Ethernet default route.
    let store = StateStore::new(&dir);
    store
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18088".into(),
            agent_id: "agent-test".into(),
            agent_token: "test-token-placeholder".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    let local_hint = derive_uplink_hint_from_state_dir(&dir);
    assert_eq!(
        local_hint.effective_peer_state(),
        PlatformPeerState::LocalHost
    );
    let snap_local =
        UplinkProtectionSnapshot::build(local_hint, vec![wired_eth, sec_wlan], routes, None)
            .with_wlan_nic_ids(wlan_ids.clone());
    assert_eq!(
        snap_local.classify_primary_uplink(&wlan_ids),
        PrimaryUplinkKind::Wired
    );

    // 3. External platform server URL -> Resolved.
    store
        .save_credentials(&StoredCredentials {
            server_url: "https://203.0.113.10:443".into(),
            agent_id: "agent-test".into(),
            agent_token: "test-token-placeholder".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    let resolved_hint = derive_uplink_hint_from_state_dir(&dir);
    assert_eq!(
        resolved_hint.effective_peer_state(),
        PlatformPeerState::Resolved
    );

    let _ = fs::remove_dir_all(&dir);
}
