//! Regression tests for B10 & S4 (Wi-Fi Direct setup & auto-verify).

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    identify_wifi::catalog_wifi_direct_models,
    logging::{set_global_logger, test_global_logger_lock},
    selection::SelectedDeviceEntry,
    session::wifi_tests::mocks::{MockBrotherConfig, MockBrotherServer, MockVc500wServer},
    usb::mock::MockUsbBackend,
    wifi::{
        WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::{WIFI_SECRETS_FILE, WifiSecretStore},
    },
};
use lp_agent_proto::{IdentificationConfidence, WifiCredentialState, WifiSecurityKind};
use std::fs;
use std::{collections::VecDeque, sync::Mutex};

struct B10Io {
    tty: bool,
    lines: VecDeque<Option<String>>,
    secrets: VecDeque<Option<String>>,
    transcript: Vec<String>,
}

impl B10Io {
    fn tty(lines: &[Option<&str>], secrets: &[Option<&str>]) -> Self {
        Self {
            tty: true,
            lines: lines.iter().map(|s| s.map(str::to_owned)).collect(),
            secrets: secrets.iter().map(|s| s.map(str::to_owned)).collect(),
            transcript: Vec::new(),
        }
    }

    fn non_tty() -> Self {
        Self {
            tty: false,
            lines: VecDeque::new(),
            secrets: VecDeque::new(),
            transcript: Vec::new(),
        }
    }

    fn output(&self) -> String {
        self.transcript.join("\n")
    }
}

impl SetupIo for B10Io {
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

struct NoopSvc {
    events: Mutex<Vec<String>>,
}

impl NoopSvc {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }
}

