//! Reproduction & regression tests for R3b Requirement 8 (Blocking #6 new-password re-association
//! and required SSID identity binding on `wifi.clear_credential` / `wifi.disconnect`).

use super::mocks::{
    MockBrotherConfig, MockBrotherServer, MockVc500wServer, build_wifi_manager, probe_req,
    scan_and_find_key,
};
use crate::{
    client::wifi_bg::{
        BgWifiEvent, DEFAULT_AUTO_VERIFY_BACKOFF_BASE, DEFAULT_AUTO_VERIFY_BACKOFF_CAP,
        WifiBackgroundController, auto_verify_backoff_delay,
    },
    selection::{SelectedDeviceEntry, SelectedDevicesStore},
    wifi::{
        WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    ErrorCode, IdentificationConfidence, SecretPassphrase, TransportKind,
    WifiClearCredentialRequest, WifiCredentialState, WifiDisconnectRequest, WifiScanRequest,
    WifiSetCredentialRequest,
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::timeout;

/// Blocking #6 repro: submitting a new password against a device that already has an existing
/// sticky Wi-Fi Direct connection MUST NOT reuse the old connection; both `verify=true` and
/// `verify=false` followed by a probe MUST tear down and re-associate using the new password.
#[tokio::test]
async fn r3b_repro_b6_new_password_must_reassociate_not_reuse_sticky() {
    let srv = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-R3B-PW".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ssid = "DIRECT-88400_QL-810W";
    let ap = MockWifiAp::brother_ql810w(1, "88400")
        .with_passphrase("OldPass1234")
        .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port));
    mock_wifi.add_ap(ap);

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    let dev_key = scan_and_find_key(&mgr, ssid).await;

    // 1. Establish initial sticky connection with the valid old password.
    let ok_res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: dev_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("OldPass1234"),
            verify: true,
            model: Some("QL-810W".into()),
            adapter: None,
        })
        .await;
    assert!(
        ok_res.ok,
        "initial credential verification failed: {ok_res:?}"
    );
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 1);

    // 2. Submit a WRONG new password with verify=true while the old sticky connection is still up.
    //    Must disconnect & re-associate (attempts: 1 -> 2), fail with AuthFailed, and NOT overwrite
    //    the stored valid password.
    let bad_res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: dev_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("WrongNew9999"),
            verify: true,
            model: Some("QL-810W".into()),
            adapter: None,
        })
        .await;
    assert!(
        !bad_res.ok,
        "wrong new password with verify=true MUST NOT reuse old sticky link and succeed"
    );
    assert_eq!(bad_res.error_code, Some(ErrorCode::WifiAuthFailed));
    assert_eq!(
        bad_res.credential_state,
        Some(WifiCredentialState::AuthFailed)
    );
    assert_eq!(
        mock_wifi.connect_attempts_for_ssid(ssid),
        2,
        "new password verification MUST force a fresh association attempt"
    );
    assert_eq!(
        mgr.wifi_pool()
            .secrets()
            .get(&dev_key)
            .unwrap()
            .unwrap()
            .passphrase
            .as_str(),
        "OldPass1234",
        "failed verify=true must keep previously stored valid password intact"
    );

    // 3. Re-establish sticky connection with OldPass1234, then submit WrongNew9999 with
    //    verify=false. Subsequent probe MUST NOT reuse the old sticky link created with OldPass1234!
    let p_ok = mgr.probe(&probe_req(&dev_key, false)).await;
    assert!(
        p_ok.ok,
        "probe with restored valid password should succeed: {p_ok:?}"
    );
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 3);

    let save_only = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: dev_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("WrongNew9999"),
            verify: false,
            model: Some("QL-810W".into()),
            adapter: None,
        })
        .await;
    assert!(save_only.ok);

    let p_after_new_pw = mgr.probe(&probe_req(&dev_key, false)).await;
    assert!(
        !p_after_new_pw.ok,
        "probe after verify=false password update MUST re-associate with new password and fail auth, not reuse old sticky link"
    );
    assert_eq!(
        p_after_new_pw.error_code,
        Some(ErrorCode::WifiAuthFailed),
        "re-association with wrong new password must surface WifiAuthFailed"
    );
    assert_eq!(
        mock_wifi.connect_attempts_for_ssid(ssid),
        4,
        "updating password via verify=false must invalidate stale sticky connection"
    );

    // 4. Empty or mismatched SSID on `wifi.clear_credential` and `wifi.disconnect` MUST be rejected
    //    without clearing secrets or disconnecting the active sticky link.
    let re_ok = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: dev_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("OldPass1234"),
            verify: true,
            model: Some("QL-810W".into()),
            adapter: None,
        })
        .await;
    assert!(re_ok.ok);
    let disc_before = mock_wifi.disconnect_count_for_nic("wlan0");

    for bad_ssid in ["", "   ", "DIRECT-99999_OTHER"] {
        let clr = mgr
            .wifi_clear_credential(&WifiClearCredentialRequest {
                device_key: dev_key.clone(),
                ssid: bad_ssid.into(),
            })
            .await;
        assert!(
            !clr.ok,
            "clear_credential with bad ssid `{bad_ssid}` must fail"
        );
        let disc = mgr
            .wifi_disconnect(&WifiDisconnectRequest {
                device_key: dev_key.clone(),
                adapter_id: None,
                ssid: bad_ssid.into(),
            })
            .await;
        assert!(!disc.ok, "disconnect with bad ssid `{bad_ssid}` must fail");
    }
    assert!(
        mgr.wifi_pool().secrets().has(&dev_key),
        "rejected clear_credential must preserve stored secret"
    );
    assert_eq!(
        mock_wifi.disconnect_count_for_nic("wlan0"),
        disc_before,
        "rejected disconnect/clear_credential must NOT disconnect sticky link"
    );

    // Matching SSID disconnects and clears cleanly.
    let good_disc = mgr
        .wifi_disconnect(&WifiDisconnectRequest {
            device_key: dev_key.clone(),
            adapter_id: None,
            ssid: ssid.into(),
        })
        .await;
    assert!(
        good_disc.ok,
        "matching SSID disconnect must succeed: {good_disc:?}"
    );
    let good_clr = mgr
        .wifi_clear_credential(&WifiClearCredentialRequest {
            device_key: dev_key.clone(),
            ssid: ssid.into(),
        })
        .await;
    assert!(
        good_clr.ok,
        "matching SSID clear_credential must succeed: {good_clr:?}"
    );
    assert!(!mgr.wifi_pool().secrets().has(&dev_key));
}

