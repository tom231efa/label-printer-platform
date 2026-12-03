//! Round-3C regression tests for Blocking #4 (Wi-Fi Direct identity anchor verification,
//! atomic dual-store commit, live-only first-time BSSID binding, and deleted-selection guard).

use crate::{
    catalog::CatalogStore,
    selection::{
        SELECTED_DEVICES_FILE, SelectedDeviceEntry, SelectedDeviceIdentity, SelectedDevicesStore,
    },
    session::{
        AutoVerifyOutcome, DeviceManager, SessionConfig,
        wifi_tests::mocks::{MockVc500wServer, probe_req},
    },
    state::WriteJournal,
    usb::mock::MockUsbBackend,
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::{StagedWifiSecretUpdate, WIFI_SECRETS_FILE, WifiDeviceIdentity, WifiSecretStore},
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    ErrorCode, IdentificationConfidence, SecretPassphrase, TransportKind, WifiScanRequest,
    WifiSecurityKind, WifiSetCredentialRequest, build_wifi_direct_device_key,
};
use std::{fs, path::Path, sync::Arc, time::Duration};

fn fast_wifi_cfg() -> WifiDirectConfig {
    WifiDirectConfig {
        idle_timeout: Duration::from_secs(60),
        scan_interval: Duration::from_secs(60),
        connect_timeout: Duration::from_secs(5),
        scan_timeout: Duration::from_secs(3),
        offline_miss_threshold: 2,
        uplink_policy: Default::default(),
    }
}

fn build_selected_wifi_mgr(
    dir: &Path,
    mock_wifi: MockWifiDirectBackend,
    hint: crate::wifi::UplinkHint,
) -> DeviceManager {
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi),
        Arc::new(WifiSecretStore::open(dir).unwrap()),
        fast_wifi_cfg(),
    )
    .with_selection_state_dir(dir);
    mgr.set_wifi_uplink_hint(hint);
    mgr.set_wifi_feature_active(true);
    mgr
}

