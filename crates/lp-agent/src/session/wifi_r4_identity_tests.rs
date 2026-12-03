//! Round-4 regression tests for Blocking #4:
//! 1. Name-only (`bssid == None`) scan observations stay pending (`online == false`, `Candidate`)
//!    until a matching live connection + protocol probe succeeds in the current run.
//! 2. Setup second add-by-SSID (both `--add-wifi-ssid` and interactive `n`) persists newly learned
//!    anchors (such as BSSID) identically into BOTH `selected_devices.json` and `wifi_secrets.json`
//!    through the single unified identity commit path.

use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    catalog::CatalogStore,
    cli::{
        setup::{SetupContext, SetupOptions, run_setup_with},
        setup_io::SetupIo,
        setup_service::SetupServiceController,
    },
    selection::{
        SELECTED_DEVICES_FILE, SelectedDeviceEntry, SelectedDeviceIdentity, SelectedDevicesStore,
    },
    session::{
        AutoVerifyOutcome, DeviceManager, SessionConfig,
        wifi_tests::mocks::{MockBrotherConfig, MockBrotherServer, MockVc500wServer, probe_req},
    },
    state::{StateStore, StoredCredentials, WriteJournal},
    usb::mock::MockUsbBackend,
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::{StagedWifiSecretUpdate, WIFI_SECRETS_FILE, WifiDeviceIdentity, WifiSecretStore},
        uplink::WifiDirectConfig,
    },
};
use anyhow::Result;
use lp_agent_proto::{
    IdentificationConfidence, SecretPassphrase, TransportKind, WifiScanRequest, WifiSecurityKind,
    WifiSetCredentialRequest, build_wifi_direct_device_key,
};
use std::{collections::VecDeque, fs, path::Path, sync::Arc, time::Duration};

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

struct R4SetupIo {
    tty: bool,
    lines: VecDeque<Option<String>>,
    secrets: VecDeque<Option<String>>,
    transcript: Vec<String>,
}

impl R4SetupIo {
    fn non_tty() -> Self {
        Self {
            tty: false,
            lines: VecDeque::new(),
            secrets: VecDeque::new(),
            transcript: Vec::new(),
        }
    }

    fn tty(lines: &[Option<&str>], secrets: &[Option<&str>]) -> Self {
        Self {
            tty: true,
            lines: lines.iter().map(|s| s.map(str::to_owned)).collect(),
            secrets: secrets.iter().map(|s| s.map(str::to_owned)).collect(),
            transcript: Vec::new(),
        }
    }
}

impl SetupIo for R4SetupIo {
    fn is_tty(&self) -> bool {
        self.tty
    }
    fn write_line(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }
    fn write_prompt(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }
    fn read_line(&mut self) -> Result<Option<String>> {
        Ok(self.lines.pop_front().flatten())
    }
    fn read_secret(&mut self) -> Result<Option<String>> {
        Ok(self.secrets.pop_front().flatten())
    }
}

struct R4NoopSvc;

impl SetupServiceController for R4NoopSvc {
    fn ensure_privileged(&self) -> Result<()> {
        Ok(())
    }
    fn is_running(&self) -> Result<bool> {
        Ok(false)
    }
    fn stop_if_running(&self) -> Result<bool> {
        Ok(false)
    }
    fn start_existing(&self) -> Result<()> {
        Ok(())
    }
    fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
        Ok(())
    }
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:8080".into(),
            agent_id: "agt-r4-b4".into(),
            agent_token: "tok-r4-b4".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