/// Requirement 8 repro: protocol deserialization MUST reject `wifi.clear_credential` and
/// `wifi.disconnect` messages that omit `ssid` (or omit `device_key` on disconnect).
#[test]
fn r3b_repro_r8_clear_and_disconnect_protocol_require_ssid() {
    let clear_missing_ssid = r#"{"device_key":"020000020001"}"#;
    assert!(
        serde_json::from_str::<WifiClearCredentialRequest>(clear_missing_ssid).is_err(),
        "wifi.clear_credential without required `ssid` must fail deserialization"
    );

    let disc_missing_ssid = r#"{"device_key":"020000020001"}"#;
    assert!(
        serde_json::from_str::<WifiDisconnectRequest>(disc_missing_ssid).is_err(),
        "wifi.disconnect without required `ssid` must fail deserialization"
    );

    let disc_missing_key = r#"{"ssid":"DIRECT-88400_QL-810W"}"#;
    assert!(
        serde_json::from_str::<WifiDisconnectRequest>(disc_missing_key).is_err(),
        "wifi.disconnect without required `device_key` must fail deserialization"
    );
}

/// Blocking #9 repro 1: transient failures during background auto-verify (device lock busy,
/// connect timeout, generic probe failure) MUST retry with bounded exponential backoff instead of
/// permanently stopping for the whole session; only explicit `AuthFailed` pauses until password or
/// identity changes.
#[tokio::test]
async fn r3b_repro_b9_auto_verify_retries_transient_failures_and_pauses_only_auth_failed() {
    // 0. Exact bounded exponential backoff schedule: 5s -> 10s -> 20s -> 40s -> 80s -> 160s -> 300s cap.
    let base = DEFAULT_AUTO_VERIFY_BACKOFF_BASE;
    let cap = DEFAULT_AUTO_VERIFY_BACKOFF_CAP;
    assert_eq!(base, Duration::from_secs(5));
    assert_eq!(cap, Duration::from_secs(300));
    let expected = [5, 10, 20, 40, 80, 160, 300, 300];
    for (idx, secs) in expected.iter().enumerate() {
        assert_eq!(
            auto_verify_backoff_delay((idx + 1) as u32, base, cap),
            Duration::from_secs(*secs)
        );
    }

    // 1. Transient failures (device lock busy, connect timeout, generic probe failure) retry with
    //    bounded exponential backoff and succeed once recovered.
    let dir = std::env::temp_dir().join(format!("lp-r3b-b9-retry-{}", uuid::Uuid::new_v4()));
    let vc_srv = MockVc500wServer::start("SYNTH-R3B-RETRY", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ssid = "Brother VC-500W 8851";
    let ap_ok = MockWifiAp::brother_vc500w(1, "8851").with_loopback_endpoints(
        Some(vc_srv.tcp_port),
        None,
        None,
    );
    let dev_key =
        lp_agent_proto::build_wifi_direct_device_key(ap_ok.bssid.as_deref(), &ap_ok.ssid).unwrap();
    let mut ap_timeout = ap_ok.clone();
    ap_timeout.connect_error = Some(WifiError::Timeout("关联超时".into()));
    mock_wifi.add_ap(ap_timeout);

    SelectedDevicesStore::open(&dir)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: dev_key.clone(),
            model: Some("VC-500W".into()),
            label: Some(ssid.into()),
            identity: Default::default(),
        }])
        .unwrap();

    let mgr = build_wifi_manager(mock_wifi.clone(), hint.clone()).with_selection_state_dir(&dir);
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok);
    let cand = scan
        .devices
        .into_iter()
        .find(|d| d.device_key == dev_key)
        .expect("selected VC-500W candidate must be discovered");
    assert_eq!(
        cand.identification_confidence,
        IdentificationConfidence::Candidate
    );

    let mut known = HashMap::new();
    known.insert((TransportKind::WifiDirect, dev_key.clone()), cand);

    let mut bg = WifiBackgroundController::with_backoff(
        true,
        Duration::from_millis(40),
        Duration::from_millis(160),
    );

    // Attempt 1: device slot lock held busy -> RetryableFailure (0 connect attempts, backoff armed).
    {
        let slot = mgr.slot_for(TransportKind::WifiDirect, &dev_key);
        let _busy_guard = slot.lock.lock().await;
        assert!(bg.trigger_verify_from_known(mgr.clone(), &known));
        let ev = timeout(Duration::from_secs(2), bg.recv())
            .await
            .expect("busy batch finishes")
            .expect("open");
        assert!(matches!(ev, BgWifiEvent::VerifyBatchFinished));
    }
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 0);
    assert!(
        !bg.trigger_verify_from_known(mgr.clone(), &known),
        "must respect backoff deadline immediately after busy failure"
    );
    let dl1 = bg.next_retry_deadline().expect("retry deadline armed");
    tokio::time::sleep_until(dl1 + Duration::from_millis(5)).await;

    // Attempt 2: connect timeout -> RetryableFailure (1 connect attempt, 2x backoff armed).
    assert!(bg.trigger_verify_from_known(mgr.clone(), &known));
    let ev = timeout(Duration::from_secs(2), bg.recv())
        .await
        .expect("timeout batch finishes")
        .expect("open");
    assert!(matches!(ev, BgWifiEvent::VerifyBatchFinished));
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 1);
    let dl2 = bg
        .next_retry_deadline()
        .expect("second retry deadline armed");
    assert!(
        !bg.trigger_verify_from_known(mgr.clone(), &known),
        "must respect 2x backoff after timeout"
    );

    // Attempt 3: network recovers -> retry after backoff succeeds and upgrades Candidate -> Confirmed!
    mock_wifi.add_ap(ap_ok);
    tokio::time::sleep_until(dl2 + Duration::from_millis(5)).await;
    assert!(
        bg.trigger_verify_from_known(mgr.clone(), &known),
        "candidate after transient timeout MUST retry once backoff elapses"
    );
    let ev = timeout(Duration::from_secs(3), bg.recv())
        .await
        .expect("retry auto-verify should complete")
        .expect("channel open");
    match ev {
        BgWifiEvent::Verified(dev) => {
            assert_eq!(dev.device_key, dev_key);
            assert_eq!(
                dev.identification_confidence,
                IdentificationConfidence::Confirmed
            );
        }
        other => panic!(
            "expected Confirmed after retry, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    let _ = timeout(Duration::from_secs(2), bg.recv()).await;

    // 2. Explicit AuthFailed MUST pause until password changes, then resume and confirm.
    let dir2 = std::env::temp_dir().join(format!("lp-r3b-b9-auth-{}", uuid::Uuid::new_v4()));
    let srv_ql = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-R3B-AUTH".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let (mock_auth, hint_auth) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ssid_ql = "DIRECT-88520_QL-810W";
    let ap_ql = MockWifiAp::brother_ql810w(1, "88520")
        .with_passphrase("RealGoodPass1")
        .with_loopback_endpoints(Some(srv_ql.tcp_port), None, Some(srv_ql.snmp_port));
    let key_ql =
        lp_agent_proto::build_wifi_direct_device_key(ap_ql.bssid.as_deref(), &ap_ql.ssid).unwrap();
    mock_auth.add_ap(ap_ql);
    SelectedDevicesStore::open(&dir2)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: key_ql.clone(),
            model: Some("QL-810W".into()),
            label: Some(ssid_ql.into()),
            identity: Default::default(),
        }])
        .unwrap();
    let mgr_auth = build_wifi_manager(mock_auth.clone(), hint_auth).with_selection_state_dir(&dir2);
    mgr_auth
        .wifi_pool()
        .set_credential(&key_ql, ssid_ql, SecretPassphrase::new("WrongSavedPw1"))
        .unwrap();
    let scan_ql = mgr_auth
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_ql.ok);
    let cand_ql = scan_ql
        .devices
        .into_iter()
        .find(|d| d.device_key == key_ql)
        .expect("selected QL-810W candidate");
    let mut known_ql = HashMap::new();
    known_ql.insert((TransportKind::WifiDirect, key_ql.clone()), cand_ql);

    let mut bg_auth = WifiBackgroundController::with_backoff(
        true,
        Duration::from_millis(20),
        Duration::from_millis(80),
    );
    assert!(bg_auth.trigger_verify_from_known(mgr_auth.clone(), &known_ql));
    let ev_auth = timeout(Duration::from_secs(2), bg_auth.recv())
        .await
        .expect("auth fail event")
        .expect("open");
    assert!(matches!(
        ev_auth,
        BgWifiEvent::Verified(ref d)
            if d.wifi_direct.as_ref().map(|w| w.credential_state) == Some(WifiCredentialState::AuthFailed)
    ));
    let _ = timeout(Duration::from_secs(2), bg_auth.recv()).await; // VerifyBatchFinished
    assert_eq!(mock_auth.connect_attempts_for_ssid(ssid_ql), 1);
    assert!(
        bg_auth.next_retry_deadline().is_none(),
        "AuthFailed must pause without arming transient retry timer"
    );
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        !bg_auth.trigger_verify_from_known(mgr_auth.clone(), &known_ql),
        "AuthFailed must remain paused while password has not changed"
    );
    assert_eq!(mock_auth.connect_attempts_for_ssid(ssid_ql), 1);

    // Updating the saved password bumps credential_revision -> pause lifted -> confirms!
    mgr_auth
        .wifi_pool()
        .set_credential(&key_ql, ssid_ql, SecretPassphrase::new("RealGoodPass1"))
        .unwrap();
    let refreshed = mgr_auth.reported_wifi_device_cached(&key_ql).unwrap();
    known_ql.insert((TransportKind::WifiDirect, key_ql.clone()), refreshed);
    assert!(
        bg_auth.trigger_verify_from_known(mgr_auth.clone(), &known_ql),
        "changing saved password must lift AuthFailed pause"
    );
    let ev_ok = timeout(Duration::from_secs(3), bg_auth.recv())
        .await
        .expect("confirmed after password update")
        .expect("open");
    assert!(matches!(
        ev_ok,
        BgWifiEvent::Verified(ref d) if d.identification_confidence == IdentificationConfidence::Confirmed
    ));

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