/// Review Case 1: Selected device has recorded serial `SYNTH-OLD-001` in both
/// `selected_devices.json` and `wifi_secrets.json`; live printer reports `SYNTH-NEW-999`.
/// Every write/verify path (`wifi.set_credential`, `auto_verify_selected_wifi_candidate`,
/// `device.probe`, `verify_wifi_device_without_saving`) MUST reject with `ModelMismatch` + short
/// reason, write NEITHER store, and keep the device unconfirmed (`Candidate`).
#[tokio::test]
async fn r3c_b4_live_serial_or_model_mismatch_rejects_without_mutating_either_store() {
    let dir = std::env::temp_dir().join(format!("lp-r3c-b4-case1-{}", uuid::Uuid::new_v4()));
    let ssid = "Brother VC-500W 9101";
    let bssid = "02:00:00:02:00:01";
    let device_key = build_wifi_direct_device_key(Some(bssid), ssid).unwrap();

    // Seed BOTH stores with recorded serial SYNTH-OLD-001 and confirmed=false (Candidate).
    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    let sec_store = WifiSecretStore::open(&dir).unwrap();
    let seed_entries = vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: device_key.clone(),
        model: Some("VC-500W".into()),
        label: Some(ssid.into()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            serial: Some("SYNTH-OLD-001".into()),
            ssid: Some(ssid.into()),
            bssid: Some("020000020001".into()),
            ..Default::default()
        },
    }];
    let seed_wifi = vec![StagedWifiSecretUpdate::UpsertIdentity {
        device_key: device_key.clone(),
        ssid: ssid.into(),
        identity: WifiDeviceIdentity {
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            serial: Some("SYNTH-OLD-001".into()),
            custom_ssid: false,
            bssid: Some(bssid.into()),
            security: Some(WifiSecurityKind::Open),
            confirmed: false,
        },
    }];
    crate::state_commit::commit_setup_state(
        &dir,
        &sel_store,
        Some(seed_entries),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &sec_store,
        &seed_wifi,
    )
    .unwrap();

    let sel_bytes_before = fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap();
    let sec_bytes_before = fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap();

    // Live mock printer on that AP reports a DIFFERENT serial: SYNTH-NEW-999.
    let rogue_srv = MockVc500wServer::start("SYNTH-NEW-999", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ap = MockWifiAp::brother_vc500w(1, "9101").with_loopback_endpoints(
        Some(rogue_srv.tcp_port),
        None,
        None,
    );
    mock_wifi.add_ap(ap);

    let mgr = build_selected_wifi_mgr(&dir, mock_wifi.clone(), hint);

    // Scan brings the device into runtime state as Candidate.
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok);
    assert_eq!(scan.devices.len(), 1);
    assert_eq!(
        scan.devices[0].identification_confidence,
        IdentificationConfidence::Candidate
    );

    // (a) wifi.set_credential(verify=true) MUST reject with ModelMismatch and touch NEITHER file.
    let set_res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: device_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("synthetic-pass-99"),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(!set_res.ok, "serial mismatch must fail set_credential");
    assert_eq!(set_res.error_code, Some(ErrorCode::ModelMismatch));
    let reason = set_res.error_message.as_deref().unwrap_or("");
    assert!(
        !reason.is_empty() && reason.chars().count() <= 20,
        "reason={reason}"
    );
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );
    assert_eq!(
        mgr.reported_wifi_device_cached(&device_key)
            .unwrap()
            .identification_confidence,
        IdentificationConfidence::Candidate
    );

    // (b) auto_verify_selected_wifi_candidate MUST reject and touch NEITHER file.
    let auto_res = mgr.auto_verify_selected_wifi_candidate(&device_key).await;
    assert!(
        matches!(auto_res, AutoVerifyOutcome::Ineligible),
        "expected Ineligible on serial conflict, got {auto_res:?}"
    );
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );
    assert_eq!(
        mgr.reported_wifi_device_cached(&device_key)
            .unwrap()
            .identification_confidence,
        IdentificationConfidence::Candidate
    );

    // (c) device.probe MUST reject with ModelMismatch and touch NEITHER file.
    let probe_res = mgr.probe(&probe_req(&device_key, false)).await;
    assert!(!probe_res.ok, "probe must fail on live serial mismatch");
    assert_eq!(probe_res.error_code, Some(ErrorCode::ModelMismatch));
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );
    assert_eq!(
        mgr.reported_wifi_device_cached(&device_key)
            .unwrap()
            .identification_confidence,
        IdentificationConfidence::Candidate
    );

    // (d) wifi.set_credential(verify=false) with conflicting model MUST also reject.
    let model_bad = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: device_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("synthetic-pass-99"),
            adapter: Some("brother_ql".into()),
            model: Some("QL-810W".into()),
            verify: false,
        })
        .await;
    assert!(!model_bad.ok);
    assert_eq!(model_bad.error_code, Some(ErrorCode::ModelMismatch));
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Review Case 2: Device added by SSID without BSSID (`wd-...`, `bssid = None`, recorded serial
/// `SYNTH-REAL-001`). Same-SSID AP #1 (impostor `...:0A`, serial `SYNTH-FAKE-999`) and AP #2
/// (genuine `...:0B`, serial `SYNTH-REAL-001`) appear in scans:
/// - Scan alone NEVER saves BSSID and NEVER reports `Confirmed` or `online = true`.
/// - Live verify against impostor AP #1 rejects on serial mismatch, touches neither store, and
///   marks `...:0A` rejected so background auto-verify stops spinning on it.
/// - Once genuine AP #2 appears, live verify connects to `...:0B`, confirms `SYNTH-REAL-001`,
///   commits `...:0B` atomically to BOTH stores, and reports `Confirmed` + `online = true`.
#[tokio::test]
async fn r3c_b4_first_time_bssid_never_persisted_on_scan_and_requires_live_serial_match() {
    let dir = std::env::temp_dir().join(format!("lp-r3c-b4-case2-{}", uuid::Uuid::new_v4()));
    let ssid = "Brother VC-500W 9202";
    let orig_key = build_wifi_direct_device_key(None, ssid).unwrap();
    assert!(orig_key.starts_with("wd-"));

    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    let sec_store = WifiSecretStore::open(&dir).unwrap();
    let seed_entries = vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: orig_key.clone(),
        model: Some("VC-500W".into()),
        label: Some(ssid.into()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            serial: Some("SYNTH-REAL-001".into()),
            ssid: Some(ssid.into()),
            bssid: None,
            ..Default::default()
        },
    }];
    let seed_wifi = vec![StagedWifiSecretUpdate::UpsertIdentity {
        device_key: orig_key.clone(),
        ssid: ssid.into(),
        identity: WifiDeviceIdentity {
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            serial: Some("SYNTH-REAL-001".into()),
            custom_ssid: false,
            bssid: None,
            security: Some(WifiSecurityKind::Open),
            confirmed: true,
        },
    }];
    crate::state_commit::commit_setup_state(
        &dir,
        &sel_store,
        Some(seed_entries),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &sec_store,
        &seed_wifi,
    )
    .unwrap();

    let sel_bytes_before = fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap();
    let sec_bytes_before = fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap();

    let impostor_srv = MockVc500wServer::start("SYNTH-FAKE-999", "CZ-1004", false).await;
    let genuine_srv = MockVc500wServer::start("SYNTH-REAL-001", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);

    let mut ap_impostor = MockWifiAp::brother_vc500w(10, "9202").with_loopback_endpoints(
        Some(impostor_srv.tcp_port),
        None,
        None,
    );
    ap_impostor.bssid = Some("02:00:00:02:00:0A".into());

    let mut ap_genuine = MockWifiAp::brother_vc500w(11, "9202").with_loopback_endpoints(
        Some(genuine_srv.tcp_port),
        None,
        None,
    );
    ap_genuine.bssid = Some("02:00:00:02:00:0B".into());

    let mgr = build_selected_wifi_mgr(&dir, mock_wifi.clone(), hint);

    // Stage 1a: AP #1 appears -> scan ONLY (0 live connects).
    mock_wifi.add_ap(ap_impostor.clone());
    let scan1 = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan1.ok);
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 0);
    assert_eq!(scan1.devices.len(), 1);
    assert_eq!(scan1.devices[0].device_key, orig_key);
    assert!(
        !scan1.devices[0].online,
        "scan-only match without bound BSSID must NOT report online=true"
    );
    assert_eq!(
        scan1.devices[0].identification_confidence,
        IdentificationConfidence::Candidate,
        "scan-only match without bound BSSID must report Candidate"
    );
    assert_eq!(
        scan1.devices[0]
            .wifi_direct
            .as_ref()
            .and_then(|w| w.bssid.as_deref()),
        None
    );
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );

    // Stage 1b: AP #2 also appears in scan -> STILL 0 live connects, NEITHER BSSID saved!
    mock_wifi.remove_ap(ssid);
    mock_wifi.add_ap(ap_genuine.clone());
    let scan2 = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan2.ok);
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 0);
    assert_eq!(scan2.devices.len(), 1);
    assert!(!scan2.devices[0].online);
    assert_eq!(
        scan2.devices[0].identification_confidence,
        IdentificationConfidence::Candidate
    );
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );

    // Stage 2: Only impostor AP #1 present -> live verify rejects serial mismatch, saves NOTHING.
    mock_wifi.remove_ap(ssid);
    mock_wifi.add_ap(ap_impostor.clone());
    let _ = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(mgr.has_pending_bssid_candidates(&orig_key));
    let verify_impostor = mgr.auto_verify_selected_wifi_candidate(&orig_key).await;
    assert!(
        matches!(verify_impostor, AutoVerifyOutcome::Ineligible),
        "impostor AP must be rejected: {verify_impostor:?}"
    );
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );
    // Repeated scan seeing only the already-rejected impostor does NOT re-queue it.
    let scan_impostor_again = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_impostor_again.ok);
    assert!(!mgr.has_pending_bssid_candidates(&orig_key));
    assert!(!scan_impostor_again.devices[0].online);
    assert_eq!(
        scan_impostor_again.devices[0].identification_confidence,
        IdentificationConfidence::Candidate
    );

    // Stage 3: Genuine AP #2 appears alongside impostor AP #1 -> live verify binds ...:0B atomically.
    mock_wifi.add_ap(ap_genuine.clone());
    let scan_both = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_both.ok);
    assert!(mgr.has_pending_bssid_candidates(&orig_key));
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );

    let verify_real = mgr.auto_verify_selected_wifi_candidate(&orig_key).await;
    let AutoVerifyOutcome::Confirmed(confirmed_dev) = verify_real else {
        panic!("expected Confirmed for genuine AP #2, got {verify_real:?}");
    };
    assert!(confirmed_dev.online);
    assert_eq!(
        confirmed_dev.identification_confidence,
        IdentificationConfidence::Confirmed
    );
    assert_eq!(confirmed_dev.serial.as_deref(), Some("SYNTH-REAL-001"));
    assert_eq!(
        confirmed_dev
            .wifi_direct
            .as_ref()
            .and_then(|w| w.bssid.as_deref()),
        Some("02:00:00:02:00:0B")
    );

    // Reopen BOTH stores from disk and verify identical committed identity.
    let disk_sel = SelectedDevicesStore::open(&dir)
        .unwrap()
        .entry_for(TransportKind::WifiDirect, &orig_key)
        .expect("selection entry must persist");
    let disk_sec = WifiSecretStore::open(&dir)
        .unwrap()
        .list_persisted_devices()
        .into_iter()
        .find(|r| r.device_key == orig_key)
        .expect("secret metadata entry must persist");
    assert_eq!(disk_sel.identity.bssid.as_deref(), Some("02000002000b"));
    assert_eq!(
        disk_sec.identity.bssid.as_deref(),
        Some("02:00:00:02:00:0B")
    );
    assert_eq!(disk_sel.identity.serial.as_deref(), Some("SYNTH-REAL-001"));
    assert_eq!(disk_sec.identity.serial.as_deref(), Some("SYNTH-REAL-001"));
    assert_eq!(disk_sel.identity.ssid.as_deref(), Some(ssid));
    assert_eq!(disk_sec.ssid, ssid);

    let _ = fs::remove_dir_all(&dir);
}