/// Blocking #4 (Part 1a): A previously confirmed `wd-...` device (`bssid == None`) observed by a
/// name-only scan (`ap.bssid == None`) MUST NOT report `online == true` or inherit `Confirmed`
/// until a live connection + matching protocol probe succeeds in the CURRENT run.
#[tokio::test]
async fn r4_b4_name_only_scan_stays_pending_until_live_verify_in_current_run() {
    let dir = std::env::temp_dir().join(format!("lp-r4-b4-nameonly-{}", uuid::Uuid::new_v4()));
    let ssid = "Brother VC-500W 9401";
    let key = build_wifi_direct_device_key(None, ssid).unwrap();
    assert!(key.starts_with("wd-"));

    // Seed a previously confirmed unbound (`bssid = None`) device in both stores.
    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    let sec_store = WifiSecretStore::open(&dir).unwrap();
    crate::state_commit::commit_setup_state(
        &dir,
        &sel_store,
        Some(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: key.clone(),
            model: Some("VC-500W".into()),
            label: Some(ssid.into()),
            identity: SelectedDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-R4-001".into()),
                ssid: Some(ssid.into()),
                bssid: None,
                ..Default::default()
            },
        }]),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &sec_store,
        &[StagedWifiSecretUpdate::UpsertIdentity {
            device_key: key.clone(),
            ssid: ssid.into(),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-R4-001".into()),
                custom_ssid: false,
                bssid: None,
                security: Some(WifiSecurityKind::Open),
                confirmed: true,
            },
        }],
    )
    .unwrap();

    let sel_bytes_before = fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap();
    let sec_bytes_before = fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap();

    let impostor_srv = MockVc500wServer::start("SYNTH-FAKE-999", "CZ-1004", false).await;
    let genuine_srv = MockVc500wServer::start("SYNTH-R4-001", "CZ-1004", false).await;
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut name_only_impostor = MockWifiAp::brother_vc500w(1, "9401").with_loopback_endpoints(
        Some(impostor_srv.tcp_port),
        None,
        None,
    );
    name_only_impostor.bssid = None;
    mock_wifi.add_ap(name_only_impostor);

    let mgr = build_selected_wifi_mgr(&dir, mock_wifi.clone(), hint.clone());

    // 1. Name-only scan alone (0 connects) MUST report online=false and Candidate.
    let scan1 = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan1.ok);
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 0);
    let dev1 = scan1
        .devices
        .iter()
        .find(|d| d.device_key == key)
        .expect("selected device must be listed");
    assert!(
        !dev1.online,
        "name-only scan MUST NOT mark device online before live verification in this run"
    );
    assert_eq!(
        dev1.identification_confidence,
        IdentificationConfidence::Candidate,
        "name-only scan MUST NOT inherit Confirmed before live verification in this run"
    );

    // 2. Repeated name-only scan STILL stays offline + Candidate.
    let scan2 = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan2.ok);
    let dev2 = scan2.devices.iter().find(|d| d.device_key == key).unwrap();
    assert!(!dev2.online);
    assert_eq!(
        dev2.identification_confidence,
        IdentificationConfidence::Candidate
    );

    // 3. Live verify against impostor name-only AP MUST reject and leave both stores untouched.
    let auto_bad = mgr.auto_verify_selected_wifi_candidate(&key).await;
    assert!(
        matches!(auto_bad, AutoVerifyOutcome::Ineligible),
        "impostor serial mismatch must reject auto-verify, got {auto_bad:?}"
    );
    assert_eq!(
        fs::read(dir.join(SELECTED_DEVICES_FILE)).unwrap(),
        sel_bytes_before
    );
    assert_eq!(
        fs::read(dir.join(WIFI_SECRETS_FILE)).unwrap(),
        sec_bytes_before
    );
    let after_bad = mgr.reported_wifi_device_cached(&key).unwrap();
    assert!(!after_bad.online);
    assert_eq!(
        after_bad.identification_confidence,
        IdentificationConfidence::Candidate
    );

    // 4. Genuine printer appears (still name-only); live probe succeeds -> Confirmed + online in THIS run.
    let mut name_only_genuine = MockWifiAp::brother_vc500w(1, "9401").with_loopback_endpoints(
        Some(genuine_srv.tcp_port),
        None,
        None,
    );
    name_only_genuine.bssid = None;
    mock_wifi.add_ap(name_only_genuine);
    let probe = mgr.probe(&probe_req(&key, false)).await;
    assert!(probe.ok, "live probe against genuine printer must succeed");
    let _ = mgr.wifi_pool().disconnect(Some(&key), None).await;

    let scan_after_live = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_after_live.ok);
    let dev_live = scan_after_live
        .devices
        .iter()
        .find(|d| d.device_key == key)
        .unwrap();
    assert!(
        dev_live.online,
        "after matching live verification in this run, name-only scan may report online"
    );
    assert_eq!(
        dev_live.identification_confidence,
        IdentificationConfidence::Confirmed
    );

    // 5. After daemon restart (fresh DeviceManager), a name-only scan MUST revert to pending
    //    (online=false, Candidate) until verified live again in the new run.
    let mgr_restarted = build_selected_wifi_mgr(&dir, mock_wifi.clone(), hint);
    let scan_restart = mgr_restarted
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_restart.ok);
    let dev_restart = scan_restart
        .devices
        .iter()
        .find(|d| d.device_key == key)
        .unwrap();
    assert!(
        !dev_restart.online,
        "after restart, name-only scan must NOT trust prior run without fresh live verification"
    );
    assert_eq!(
        dev_restart.identification_confidence,
        IdentificationConfidence::Candidate
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Blocking #4 (Part 1b): Even when a device ALREADY has a bound BSSID persisted, a name-only scan
/// (`ap.bssid == None`) cannot prove BSSID equality and MUST stay `online=false, Candidate` until
/// either a scan observes the bound BSSID or a live connection verifies the device in this run.
#[tokio::test]
async fn r4_b4_bound_bssid_device_scanned_name_only_stays_pending() {
    let dir = std::env::temp_dir().join(format!("lp-r4-b4-bound-{}", uuid::Uuid::new_v4()));
    let ssid = "Brother VC-500W 9402";
    let bound_bssid = "02:00:00:02:00:42";
    let key = build_wifi_direct_device_key(Some(bound_bssid), ssid).unwrap();

    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    let sec_store = WifiSecretStore::open(&dir).unwrap();
    crate::state_commit::commit_setup_state(
        &dir,
        &sel_store,
        Some(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: key.clone(),
            model: Some("VC-500W".into()),
            label: Some(ssid.into()),
            identity: SelectedDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-R4-BOUND".into()),
                ssid: Some(ssid.into()),
                bssid: Some("020000020042".into()),
                ..Default::default()
            },
        }]),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &sec_store,
        &[StagedWifiSecretUpdate::UpsertIdentity {
            device_key: key.clone(),
            ssid: ssid.into(),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-R4-BOUND".into()),
                custom_ssid: false,
                bssid: Some(bound_bssid.into()),
                security: Some(WifiSecurityKind::Open),
                confirmed: true,
            },
        }],
    )
    .unwrap();

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap_name_only = MockWifiAp::brother_vc500w(42, "9402");
    ap_name_only.bssid = None;
    mock_wifi.add_ap(ap_name_only);

    let mgr = build_selected_wifi_mgr(&dir, mock_wifi.clone(), hint);
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok);
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 0);
    let dev = scan.devices.iter().find(|d| d.device_key == key).unwrap();
    assert!(
        !dev.online,
        "bound-BSSID device must NOT go online from a name-only (bssid=None) scan"
    );
    assert_eq!(
        dev.identification_confidence,
        IdentificationConfidence::Candidate
    );

    // Once the scan observes the exact bound BSSID, it becomes Confirmed + online cleanly.
    let mut ap_with_bssid = MockWifiAp::brother_vc500w(42, "9402");
    ap_with_bssid.bssid = Some(bound_bssid.into());
    mock_wifi.add_ap(ap_with_bssid);
    let scan_bound = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_bound.ok);
    let dev_bound = scan_bound
        .devices
        .iter()
        .find(|d| d.device_key == key)
        .unwrap();
    assert!(dev_bound.online);
    assert_eq!(
        dev_bound.identification_confidence,
        IdentificationConfidence::Confirmed
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Blocking #4 (Part 2) + Optional: Two consecutive `lp-agent setup` add-by-SSID runs where run 1
/// learns no BSSID (`bssid = None`) and run 2 learns BSSID (`02:00:00:02:00:77`) MUST write the
/// newly learned BSSID identically into BOTH `selected_devices.json` and `wifi_secrets.json`
/// through the single identity commit path. Interactive `n` success line must be `<= 20` chars.
#[tokio::test]
async fn r4_b4_setup_second_add_by_ssid_syncs_bssid_to_both_stores_and_short_copy() {
    let _log_lock = crate::logging::test_global_logger_lock().lock().await;
    let dir = std::env::temp_dir().join(format!("lp-r4-b4-setup2-{}", uuid::Uuid::new_v4()));
    seed_creds(&dir);

    let srv = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-R4-SETUP-SN".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    let custom_ssid = "ShopR4SetupPrinter";
    let custom_pass = "SyntheticPassR499";
    let expected_key = build_wifi_direct_device_key(None, custom_ssid).unwrap();

    // Run 1 (scripted `--add-wifi-ssid`): AP has bssid = None.
    let (wifi1, hint1) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap1 = MockWifiAp::custom(1, custom_ssid, WifiSecurityKind::Wpa2Psk, Some(custom_pass))
        .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port));
    ap1.bssid = None;
    wifi1.add_ap(ap1);

    // Use interactive `n` on run 1 so we also verify the concise <= 20 char success message!
    let catalog = CatalogStore::embedded().current();
    let mut models = crate::identify_wifi::catalog_wifi_direct_models(&catalog);
    models.sort_by(|a, b| {
        a.manufacturer
            .cmp(&b.manufacturer)
            .then_with(|| a.model.cmp(&b.model))
    });
    let p950_idx = (models
        .iter()
        .position(|m| m.model.eq_ignore_ascii_case("PT-P950NW"))
        .unwrap()
        + 1)
    .to_string();

    let mut io1 = R4SetupIo::tty(
        &[Some("n"), Some(custom_ssid), Some(&p950_idx), Some("")],
        &[Some(custom_pass)],
    );
    let svc = R4NoopSvc;
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi1),
            wifi_uplink_hint: Some(hint1),
        },
        &mut io1,
        &svc,
    )
    .await
    .unwrap();

    let success_line = io1
        .transcript
        .iter()
        .find(|line| line.contains("验证成功"))
        .expect("interactive add-by-SSID must print verification success");
    assert!(
        success_line.chars().count() <= 20,
        "verification success line must be <= 20 chars, got ({} chars): {success_line}",
        success_line.chars().count()
    );

    let sel1 = SelectedDevicesStore::open(&dir).unwrap();
    let sec1 = WifiSecretStore::open(&dir).unwrap();
    let sel_entry1 = sel1
        .entry_for(TransportKind::WifiDirect, &expected_key)
        .expect("run 1 must save selection");
    let sec_rec1 = sec1
        .list_persisted_devices()
        .into_iter()
        .find(|r| r.device_key == expected_key)
        .expect("run 1 must save secret");
    assert_eq!(sel_entry1.identity.bssid, None);
    assert_eq!(sec_rec1.identity.bssid, None);
    assert_eq!(
        sel_entry1.identity.serial.as_deref(),
        Some("SYNTH-R4-SETUP-SN")
    );
    assert_eq!(
        sec_rec1.identity.serial.as_deref(),
        Some("SYNTH-R4-SETUP-SN")
    );

    // Run 2 (interactive `n` again, now AP exposes BSSID 02:00:00:02:00:77).
    let (wifi2, hint2) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap2 = MockWifiAp::custom(1, custom_ssid, WifiSecurityKind::Wpa2Psk, Some(custom_pass))
        .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port));
    ap2.bssid = Some("02:00:00:02:00:77".into());
    wifi2.add_ap(ap2);

    let mut io2 = R4SetupIo::tty(
        &[Some("n"), Some(custom_ssid), Some(&p950_idx), Some("")],
        &[Some(custom_pass)],
    );
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi2),
            wifi_uplink_hint: Some(hint2),
        },
        &mut io2,
        &svc,
    )
    .await
    .unwrap();

    let sel2 = SelectedDevicesStore::open(&dir).unwrap();
    let sec2 = WifiSecretStore::open(&dir).unwrap();
    let sel_entry2 = sel2
        .entry_for(TransportKind::WifiDirect, &expected_key)
        .expect("run 2 must keep selection");
    let sec_rec2 = sec2
        .list_persisted_devices()
        .into_iter()
        .find(|r| r.device_key == expected_key)
        .expect("run 2 must keep secret");
    assert_eq!(
        sel_entry2.identity.bssid.as_deref(),
        Some("020000020077"),
        "selected_devices.json MUST receive the newly learned BSSID on second setup verification"
    );
    assert_eq!(
        sec_rec2.identity.bssid.as_deref(),
        Some("02:00:00:02:00:77"),
        "wifi_secrets.json MUST receive the newly learned BSSID on second setup verification"
    );

    // Run 3 (scripted `--add-wifi-ssid` on another fresh state dir with open VC-500W):
    // confirm scripted path also syncs newly learned BSSID into BOTH stores!
    let dir_s = std::env::temp_dir().join(format!("lp-r4-b4-scripted2-{}", uuid::Uuid::new_v4()));
    seed_creds(&dir_s);
    let srv_vc = MockVc500wServer::start("SYNTH-R4-VC-SN", "CZ-1004", false).await;
    let vc_ssid = "ColorDeskR4Printer";
    let vc_key = build_wifi_direct_device_key(None, vc_ssid).unwrap();

    let (w_s1, h_s1) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut vc_ap1 = MockWifiAp::custom(1, vc_ssid, WifiSecurityKind::Open, None)
        .with_loopback_endpoints(Some(srv_vc.tcp_port), None, None);
    vc_ap1.bssid = None;
    w_s1.add_ap(vc_ap1);
    run_setup_with(
        SetupOptions {
            state_dir: dir_s.clone(),
            allow_insecure_lan: true,
            add_wifi_ssid: Some(vc_ssid.into()),
            add_wifi_model: Some("VC-500W".into()),
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(w_s1),
            wifi_uplink_hint: Some(h_s1),
        },
        &mut R4SetupIo::non_tty(),
        &svc,
    )
    .await
    .unwrap();

    let (w_s2, h_s2) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut vc_ap2 = MockWifiAp::custom(1, vc_ssid, WifiSecurityKind::Open, None)
        .with_loopback_endpoints(Some(srv_vc.tcp_port), None, None);
    vc_ap2.bssid = Some("02:00:00:02:00:88".into());
    w_s2.add_ap(vc_ap2);
    run_setup_with(
        SetupOptions {
            state_dir: dir_s.clone(),
            allow_insecure_lan: true,
            add_wifi_ssid: Some(vc_ssid.into()),
            add_wifi_model: Some("VC-500W".into()),
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(w_s2),
            wifi_uplink_hint: Some(h_s2),
        },
        &mut R4SetupIo::non_tty(),
        &svc,
    )
    .await
    .unwrap();

    let sel_s2 = SelectedDevicesStore::open(&dir_s).unwrap();
    let sec_s2 = WifiSecretStore::open(&dir_s).unwrap();
    assert_eq!(
        sel_s2
            .entry_for(TransportKind::WifiDirect, &vc_key)
            .unwrap()
            .identity
            .bssid
            .as_deref(),
        Some("020000020088")
    );
    assert_eq!(
        sec_s2
            .list_persisted_devices()
            .into_iter()
            .find(|r| r.device_key == vc_key)
            .unwrap()
            .identity
            .bssid
            .as_deref(),
        Some("02:00:00:02:00:88")
    );

    // Ensure non-verifying set_credential(verify=false) does NOT count as live verification!
    let (w_nv, h_nv) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap_nv =
        MockWifiAp::custom(1, custom_ssid, WifiSecurityKind::Wpa2Psk, Some(custom_pass));
    ap_nv.bssid = None;
    w_nv.add_ap(ap_nv);
    let mgr_nv = build_selected_wifi_mgr(&dir, w_nv, h_nv);
    let pre_scan_nv = mgr_nv
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(pre_scan_nv.ok);
    let set_nv = mgr_nv
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: expected_key.clone(),
            ssid: custom_ssid.into(),
            password: SecretPassphrase::new("SyntheticPassR488"),
            adapter: None,
            model: None,
            verify: false,
        })
        .await;
    assert!(
        set_nv.ok,
        "set_credential(verify=false) should succeed on hydrated device: {:?}",
        set_nv.error_message
    );
    let scan_nv = mgr_nv
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan_nv.ok);
    let dev_nv = scan_nv
        .devices
        .iter()
        .find(|d| d.device_key == expected_key)
        .unwrap();
    assert!(!dev_nv.online);
    assert_eq!(
        dev_nv.identification_confidence,
        IdentificationConfidence::Candidate
    );

    crate::logging::set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir_s);
}

