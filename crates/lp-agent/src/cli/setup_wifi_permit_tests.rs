//! Regression tests proving all three setup/background/shutdown Wi-Fi Direct paths are governed by
//! the single revocable [`crate::wifi::permit::WifiPermitAuthority`]:
//! - Path 1: `setup_wifi_add` + `DeviceManager::verify_wifi_device_without_saving` (including when
//!   `LocationPermissionDenied` is set: location denial only bypasses scan, never the uplink gate).
//! - Path 2: Unified `WifiBackgroundController` + `DeviceManager::auto_verify_selected_wifi_candidate`
//!   (single NIC controller, no retry while revoked, immediate cancel + disconnect on revocation,
//!   clean retry after wired permit restoration).
//! - Path 3: `DeviceManager::shutdown_wifi` on `setup` exit and `PlatformClient` teardown (zero
//!   NIC writes under wireless/unknown uplink; refreshes stale Wired permit before teardown so
//!   leftover recovery and protected NICs are never mutated).

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    client::wifi_bg::{BgWifiEvent, WifiBackgroundController},
    logging::{set_global_logger, test_global_logger_lock},
    selection::SelectedDeviceEntry,
    session::{AutoVerifyOutcome, wifi_tests::mocks::MockVc500wServer},
    usb::mock::MockUsbBackend,
    wifi::{
        PrimaryUplinkKind, UplinkHint, WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent, MockWifiNic},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    AgentCapabilities, IdentificationConfidence, ReportedDevice, TransportKind, WifiScanRequest,
    WifiSecurityKind,
};
use std::{
    collections::{HashMap, VecDeque},
    net::Ipv4Addr,
    time::Duration,
};
use tokio::{
    net::TcpListener,
    sync::{Notify, mpsc},
    time::timeout,
};

struct PermitTestIo {
    tty: bool,
    lines: VecDeque<Option<String>>,
    transcript: Vec<String>,
}

impl PermitTestIo {
    fn tty(lines: &[Option<&str>]) -> Self {
        Self {
            tty: true,
            lines: lines.iter().map(|s| s.map(str::to_owned)).collect(),
            transcript: Vec::new(),
        }
    }

    fn non_tty() -> Self {
        Self {
            tty: false,
            lines: VecDeque::new(),
            transcript: Vec::new(),
        }
    }
}

impl SetupIo for PermitTestIo {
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
        Ok(None)
    }
}

struct NoopPermitSvc;

impl SetupServiceController for NoopPermitSvc {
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

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "lp-agent-wifi-permit-{tag}-{}",
        uuid::Uuid::new_v4()
    ))
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:8080".into(),
            agent_id: "agt-permit".into(),
            agent_token: "tok-permit".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

fn build_manager(mock: MockWifiDirectBackend, hint: UplinkHint) -> DeviceManager {
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(5),
            scan_timeout: Duration::from_secs(3),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
    );
    mgr.set_wifi_uplink_hint(hint);
    mgr.set_wifi_feature_active(true);
    mgr
}

async fn wait_permit_active(
    rx: &mut tokio::sync::watch::Receiver<crate::wifi::permit::WifiPermitSnapshot>,
    want_active: bool,
) {
    timeout(Duration::from_secs(2), async {
        while rx.borrow().is_active_at(tokio::time::Instant::now()) != want_active {
            rx.changed().await.unwrap();
        }
    })
    .await
    .expect("monitor must update permit state");
}

fn assert_zero_nic_writes(mock: &MockWifiDirectBackend, nic_ids: &[&str]) {
    let events = mock.events();
    let writes: Vec<&MockWifiEvent> = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                MockWifiEvent::Scan { .. }
                    | MockWifiEvent::ConnectAttempt { .. }
                    | MockWifiEvent::Disconnect { .. }
                    | MockWifiEvent::RecoverLeftoverState
            )
        })
        .collect();
    assert!(
        writes.is_empty(),
        "expected ZERO NIC write events, observed: {writes:?}"
    );
    for nic_id in nic_ids {
        let snap = mock
            .nic_snapshot(nic_id)
            .unwrap_or_else(|| panic!("missing NIC {nic_id}"));
        assert!(
            !snap.touched_by_agent,
            "NIC {nic_id} must not be touched when permit is closed"
        );
    }
}