/// Deleting `selected_devices.json` while the daemon is running must NEVER be resurrected by a
/// subsequent Wi-Fi verification or credential commit, and `wifi_secrets.json` must stay untouched.
#[tokio::test]
async fn r3c_b4_deleted_selection_file_is_never_resurrected_on_wifi_verify() {
    let dir = std::env::temp_dir().join(format!("lp-r3c-b4-del-sel-{}", uuid::Uuid::new_v4()));
    let ssid = "Brother VC-500W 9303";
    let bssid = "02:00:00:02:00:03";
    let device_key = build_wifi_direct_device_key(Some(bssid), ssid).unwrap();

    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    let sec_store = WifiSecretStore::open(&dir).unwrap();
    crate::state_commit::commit_setup_state(
        &dir,
        &sel_store,
        Some(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: device_key.clone(),
            model: Some("VC-500W".into()),
            label: Some(ssid.into()),
            identity: SelectedDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-DEL-003".into()),
                ssid: Some(ssid.into()),
                bssid: Some("020000020003".into()),
                ..Default::default()
            },
        }]),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &sec_store,
        &[StagedWifiSecretUpdate::UpsertIdentity {
            device_key: device_key.clone(),
            ssid: ssid.into(),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-DEL-003".into()),
                custom_ssid: false,
                bssid: Some(bssid.into()),
                security: Some(WifiSecurityKind::Open),
                confirmed: false,
            },
        }],
    )
    .unwrap();

    let sec_bytes_before = fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap();

    let srv = MockVc500wServer::start("SYNTH-DEL-003", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap = MockWifiAp::brother_vc500w(3, "9303").with_loopback_endpoints(
        Some(srv.tcp_port),
        None,
        None,
    );
    ap.bssid = Some(bssid.into());
    mock_wifi.add_ap(ap);

    let mgr = build_selected_wifi_mgr(&dir, mock_wifi, hint);
    let _ = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;

    // Externally delete selected_devices.json while the daemon is live.
    fs::remove_file(dir.join(SELECTED_DEVICES_FILE)).unwrap();
    assert!(!dir.join(SELECTED_DEVICES_FILE).exists());

    let set_res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: device_key.clone(),
            ssid: ssid.into(),
            password: SecretPassphrase::new("synthetic-pass-03"),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(!set_res.ok);
    assert_eq!(set_res.error_code, Some(ErrorCode::DeviceNotSelected));
    assert!(
        !dir.join(SELECTED_DEVICES_FILE).exists(),
        "deleted selected_devices.json MUST NOT be resurrected"
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before,
        "wifi_secrets.json MUST NOT change when selection file is missing"
    );

    let auto_res = mgr.auto_verify_selected_wifi_candidate(&device_key).await;
    assert!(matches!(auto_res, AutoVerifyOutcome::Ineligible));
    assert!(!dir.join(SELECTED_DEVICES_FILE).exists());
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Must-fix #5: After a transient auto-verify failure arms exponential retry backoff, removing the
/// candidate, marking it offline, confirming it, or deselecting it MUST immediately prune its
/// retry timer so `next_retry_deadline_for` returns `None` with zero busy-spin wakes across 12
/// consecutive checks.
#[tokio::test]
async fn r3c_must5_auto_verify_prunes_backoff_when_candidate_offline_confirmed_or_removed() {
    use crate::client::wifi_bg::{BgWifiEvent, WifiBackgroundController};
    use std::collections::HashMap;

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap = MockWifiAp::brother_vc500w(4, "9505");
    ap.connect_failures_remaining = 10;
    let bssid = ap.bssid.clone().unwrap();
    let ssid = ap.ssid.clone();
    let key = build_wifi_direct_device_key(Some(&bssid), &ssid).unwrap();
    mock_wifi.add_ap(ap);

    let sel = Arc::new(SelectedDevicesStore::in_memory(vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: key.clone(),
        model: Some("VC-500W".into()),
        label: Some(ssid.clone()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            ssid: Some(ssid.clone()),
            bssid: Some("020000020004".into()),
            ..Default::default()
        },
    }]));
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_cfg(),
    )
    .with_selection_store(sel.clone());
    mgr.set_wifi_uplink_hint(hint);
    mgr.set_wifi_feature_active(true);

    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok);
    let base_dev = scan.devices[0].clone();

    let arm_backoff = |bg: &mut WifiBackgroundController, dev: &lp_agent_proto::ReportedDevice| {
        let mut known = HashMap::new();
        known.insert((TransportKind::WifiDirect, key.clone()), dev.clone());
        assert!(
            bg.trigger_verify_from_known(mgr.clone(), &known),
            "should trigger auto-verify to arm retry backoff"
        );
        known
    };

    let mut bg = WifiBackgroundController::with_backoff(
        true,
        Duration::from_millis(5),
        Duration::from_secs(1),
    );

    // Case 1: Candidate disappears from known_wireless -> 12 consecutive checks must see None.
    let known = arm_backoff(&mut bg, &base_dev);
    assert!(matches!(
        bg.recv().await,
        Some(BgWifiEvent::VerifyBatchFinished)
    ));
    assert!(bg.next_retry_deadline_for(&mgr, &known).is_some());
    tokio::time::sleep(Duration::from_millis(12)).await;
    let empty_known: HashMap<_, _> = HashMap::new();
    for _ in 0..12 {
        assert!(
            bg.next_retry_deadline_for(&mgr, &empty_known).is_none(),
            "removed candidate must not leave an expired spin timer"
        );
        assert!(!bg.trigger_verify_from_known(mgr.clone(), &empty_known));
        assert!(bg.next_retry_deadline().is_none());
    }

    // Case 2: Candidate goes offline -> pruned immediately.
    let _ = arm_backoff(&mut bg, &base_dev);
    assert!(matches!(
        bg.recv().await,
        Some(BgWifiEvent::VerifyBatchFinished)
    ));
    tokio::time::sleep(Duration::from_millis(12)).await;
    let mut offline_dev = base_dev.clone();
    offline_dev.online = false;
    let mut offline_known = HashMap::new();
    offline_known.insert((TransportKind::WifiDirect, key.clone()), offline_dev);
    for _ in 0..12 {
        assert!(bg.next_retry_deadline_for(&mgr, &offline_known).is_none());
        assert!(!bg.trigger_verify_from_known(mgr.clone(), &offline_known));
    }

    // Case 3: Candidate becomes Confirmed -> pruned immediately.
    let _ = arm_backoff(&mut bg, &base_dev);
    assert!(matches!(
        bg.recv().await,
        Some(BgWifiEvent::VerifyBatchFinished)
    ));
    tokio::time::sleep(Duration::from_millis(12)).await;
    let mut confirmed_dev = base_dev.clone();
    confirmed_dev.identification_confidence = IdentificationConfidence::Confirmed;
    let mut confirmed_known = HashMap::new();
    confirmed_known.insert((TransportKind::WifiDirect, key.clone()), confirmed_dev);
    for _ in 0..12 {
        assert!(bg.next_retry_deadline_for(&mgr, &confirmed_known).is_none());
        assert!(!bg.trigger_verify_from_known(mgr.clone(), &confirmed_known));
    }

    // Case 4: Candidate loses selection eligibility -> pruned immediately.
    let active_known = arm_backoff(&mut bg, &base_dev);
    assert!(matches!(
        bg.recv().await,
        Some(BgWifiEvent::VerifyBatchFinished)
    ));
    tokio::time::sleep(Duration::from_millis(12)).await;
    sel.replace_all(Vec::new()).unwrap();
    for _ in 0..12 {
        assert!(bg.next_retry_deadline_for(&mgr, &active_known).is_none());
        assert!(!bg.trigger_verify_from_known(mgr.clone(), &active_known));
    }
}