/// Blocking #4 (Windows fallback path): Exercises the exact production Windows scan-list merger
/// (`merge_windows_scan_lists`) when `WlanGetAvailableNetworkList` reports an SSID absent from
/// `WlanGetNetworkBssList`, producing a name-only (`bssid: None`) `ScannedWifiAp`, and verifies
/// that `DeviceManager::wifi_scan` keeps the device `online=false, Candidate` until live verified.
#[tokio::test]
async fn r4_b4_windows_available_network_fallback_stays_pending_until_live_verify() {
    use crate::wifi::windows_profile::merge_windows_scan_lists;
    use std::collections::HashMap;

    let dir = std::env::temp_dir().join(format!("lp-r4-b4-winfb-{}", uuid::Uuid::new_v4()));
    let ssid = "Brother VC-500W 9409";
    let key = build_wifi_direct_device_key(None, ssid).unwrap();

    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    let sec_store = WifiSecretStore::open(&dir).unwrap();
    crate::state_commit::commit_setup_state(
        &dir,
        &sel_store,
        Some(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: key.clone(),
            model: Some("VC-500W".into()),
            label: Some(ssid.into()),
            identity: SelectedDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-WIN-FB".into()),
                ssid: Some(ssid.into()),
                bssid: None,
                ..Default::default()
            },
        }]),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &sec_store,
        &[StagedWifiSecretUpdate::UpsertIdentity {
            device_key: key.clone(),
            ssid: ssid.into(),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SYNTH-WIN-FB".into()),
                custom_ssid: false,
                bssid: None,
                security: Some(WifiSecurityKind::Open),
                confirmed: true,
            },
        }],
    )
    .unwrap();

    // Exact Windows WlanGetAvailableNetworkList fallback (empty BSS list -> bssid: None).
    let mut avail = HashMap::new();
    avail.insert(ssid.to_owned(), (WifiSecurityKind::Open, 78u8));
    let merged = merge_windows_scan_lists(&[], &avail);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].ssid, ssid);
    assert_eq!(merged[0].bssid, None);

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ap = MockWifiAp::brother_vc500w(9, "9409");
    ap.bssid = merged[0].bssid.clone();
    ap.signal_percent = merged[0].signal_percent;
    ap.security = merged[0].security;
    mock_wifi.add_ap(ap);

    let mgr = build_selected_wifi_mgr(&dir, mock_wifi.clone(), hint);
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok);
    assert_eq!(mock_wifi.connect_attempts_for_ssid(ssid), 0);
    let dev = scan.devices.iter().find(|d| d.device_key == key).unwrap();
    assert!(!dev.online);
    assert_eq!(
        dev.identification_confidence,
        IdentificationConfidence::Candidate
    );

    let _ = fs::remove_dir_all(&dir);
}