impl SetupServiceController for NoopSvc {
    fn ensure_privileged(&self) -> Result<()> {
        self.events.lock().unwrap().push("ensure_privileged".into());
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
        self.events.lock().unwrap().push("install_and_start".into());
        Ok(())
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-b10-{tag}-{}", uuid::Uuid::new_v4()))
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:8080".into(),
            agent_id: "agt-b10".into(),
            agent_token: "tok-b10".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

fn wifi_model_menu_index(model_name: &str) -> String {
    let catalog = CatalogStore::embedded().current();
    let mut models = catalog_wifi_direct_models(&catalog);
    models.sort_by(|a, b| {
        a.manufacturer
            .cmp(&b.manufacturer)
            .then_with(|| a.model.cmp(&b.model))
    });
    let pos = models
        .iter()
        .position(|m| m.model.eq_ignore_ascii_case(model_name))
        .expect("model must exist in Wi-Fi Direct catalog");
    (pos + 1).to_string()
}

#[tokio::test]
async fn b10_interactive_add_wifi_by_ssid_under_location_denied_verifies_and_commits_atomically() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("loc-denied");
    seed_creds(&dir);

    let srv = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-B10-SN1".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi_raw.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "Windows 位置权限关闭".into(),
    )));
    let custom_ssid = "ShopCustomLabeler";
    let custom_pass = "CustomPass9988";
    wifi_raw.add_ap(
        MockWifiAp::custom(1, custom_ssid, WifiSecurityKind::Wpa2Psk, Some(custom_pass))
            .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port)),
    );
    let p950_idx = wifi_model_menu_index("PT-P950NW");

    // 1. Cancel BEFORE final confirmation: live verify runs, but NOTHING is written to disk!
    let mut cancel_io = B10Io::tty(
        &[Some("n"), Some(custom_ssid), Some(&p950_idx), None],
        &[Some(custom_pass)],
    );
    let svc = NoopSvc::new();
    let err = run_setup_with(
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
            wifi: Arc::new(wifi_raw.clone()),
            wifi_uplink_hint: Some(wifi_hint.clone()),
        },
        &mut cancel_io,
        &svc,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("已取消"), "err={err}");
    assert!(
        !dir.join(WIFI_SECRETS_FILE).exists(),
        "canceling after SSID verification must not write wifi_secrets.json prematurely"
    );
    assert!(
        !dir.join(crate::selection::SELECTED_DEVICES_FILE).exists(),
        "canceling after SSID verification must not write selected_devices.json"
    );

    // 2. Confirm with Enter after `n` verification: both selection and confirmed secret commit!
    let mut ok_io = B10Io::tty(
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
            wifi: Arc::new(wifi_raw),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut ok_io,
        &svc,
    )
    .await
    .unwrap();

    let out = ok_io.output();
    assert!(out.contains("验证成功"), "out:\n{out}");
    assert!(
        !out.contains(custom_pass),
        "passphrase must never appear in output"
    );

    let sel = SelectedDevicesStore::open(&dir).unwrap();
    assert_eq!(sel.entries().len(), 1);
    assert_eq!(sel.entries()[0].transport, TransportKind::WifiDirect);
    assert_eq!(sel.entries()[0].model.as_deref(), Some("PT-P950NW"));

    let secrets = WifiSecretStore::open(&dir).unwrap();
    let rec = secrets.list_persisted_devices().pop().unwrap();
    assert_eq!(rec.ssid, custom_ssid);
    assert!(rec.has_secret);
    assert!(rec.identity.confirmed);
    assert!(rec.identity.custom_ssid);
    assert_eq!(rec.identity.serial.as_deref(), Some("SYNTH-B10-SN1"));

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b10_scripted_add_wifi_by_ssid_works_when_wired_and_blocks_under_pure_wifi() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("scripted");
    seed_creds(&dir);

    let srv_vc = MockVc500wServer::start("SYNTH-B10-VC1", "2", false).await;
    let (wifi_wired, hint_wired) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi_wired.add_ap(
        MockWifiAp::custom(1, "ColorDeskPrinter", WifiSecurityKind::Open, None)
            .with_loopback_endpoints(Some(srv_vc.tcp_port), None, None),
    );

    let mut io = B10Io::non_tty();
    let svc = NoopSvc::new();
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            add_wifi_ssid: Some("ColorDeskPrinter".into()),
            add_wifi_model: Some("VC-500W".into()),
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi_wired),
            wifi_uplink_hint: Some(hint_wired),
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap();

    let sel = SelectedDevicesStore::open(&dir).unwrap();
    assert_eq!(sel.entries().len(), 1);
    assert_eq!(sel.entries()[0].model.as_deref(), Some("VC-500W"));

    // Pure wireless uplink MUST reject `--add-wifi-ssid` (G3 hard boundary).
    let (wifi_pure, hint_pure) = MockWifiDirectBackend::with_wifi_uplink_and_secondary(1);
    let mut io_blocked = B10Io::non_tty();
    let err = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            add_wifi_ssid: Some("ColorDeskPrinter".into()),
            add_wifi_model: Some("VC-500W".into()),
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi_pure),
            wifi_uplink_hint: Some(hint_pure),
        },
        &mut io_blocked,
        &svc,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("仅无线上网"), "err={err}");

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn s4_auto_verify_selected_wifi_candidate_promotes_to_confirmed_and_persists_identity() {
    let dir = temp_dir("s4-autoverify");
    let srv_ql = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-S4-QL810".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ap = MockWifiAp::brother_ql810w(1, "44556").with_loopback_endpoints(
        Some(srv_ql.tcp_port),
        None,
        Some(srv_ql.snmp_port),
    );
    let dev_key =
        lp_agent_proto::build_wifi_direct_device_key(ap.bssid.as_deref(), &ap.ssid).unwrap();
    wifi_raw.add_ap(ap);

    SelectedDevicesStore::open(&dir)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: dev_key.clone(),
            model: Some("QL-810W".into()),
            label: Some("DIRECT-44556_QL-810W".into()),

            identity: Default::default(),
        }])
        .unwrap();

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_state_dir(Arc::new(wifi_raw), &dir)
    .with_selection_state_dir(&dir);
    mgr.set_wifi_feature_active(true);
    mgr.set_wifi_uplink_hint(wifi_hint);

    // Scan discovers the selected printer as Candidate (with documented default password available).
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
    assert_eq!(
        scan.devices[0]
            .wifi_direct
            .as_ref()
            .unwrap()
            .credential_state,
        WifiCredentialState::FactoryDefaultAvailable
    );

    // Background auto-verify connects once, probes live, upgrades to Confirmed with serial!
    let crate::session::AutoVerifyOutcome::Confirmed(verified) =
        mgr.auto_verify_selected_wifi_candidate(&dev_key).await
    else {
        panic!("selected Candidate Wi-Fi printer must auto-verify");
    };
    assert_eq!(
        verified.identification_confidence,
        IdentificationConfidence::Confirmed
    );
    assert_eq!(verified.model.as_deref(), Some("QL-810W"));
    assert_eq!(verified.serial.as_deref(), Some("SYNTH-S4-QL810"));

    // Confirmed identity is persisted in wifi_secrets.json so restarts stay Confirmed.
    let secrets = WifiSecretStore::open(&dir).unwrap();
    let rec = secrets
        .list_persisted_devices()
        .into_iter()
        .find(|r| r.device_key == dev_key)
        .expect("persisted identity record");
    assert!(rec.identity.confirmed);
    assert_eq!(rec.identity.serial.as_deref(), Some("SYNTH-S4-QL810"));

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn s7_powered_off_bt_and_disabled_ble_reported_unavailable() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("s7-bt-ble-off");
    seed_creds(&dir);

    let bt = crate::bt::mock::MockBtClassicBackend::new();
    bt.set_adapters(vec![crate::bt::BtAdapterInfo {
        adapter_id: "hci0".into(),
        address: Some("02:00:00:00:00:01".into()),
        powered: false,
    }]);
    let ble = crate::ble::mock::MockBleBackend::new();
    ble.set_adapter_enabled(false);

    let mut io = B10Io::tty(&[Some("")], &[]);
    let svc = NoopSvc::new();
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(bt),
            ble: Arc::new(ble),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap();

    let out = io.output();
    assert!(
        out.contains("可用接入：USB")
            && !out.contains("可用接入：USB、经典蓝牙")
            && !out.contains("可用接入：USB、低功耗蓝牙"),
        "powered-off BT/BLE must not be listed as available:\n{out}"
    );
    assert!(
        out.contains("不可用：经典蓝牙、低功耗蓝牙"),
        "powered-off BT/BLE must be listed as unavailable:\n{out}"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn o1_setup_sanitizes_control_chars_and_disambiguates_duplicate_rows() {
    let dir = temp_dir("o1-format");
    let prev = SelectedDevicesStore::open(&dir).unwrap();

    let make_wifi_dev = |key: &str, ssid: &str, serial: Option<&str>| ReportedDevice {
        device_key: key.to_owned(),
        transport: TransportKind::WifiDirect,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: serial.map(str::to_owned),
        port_path: None,
        adapter_id: None,
        location_warning: None,
        manufacturer: Some("Brother".to_owned()),
        model: Some("QL-810W".to_owned()),
        adapter: Some("brother-ql".to_owned()),
        protocol_family: Some("ql".to_owned()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: Some(lp_agent_proto::WifiDirectDeviceMeta {
            ssid: ssid.to_owned(),
            bssid: None,
            signal_percent: Some(80),
            security: WifiSecurityKind::Wpa2Psk,
            credential_state: WifiCredentialState::Configured,
            connected: false,
            custom_ssid: true,
        }),
    };

    // Two distinct devices sharing the same model and renamed SSID, plus a third carrying
    // ANSI ESC / CR / LF / BEL control bytes that must be rendered as visible escaped text.
    let dev_a = make_wifi_dev("wd-ssid-1111aaaa", "OfficeLabel", None);
    let dev_b = make_wifi_dev("wd-ssid-2222bbbb", "OfficeLabel", None);
    let dev_c = make_wifi_dev("wd-ssid-3333cccc", "\x1b[31mLab\r\n\x07Printer", None);
    let mut io = B10Io::tty(&[], &[]);

    print_device_list(&[dev_a, dev_b, dev_c], &[], &[], &prev, &mut io);
    let out = io.output();

    assert!(!out.contains('\x1b'), "raw ESC must be escaped:\n{out}");
    assert!(!out.contains('\r'), "raw CR must be escaped:\n{out}");
    assert!(!out.contains('\x07'), "raw BEL must be escaped:\n{out}");
    assert!(
        out.contains(r"\u{1b}[31mLab\r\n\u{7}Printer"),
        "control characters must be converted to visible escaped text:\n{out}"
    );
    assert!(
        out.contains("OfficeLabel #AAAA"),
        "row 1 must show key suffix:\n{out}"
    );
    assert!(
        out.contains("OfficeLabel #BBBB"),
        "row 2 must show key suffix:\n{out}"
    );

    let _ = fs::remove_dir_all(&dir);
}

struct SampleTtyIo {
    lines: VecDeque<Option<String>>,
    secrets: VecDeque<Option<String>>,
    out: String,
}

impl SampleTtyIo {
    fn new(lines: &[Option<&str>], secrets: &[Option<&str>]) -> Self {
        Self {
            lines: lines.iter().map(|s| s.map(str::to_owned)).collect(),
            secrets: secrets.iter().map(|s| s.map(str::to_owned)).collect(),
            out: String::new(),
        }
    }
}

impl SetupIo for SampleTtyIo {
    fn is_tty(&self) -> bool {
        true
    }
    fn write_line(&mut self, text: &str) {
        self.out.push_str(text);
        self.out.push('\n');
    }
    fn write_prompt(&mut self, text: &str) {
        self.out.push_str(text);
    }
    fn read_line(&mut self) -> Result<Option<String>> {
        let next = self.lines.pop_front().flatten();
        if let Some(ref s) = next {
            self.out.push_str(s);
        }
        self.out.push('\n');
        Ok(next)
    }
    fn read_secret(&mut self) -> Result<Option<String>> {
        let next = self.secrets.pop_front().flatten();
        self.out.push('\n');
        Ok(next)
    }
}

struct ToggleSvc(Mutex<bool>);

impl ToggleSvc {
    fn new(running: bool) -> Self {
        Self(Mutex::new(running))
    }
}

impl SetupServiceController for ToggleSvc {
    fn ensure_privileged(&self) -> Result<()> {
        Ok(())
    }
    fn is_running(&self) -> Result<bool> {
        Ok(*self.0.lock().unwrap())
    }
    fn stop_if_running(&self) -> Result<bool> {
        let mut g = self.0.lock().unwrap();
        let was = *g;
        *g = false;
        Ok(was)
    }
    fn start_existing(&self) -> Result<()> {
        *self.0.lock().unwrap() = true;
        Ok(())
    }
    fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
        *self.0.lock().unwrap() = true;
        Ok(())
    }
}

#[tokio::test]
async fn r3_setup_three_canonical_flows_end_to_end() {
    use crate::{
        ble::mock::{MockBleBackend, MockBleDevice},
        bt::mock::{MockBtClassicBackend, MockBtDevice},
        usb::mock::MockUsbDevice,
    };

    let _log_lock = test_global_logger_lock().lock().await;
    let print_samples = std::env::var_os("LP_PRINT_SAMPLES").is_some();

    // 1. First install (pairing + multi-transport discovery + selection + hidden Wi-Fi passphrase)
    let dir1 = temp_dir("sample-1");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let enroll_task = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if let Ok((mut s, _)) = listener.accept().await {
            let mut buf = vec![0u8; 4096];
            let _ = s.read(&mut buf).await;
            let body = serde_json::to_string(&lp_agent_proto::EnrollResponse {
                agent_id: "agt-demo".into(),
                agent_token: "tok-demo".into(),
                ws_path: Some("/api/agent/ws".into()),
                catalog_hash: None,
            })
            .unwrap();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes()).await;
        }
    });
    let usb1 = Arc::new(MockUsbBackend::new());
    usb1.attach(MockUsbDevice::brother_pt_p950nw("DEMO-USB-01"));
    let bt1 = Arc::new(MockBtClassicBackend::new());
    let mut bt_dev = MockBtDevice::epson_lw_c410(0x11);
    bt_dev.push_read(crate::bt::mock::epson_ascii_bdc_st_frame(0, 0, 3, 0));
    bt1.attach(bt_dev);
    let ble1 = Arc::new(MockBleBackend::new());
    let mut ble_dev = MockBleDevice::epson_lw_c630(1);
    ble_dev.push_reply(crate::ble::mock::epson_ble_bdc_st2_36b(0, 0, 0, 5, 0, 0));
    ble1.attach(ble_dev);
    let (wifi1, hint1) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi1.add_ap(MockWifiAp::brother_ql810w(1, "22222"));
    wifi1.add_ap(MockWifiAp::brother_td2350d(2, "33333", "DemoPass1234"));
    let mut io1 = SampleTtyIo::new(
        &[Some(&format!("http://{addr}")), Some("1,5")],
        &[Some("DEMO-PAIR-CODE"), Some("DemoPass1234")],
    );
    let svc1 = ToggleSvc::new(false);
    run_setup_with(
        SetupOptions {
            state_dir: dir1.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: usb1,
            bt: bt1,
            ble: ble1,
            wifi: Arc::new(wifi1),
            wifi_uplink_hint: Some(hint1),
        },
        &mut io1,
        &svc1,
    )
    .await
    .unwrap();
    enroll_task.abort();
    assert!(!io1.out.contains("DEMO-PAIR-CODE"));
    assert!(!io1.out.contains("DemoPass1234"));
    assert!(io1.out.contains("配置完成，已选 2 台，服务已启动"));

    // 2. Re-run with running service confirmation (`y`) + offline selected device preserved on Enter
    let dir2 = temp_dir("sample-2");
    seed_creds(&dir2);
    let offline_usb = MockUsbDevice::brother_pt_p950nw("DEMO-OFFLINE-01");
    let offline_key = offline_usb.summary.device_key.clone();
    SelectedDevicesStore::open(&dir2)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: offline_key,
            model: Some("Brother PT-P950NW".into()),
            label: Some("序列号 DEMO-OFFLINE-01".into()),
            identity: Default::default(),
        }])
        .unwrap();
    let _rt2 = crate::runtime_status::RuntimeStatusTracker::new(&dir2);
    let usb2 = Arc::new(MockUsbBackend::new());
    usb2.attach(MockUsbDevice::epson_lw_z5000("DEMO-ONLINE-02"));
    let mut io2 = SampleTtyIo::new(&[Some("y"), Some("")], &[]);
    let svc2 = ToggleSvc::new(true);
    run_setup_with(
        SetupOptions {
            state_dir: dir2.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: usb2,
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io2,
        &svc2,
    )
    .await
    .unwrap();
    assert!(io2.out.contains("离线已选："));
    assert!(io2.out.contains("配置完成，已选 1 台，服务已启动"));

    // 3. Add renamed Wi-Fi Direct printer by SSID (`n`) under Windows location permission denied
    let dir3 = temp_dir("sample-3");
    seed_creds(&dir3);
    let srv3 = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "DEMO-WIFI-SN3".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let (wifi3, hint3) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi3.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "位置权限关闭".into(),
    )));
    wifi3.add_ap(
        MockWifiAp::custom(
            1,
            "LabDeskPrinter",
            WifiSecurityKind::Wpa2Psk,
            Some("LabDirect99"),
        )
        .with_loopback_endpoints(Some(srv3.tcp_port), None, Some(srv3.snmp_port)),
    );
    let p950_idx = wifi_model_menu_index("PT-P950NW");
    let mut io3 = SampleTtyIo::new(
        &[Some("n"), Some("LabDeskPrinter"), Some(&p950_idx), Some("")],
        &[Some("LabDirect99")],
    );
    let svc3 = ToggleSvc::new(false);
    run_setup_with(
        SetupOptions {
            state_dir: dir3.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi3),
            wifi_uplink_hint: Some(hint3),
        },
        &mut io3,
        &svc3,
    )
    .await
    .unwrap();
    assert!(!io3.out.contains("LabDirect99"));
    assert!(io3.out.contains("验证成功"));
    assert!(io3.out.contains("配置完成，已选 1 台，服务已启动"));

    if print_samples {
        println!("=== SAMPLE 1 ===\n{}", io1.out);
        println!("=== SAMPLE 2 ===\n{}", io2.out);
        println!("=== SAMPLE 3 ===\n{}", io3.out);
    }

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir1);
    let _ = fs::remove_dir_all(&dir2);
    let _ = fs::remove_dir_all(&dir3);
}