/// Must-fix #7: Verify-by-SSID preserves exact leading/trailing spaces end-to-end and generates
/// 3 distinct device keys for `"Brother VC-500W 9404"`, `" Brother VC-500W 9404"`, and
/// `"Brother VC-500W 9404 "`.
#[tokio::test]
async fn r3c_must7_verify_by_ssid_preserves_outer_spaces_and_three_distinct_keys() {
    let srv_mid = MockVc500wServer::start("SYNTH-SP-1", "CZ-1004", false).await;
    let srv_lead = MockVc500wServer::start("SYNTH-SP-2", "CZ-1004", false).await;
    let srv_trail = MockVc500wServer::start("SYNTH-SP-3", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);

    let variants = [
        ("Brother VC-500W 9404", srv_mid.tcp_port, "SYNTH-SP-1"),
        (" Brother VC-500W 9404", srv_lead.tcp_port, "SYNTH-SP-2"),
        ("Brother VC-500W 9404 ", srv_trail.tcp_port, "SYNTH-SP-3"),
    ];
    for (idx, &(ssid, port, _)) in variants.iter().enumerate() {
        let mut ap = MockWifiAp::custom((idx + 1) as u8, ssid, WifiSecurityKind::Open, None)
            .with_loopback_endpoints(Some(port), None, None);
        ap.bssid = None;
        mock_wifi.add_ap(ap);
    }

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_cfg(),
    );
    mgr.set_wifi_uplink_hint(hint);
    mgr.set_wifi_feature_active(true);

    let mut keys = std::collections::HashSet::new();
    for &(ssid, _, expected_serial) in &variants {
        let verified = mgr
            .verify_wifi_device_without_saving(ssid, Some("VC-500W"), None)
            .await
            .unwrap_or_else(|e| {
                panic!("verify_wifi_device_without_saving failed for {ssid:?}: {e}")
            });
        assert_eq!(
            verified
                .reported
                .wifi_direct
                .as_ref()
                .map(|w| w.ssid.as_str()),
            Some(ssid),
            "verified ReportedDevice must preserve exact raw SSID"
        );
        assert_eq!(verified.reported.serial.as_deref(), Some(expected_serial));
        assert!(
            keys.insert(verified.reported.device_key.clone()),
            "outer-space SSID variants must produce distinct keys"
        );
    }
    assert_eq!(keys.len(), 3);
}