/// Path 1 (no permit): Pure wireless and unknown uplink MUST block both interactive/scripted
/// SSID add and direct `verify_wifi_device_without_saving` with ZERO NIC writes — even when
/// `LocationPermissionDenied` is active.
#[tokio::test]
async fn p1_setup_add_wifi_no_permit_zero_nic_writes() {
    let _log_lock = test_global_logger_lock().lock().await;

    // 1. Pure wireless uplink + LocationPermissionDenied.
    let dir_wlan = temp_dir("p1-wlan");
    seed_creds(&dir_wlan);
    let (wlan_mock, wlan_hint) = MockWifiDirectBackend::with_wifi_uplink_and_secondary(1);
    wlan_mock.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "位置权限关闭".into(),
    )));
    wlan_mock.add_ap(MockWifiAp::brother_vc500w(1, "8810"));

    let mut io = PermitTestIo::non_tty();
    let err = run_setup_with(
        SetupOptions {
            state_dir: dir_wlan.clone(),
            allow_insecure_lan: true,
            no_service: true,
            add_wifi_ssid: Some("Brother VC-500W 8810".into()),
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wlan_mock.clone()),
            wifi_uplink_hint: Some(wlan_hint.clone()),
        },
        &mut io,
        &NoopPermitSvc,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("无线上网") || err.to_string().contains("无线直连"),
        "unexpected error under pure wireless: {err}"
    );
    assert_zero_nic_writes(&wlan_mock, &["wlan0", "wlan1"]);

    let wlan_mgr = build_manager(wlan_mock.clone(), wlan_hint);
    assert!(
        wlan_mgr
            .verify_wifi_device_without_saving("Brother VC-500W 8810", Some("VC-500W"), None)
            .await
            .is_err()
    );
    assert_zero_nic_writes(&wlan_mock, &["wlan0", "wlan1"]);

    // 2. Unknown uplink + LocationPermissionDenied (interactive `n` and direct verify).
    let dir_unk = temp_dir("p1-unk");
    seed_creds(&dir_unk);
    let (unk_mock, unk_hint) = MockWifiDirectBackend::with_unknown_uplink_and_secondary(1);
    unk_mock.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "位置权限关闭".into(),
    )));
    unk_mock.add_ap(MockWifiAp::brother_vc500w(1, "8811"));

    let mut tty_io = PermitTestIo::tty(&[Some("n"), None]);
    let _ = run_setup_with(
        SetupOptions {
            state_dir: dir_unk.clone(),
            allow_insecure_lan: true,
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(unk_mock.clone()),
            wifi_uplink_hint: Some(unk_hint.clone()),
        },
        &mut tty_io,
        &NoopPermitSvc,
    )
    .await;
    assert_zero_nic_writes(&unk_mock, &["wlan0"]);

    let unk_mgr = build_manager(unk_mock.clone(), unk_hint);
    assert!(
        unk_mgr
            .verify_wifi_device_without_saving("Brother VC-500W 8811", Some("VC-500W"), None)
            .await
            .is_err()
    );
    assert_zero_nic_writes(&unk_mock, &["wlan0"]);

    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir_wlan);
    let _ = std::fs::remove_dir_all(&dir_unk);
}