/// Blocking #9 repro 2: a printer added by standard SSID while location permission was denied
/// (saved under `wd-...` key) MUST match back to the original selected `wd-...` entry and stay
/// online when scanning later recovers and sees that AP with a BSSID.
#[tokio::test]
async fn r3b_repro_b9_add_by_ssid_matches_later_scan_with_bssid_and_stays_online() {
    let dir = std::env::temp_dir().join(format!("lp-r3b-b9-ssid-{}", uuid::Uuid::new_v4()));
    let vc_srv = MockVc500wServer::start("SYNTH-R3B-B9", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ssid = "Brother VC-500W 8850";
    let ap_bssid = "02:00:00:02:00:01";
    let ap = MockWifiAp::brother_vc500w(1, "8850").with_loopback_endpoints(
        Some(vc_srv.tcp_port),
        None,
        None,
    );
    assert_eq!(ap.bssid.as_deref(), Some(ap_bssid));
    mock_wifi.add_ap(ap);
    mock_wifi.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "位置权限关闭".into(),
    )));

    // 1. Setup phase under LocationPermissionDenied: verify by SSID and commit selection + identity.
    let setup_mgr = crate::session::DeviceManager::new(
        Arc::new(crate::usb::mock::MockUsbBackend::new()),
        crate::catalog::CatalogStore::embedded(),
        Arc::new(crate::state::WriteJournal::in_memory()),
        crate::session::SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi.clone()),
        Arc::new(WifiSecretStore::open(&dir).unwrap()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(5),
            scan_timeout: Duration::from_secs(3),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
    );
    setup_mgr.set_wifi_uplink_hint(hint.clone());
    setup_mgr.set_wifi_feature_active(true);

    let verified = setup_mgr
        .verify_wifi_device_without_saving(ssid, Some("VC-500W"), None)
        .await
        .expect("add-by-SSID verification under location denial must succeed");
    let orig_key = verified.reported.device_key.clone();
    assert!(
        orig_key.starts_with("wd-"),
        "expected wd-... key when added without BSSID, got {orig_key}"
    );
    setup_mgr
        .wifi_pool()
        .secrets()
        .apply_staged_updates(&[verified.staged_update])
        .unwrap();
    SelectedDevicesStore::open(&dir)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry::from_reported(&verified.reported)])
        .unwrap();

    // 2. Service restarts and location permission recovers: scan now sees the AP WITH BSSID!
    mock_wifi.set_scan_error(None);
    let svc_mgr = crate::session::DeviceManager::new(
        Arc::new(crate::usb::mock::MockUsbBackend::new()),
        crate::catalog::CatalogStore::embedded(),
        Arc::new(crate::state::WriteJournal::in_memory()),
        crate::session::SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi.clone()),
        Arc::new(WifiSecretStore::open(&dir).unwrap()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(5),
            scan_timeout: Duration::from_secs(3),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
    )
    .with_selection_state_dir(&dir);
    svc_mgr.set_wifi_uplink_hint(hint);
    svc_mgr.set_wifi_feature_active(true);

    let scan = svc_mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok, "recovered scan must succeed: {scan:?}");
    let online_selected: Vec<_> = scan.devices.iter().filter(|d| d.online).collect();
    assert_eq!(
        online_selected.len(),
        1,
        "selected wd-... printer MUST match back to scanned AP with BSSID and stay online: {:?}",
        scan.devices
    );
    assert_eq!(online_selected[0].device_key, orig_key);
    assert_eq!(
        online_selected[0].identification_confidence,
        IdentificationConfidence::Confirmed
    );
    assert_eq!(online_selected[0].serial.as_deref(), Some("SYNTH-R3B-B9"));
    assert_eq!(
        online_selected[0]
            .wifi_direct
            .as_ref()
            .and_then(|w| w.bssid.as_deref()),
        Some(ap_bssid)
    );

    // Persisted identity should now also remember the discovered BSSID.
    let persisted = svc_mgr
        .wifi_pool()
        .secrets()
        .list_persisted_devices()
        .into_iter()
        .find(|r| r.device_key == orig_key)
        .expect("persisted record must exist");
    assert_eq!(persisted.identity.bssid.as_deref(), Some(ap_bssid));
    // Persisted selection entry must stay aligned with the learned BSSID (no diverging identities).
    let sel_entry = SelectedDevicesStore::open(&dir)
        .unwrap()
        .entry_for(TransportKind::WifiDirect, &orig_key)
        .expect("selected entry must exist");
    assert_eq!(sel_entry.identity.bssid.as_deref(), Some("020000020001"));
    assert_eq!(sel_entry.identity.ssid.as_deref(), Some(ssid));
    assert_eq!(sel_entry.identity.serial.as_deref(), Some("SYNTH-R3B-B9"));

    let _ = std::fs::remove_dir_all(&dir);
}