/// Path 1 (mid-flight revocation): Revoking the Wi-Fi Direct permit mid-connect OR mid-probe
/// during `verify_wifi_device_without_saving` MUST abort immediately and disconnect the secondary
/// NIC without touching any protected uplink NIC.
#[tokio::test]
async fn p1_setup_add_wifi_mid_connect_and_mid_probe_revocation_aborts_and_disconnects() {
    // Subcase A: Mid-connect revocation under LocationPermissionDenied.
    let (mock_conn, hint_conn) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_conn.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "位置权限关闭".into(),
    )));
    mock_conn.add_ap(MockWifiAp::brother_vc500w(1, "8801"));
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    mock_conn.set_connect_gate(Some((started.clone(), release.clone())));

    let mgr_conn = build_manager(mock_conn.clone(), hint_conn);
    let mon_a = mgr_conn
        .spawn_wifi_uplink_monitor(Duration::from_millis(40))
        .expect("wifi monitor should spawn");
    let verify_task = {
        let mgr = mgr_conn.clone();
        tokio::spawn(async move {
            mgr.verify_wifi_device_without_saving("Brother VC-500W 8801", Some("VC-500W"), None)
                .await
        })
    };

    timeout(Duration::from_secs(3), started.notified())
        .await
        .expect("verify should reach connect gate");

    // Host flips from Wired to pure Wireless (protected wlan9 + non-protected secondary wlan0).
    // Rely on the independent `WifiUplinkMonitor` rather than calling `assess_host()` manually.
    mock_conn.add_nic(MockWifiNic::primary_wifi_uplink(
        9,
        "OfficeWiFi",
        Ipv4Addr::new(203, 0, 113, 20),
    ));
    mock_conn.set_primary_uplink(PrimaryUplinkKind::Wireless);

    let res = timeout(Duration::from_secs(3), verify_task)
        .await
        .expect("mid-connect revocation must abort immediately without waiting for release")
        .unwrap();
    mon_a.stop().await;
    assert!(res.is_err(), "revoked mid-connect verify must fail");
    assert!(
        mock_conn.disconnect_count_for_nic("wlan0") >= 1,
        "abandoned secondary NIC wlan0 must be disconnected on revocation"
    );
    assert!(mock_conn.all_nics_clean(), "secondary NIC must be clean");
    assert!(
        !mock_conn.nic_snapshot("wlan9").unwrap().touched_by_agent,
        "protected primary NIC wlan9 must stay untouched"
    );

    // Subcase B: Mid-probe revocation while TCP probe is awaiting printer reply.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stalled_port = listener.local_addr().unwrap().port();
    let probe_accepted = Arc::new(Notify::new());
    let probe_accepted_srv = probe_accepted.clone();
    let hold_conn = tokio::spawn(async move {
        if let Ok((_stream, _)) = listener.accept().await {
            probe_accepted_srv.notify_waiters();
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });

    let (mock_probe, hint_probe) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_probe.add_ap(
        MockWifiAp::brother_vc500w(1, "8802").with_loopback_endpoints(
            Some(stalled_port),
            None,
            None,
        ),
    );
    let mgr_probe = build_manager(mock_probe.clone(), hint_probe);
    let mon_b = mgr_probe
        .spawn_wifi_uplink_monitor(Duration::from_millis(40))
        .expect("wifi monitor should spawn");

    let probe_task = {
        let mgr = mgr_probe.clone();
        tokio::spawn(async move {
            mgr.verify_wifi_device_without_saving("Brother VC-500W 8802", Some("VC-500W"), None)
                .await
        })
    };

    timeout(Duration::from_secs(3), probe_accepted.notified())
        .await
        .expect("TCP probe should connect to stalled listener");

    // Flip to wireless while protocol probe is blocked on socket read; let monitor revoke it.
    mock_probe.add_nic(MockWifiNic::primary_wifi_uplink(
        9,
        "OfficeWiFi",
        Ipv4Addr::new(203, 0, 113, 21),
    ));
    mock_probe.set_primary_uplink(PrimaryUplinkKind::Wireless);

    let probe_out = timeout(Duration::from_secs(2), probe_task)
        .await
        .expect("mid-probe revocation must abort well before probe timeout")
        .unwrap();
    mon_b.stop().await;
    assert!(probe_out.is_err(), "revoked mid-probe verify must fail");
    assert!(
        mock_probe.disconnect_count_for_nic("wlan0") >= 1,
        "secondary NIC wlan0 must disconnect after mid-probe revocation"
    );
    assert!(mock_probe.all_nics_clean(), "all NICs must be clean");
    assert!(
        !mock_probe.nic_snapshot("wlan9").unwrap().touched_by_agent,
        "protected primary NIC wlan9 must stay untouched"
    );
    hold_conn.abort();
}

/// Path 2 (no permit): Under pure wireless or unknown uplink, `WifiBackgroundController` and
/// `auto_verify_selected_wifi_candidate` MUST refuse work with ZERO NIC writes.
#[tokio::test]
async fn p2_bg_wifi_verifier_no_permit_zero_nic_writes() {
    for (label, (mock, hint), nic_ids) in [
        (
            "wireless",
            MockWifiDirectBackend::with_wifi_uplink_and_secondary(1),
            vec!["wlan0", "wlan1"],
        ),
        (
            "unknown",
            MockWifiDirectBackend::with_unknown_uplink_and_secondary(1),
            vec!["wlan0"],
        ),
    ] {
        let dir = temp_dir(&format!("p2-nopermit-{label}"));
        let ssid = "Brother VC-500W 8820";
        let ap = MockWifiAp::brother_vc500w(1, "8820");
        let dev_key =
            lp_agent_proto::build_wifi_direct_device_key(ap.bssid.as_deref(), ssid).unwrap();
        mock.add_ap(ap);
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
        let mgr = build_manager(mock.clone(), hint).with_selection_state_dir(&dir);
        let _ = mgr.wifi_pool().assess_host().await;

        let catalog = mgr.catalog().current();
        let ident = crate::identify_wifi::identify_wifi_by_ssid(
            &catalog,
            ssid,
            Some("02:00:00:02:00:01"),
            WifiSecurityKind::Open,
        )
        .unwrap();
        let rep = ident.to_reported_device(
            true,
            false,
            None,
            lp_agent_proto::WifiCredentialState::NotRequired,
        );
        {
            let mut st = mgr.wifi_state().lock().unwrap();
            st.upsert_device(ident, true, false);
        }

        let mut known = HashMap::new();
        known.insert((TransportKind::WifiDirect, dev_key.clone()), rep);
        let mut bg = WifiBackgroundController::new(false);
        assert!(
            !bg.trigger_verify_from_known(mgr.clone(), &known),
            "{label}: trigger_verify_from_known must refuse when permit is closed"
        );
        assert!(
            !bg.trigger_scan(mgr.clone()),
            "{label}: trigger_scan must refuse when permit is closed"
        );
        assert!(
            matches!(
                mgr.auto_verify_selected_wifi_candidate(&dev_key).await,
                AutoVerifyOutcome::PermitRevoked
            ),
            "{label}: direct auto_verify_selected_wifi_candidate must return PermitRevoked"
        );
        assert_zero_nic_writes(&mock, &nic_ids);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Path 2 (unified controller & mid-connect revocation):
/// - Single `WifiBackgroundController` prevents concurrent scan + verify.
/// - Mid-connect permit revocation immediately cancels verification and disconnects secondary NIC.
/// - While permit stays revoked, repeated triggers do NOT retry (zero additional connect attempts).
/// - Once wired permit returns, verification retries cleanly and promotes `Candidate` -> `Confirmed`.
#[tokio::test]
async fn p2_bg_wifi_verifier_revocation_aborts_no_retry_until_restored() {
    let dir = temp_dir("p2-revocation");
    let vc_srv = MockVc500wServer::start("SYNTH-P2-VC500W", "CZ-1004", false).await;
    let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ssid = "Brother VC-500W 8803";
    let ap = MockWifiAp::brother_vc500w(1, "8803").with_loopback_endpoints(
        Some(vc_srv.tcp_port),
        None,
        None,
    );
    let dev_key =
        lp_agent_proto::build_wifi_direct_device_key(ap.bssid.as_deref(), &ap.ssid).unwrap();
    mock.add_ap(ap);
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
    let mgr = build_manager(mock.clone(), hint).with_selection_state_dir(&dir);
    let mon = mgr
        .spawn_wifi_uplink_monitor(Duration::from_millis(40))
        .expect("wifi monitor should spawn");
    let mut permit_rx = mgr.wifi_pool().subscribe_permit();

    // 1. Initial scan while Wired discovers Candidate VC-500W.
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok, "initial scan failed: {scan:?}");
    let cand = scan
        .devices
        .into_iter()
        .find(|d| d.wifi_direct.as_ref().is_some_and(|w| w.ssid == ssid))
        .expect("VC-500W candidate must be discovered");
    assert_eq!(
        cand.identification_confidence,
        IdentificationConfidence::Candidate
    );
    assert_eq!(cand.device_key, dev_key);

    let mut known: HashMap<(TransportKind, String), ReportedDevice> = HashMap::new();
    known.insert((TransportKind::WifiDirect, dev_key.clone()), cand);

    // 2. Start background verify with connect gate held.
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    mock.set_connect_gate(Some((started.clone(), release.clone())));

    let mut bg = WifiBackgroundController::new(true);
    assert!(
        bg.trigger_verify_from_known(mgr.clone(), &known),
        "verify should start while Wired permit is active"
    );
    timeout(Duration::from_secs(3), started.notified())
        .await
        .expect("bg verify should reach connect gate");
    assert!(bg.is_busy());
    assert!(
        !bg.trigger_scan(mgr.clone()),
        "unified controller must block scan while verify is in flight"
    );

    // 3. Flip to wireless mid-connect; wait for the independent monitor to revoke the permit.
    mock.add_nic(MockWifiNic::primary_wifi_uplink(
        9,
        "OfficeWiFi",
        Ipv4Addr::new(203, 0, 113, 22),
    ));
    mock.set_primary_uplink(PrimaryUplinkKind::Wireless);
    wait_permit_active(&mut permit_rx, false).await;

    let (out_tx, _out_rx) = mpsc::unbounded_channel();
    let mut last_caps = AgentCapabilities::default();
    bg.reconcile_permit_update(&mgr, &mut last_caps, &mut known, &out_tx)
        .await;

    assert!(!bg.is_busy(), "revocation must cancel active verify task");
    assert!(
        mock.disconnect_count_for_nic("wlan0") >= 1,
        "secondary NIC wlan0 must disconnect immediately on revocation"
    );
    assert!(mock.all_nics_clean(), "secondary NIC must be clean");
    assert!(
        !mock.nic_snapshot("wlan9").unwrap().touched_by_agent,
        "protected primary NIC wlan9 must remain untouched"
    );

    // 4. While permit remains revoked, NO retries may occur.
    let attempts_while_revoked = mock.connect_attempts_for_ssid(ssid);
    assert!(
        !bg.trigger_verify_from_known(mgr.clone(), &known),
        "controller must suppress verify retries while permit is revoked"
    );
    assert_eq!(
        mock.connect_attempts_for_ssid(ssid),
        attempts_while_revoked,
        "zero connect attempts allowed while permit is revoked"
    );

    // 5. Restore wired uplink; wait for the independent monitor to re-issue permit.
    mock.remove_nic("wlan9");
    mock.set_connect_gate(None);
    mock.set_primary_uplink(PrimaryUplinkKind::Wired);
    wait_permit_active(&mut permit_rx, true).await;

    bg.reconcile_permit_update(&mgr, &mut last_caps, &mut known, &out_tx)
        .await;
    // Wait for the restored scan to finish, then trigger verify (mirrors `session.rs` loop).
    let ev1 = timeout(Duration::from_secs(3), bg.recv())
        .await
        .expect("restored scan should finish")
        .expect("channel open");
    assert!(matches!(ev1, BgWifiEvent::ScanFinished));
    for dev in mgr.list_wifi_devices_from_permit() {
        known.insert((TransportKind::WifiDirect, dev.device_key.clone()), dev);
    }
    assert!(
        bg.trigger_verify_from_known(mgr.clone(), &known),
        "aborted candidate must remain eligible and retry once wired permit returns"
    );
    let ev2 = timeout(Duration::from_secs(3), bg.recv())
        .await
        .expect("restored verify should complete")
        .expect("channel open");
    match ev2 {
        BgWifiEvent::Verified(dev) => {
            assert_eq!(dev.device_key, dev_key);
            assert_eq!(
                dev.identification_confidence,
                IdentificationConfidence::Confirmed
            );
            assert_eq!(dev.model.as_deref(), Some("VC-500W"));
        }
        other => panic!(
            "expected Verified event after wired restore, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    mon.stop().await;
    assert!(mock.all_nics_clean());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Path 3 (no permit): `shutdown_wifi()` (both directly and at `setup` exit) MUST perform ZERO
/// NIC writes and preserve leftover dirty state under pure wireless or unknown uplink.
#[tokio::test]
async fn p3_shutdown_wifi_under_wireless_or_unknown_zero_nic_writes() {
    let _log_lock = test_global_logger_lock().lock().await;

    // 1. Direct `shutdown_wifi()` under pure wireless uplink with leftover dirty NIC.
    let (wlan_mock, wlan_hint) = MockWifiDirectBackend::with_wifi_uplink_and_secondary(1);
    wlan_mock.set_leftover_dirty_state("wlan1", true);
    let wlan_mgr = build_manager(wlan_mock.clone(), wlan_hint);
    wlan_mgr.shutdown_wifi().await;
    assert!(
        wlan_mock
            .nic_snapshot("wlan1")
            .unwrap()
            .leftover_dirty_state,
        "shutdown_wifi under pure wireless must preserve leftover dirty state"
    );
    assert_zero_nic_writes(&wlan_mock, &["wlan0", "wlan1"]);

    // 2. Full `setup` exit (`run_setup_with` -> `mgr.shutdown_wifi().await`) under unknown uplink.
    let dir = temp_dir("p3-setup-unk");
    seed_creds(&dir);
    let (unk_mock, unk_hint) = MockWifiDirectBackend::with_unknown_uplink_and_secondary(1);
    unk_mock.set_leftover_dirty_state("wlan0", true);
    let mut io = PermitTestIo::non_tty();
    let _ = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            no_service: true,
            select_all: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(unk_mock.clone()),
            wifi_uplink_hint: Some(unk_hint),
        },
        &mut io,
        &NoopPermitSvc,
    )
    .await;
    assert!(
        unk_mock.nic_snapshot("wlan0").unwrap().leftover_dirty_state,
        "setup exit shutdown_wifi under unknown uplink must preserve leftover dirty state"
    );
    assert_zero_nic_writes(&unk_mock, &["wlan0"]);

    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir);
}
