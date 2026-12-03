//! Security and atomicity regression tests for `lp-agent setup` (B6 / S1).

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    logging::{set_global_logger, test_global_logger_lock},
    selection::SelectedDeviceEntry,
    usb::mock::MockUsbBackend,
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::{WIFI_SECRETS_FILE, WifiSecretStore},
    },
};
use std::{collections::VecDeque, fs, path::Path, sync::Mutex};

struct ScriptedIo {
    tty: bool,
    lines: VecDeque<Option<String>>,
    secrets: VecDeque<Option<String>>,
    transcript: Vec<String>,
}

impl ScriptedIo {
    fn tty(lines: &[Option<&str>], secrets: &[Option<&str>]) -> Self {
        Self {
            tty: true,
            lines: lines.iter().map(|v| v.map(str::to_owned)).collect(),
            secrets: secrets.iter().map(|v| v.map(str::to_owned)).collect(),
            transcript: Vec::new(),
        }
    }

    fn joined_output(&self) -> String {
        self.transcript.join("\n")
    }
}

impl SetupIo for ScriptedIo {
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

struct NoopServiceCtrl {
    events: Mutex<Vec<String>>,
}

impl NoopServiceCtrl {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
        }
    }
}

impl SetupServiceController for NoopServiceCtrl {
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
    std::env::temp_dir().join(format!("lp-agent-sec-{tag}-{}", uuid::Uuid::new_v4()))
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:8080".into(),
            agent_id: "agt-sec".into(),
            agent_token: "tok-sec".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

#[tokio::test]
async fn b6_s1_cancel_on_second_wifi_password_leaves_disk_untouched() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("cancel-second-pw");
    seed_creds(&dir);

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi_raw.add_ap(MockWifiAp::brother_td2350d(1, "11111", "SynthPassOne11"));
    wifi_raw.add_ap(MockWifiAp::brother_td2350d(2, "22222", "SynthPassTwo22"));

    // Select both devices, enter password for #1, then cancel (EOF) at #2 password prompt.
    let mut io = ScriptedIo::tty(&[Some("all")], &[Some("SynthPassOne11"), None]);
    let svc = NoopServiceCtrl::new();

    let err = run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("已取消"), "err={err}");

    // Neither wifi_secrets.json nor selected_devices.json may be created/modified on cancel.
    assert!(
        !dir.join(WIFI_SECRETS_FILE).exists(),
        "canceling at the second password prompt must not persist the first printer's secret"
    );
    assert!(
        !SelectedDevicesStore::open(&dir)
            .unwrap()
            .has_selected_devices(),
        "selection must stay empty on cancel"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn b6_s1_overly_wide_secret_file_fails_setup_instead_of_memory_fallback() {
    use std::os::unix::fs::PermissionsExt;

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("wide-secret");
    seed_creds(&dir);
    let secret_path = dir.join(WIFI_SECRETS_FILE);
    fs::write(&secret_path, br#"{"version":2,"entries":{}}"#).unwrap();
    fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o644)).unwrap();

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi_raw.add_ap(MockWifiAp::brother_td2350d(1, "11111", "SynthPassOne11"));

    let mut io = ScriptedIo::tty(&[Some("")], &[Some("SynthPassOne11")]);
    let svc = NoopServiceCtrl::new();

    let res = run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut io,
        &svc,
    )
    .await;

    assert!(
        res.is_err(),
        "setup MUST fail when wifi_secrets.json permissions are overly wide instead of falling back to memory; output:\n{}",
        io.joined_output()
    );
    assert!(
        !io.joined_output().contains("配置完成"),
        "failed setup must not print completion summary"
    );
    assert!(
        !SelectedDevicesStore::open(&dir)
            .unwrap()
            .has_selected_devices(),
        "failed setup must not persist selected devices"
    );
    // Secret file must still be untouched on disk.
    assert_eq!(
        fs::read(&secret_path).unwrap(),
        br#"{"version":2,"entries":{}}"#
    );
    let _ = WifiSecretStore::open(&dir).unwrap_err();

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn b6_s1_no_service_tightens_preexisting_wide_dir_before_writing_secrets() {
    use std::os::unix::fs::PermissionsExt;

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("wide-dir-no-svc");
    // Pre-create state_dir with overly wide 0755 permissions (and no existing private files).
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();

    // Enroll against a local mock server so credentials.json is also written into the wide dir.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = vec![0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let body = serde_json::to_string(&lp_agent_proto::EnrollResponse {
                agent_id: "agt-wide".into(),
                agent_token: "tok-wide".into(),
                ws_path: Some("/api/agent/ws".into()),
                catalog_hash: None,
            })
            .unwrap();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
        }
    });

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi_raw.add_ap(MockWifiAp::brother_td2350d(1, "11111", "SynthPassOne11"));

    let mut io = ScriptedIo::tty(&[Some("")], &[Some("SynthPassOne11")]);
    let svc = NoopServiceCtrl::new();

    run_setup_with(
        SetupOptions {
            server: Some(format!("http://{addr}")),
            code: Some("PAIR-1234".into()),
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap();
    server_task.abort();

    let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        dir_mode, 0o700,
        "state_dir must be tightened to 0700 even with --no-service"
    );
    let creds_mode = fs::metadata(dir.join("credentials.json"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(creds_mode, 0o600);
    let secrets_mode = fs::metadata(dir.join(WIFI_SECRETS_FILE))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(secrets_mode, 0o600);

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn b6_s1_overly_wide_credentials_file_fails_setup() {
    use std::os::unix::fs::PermissionsExt;

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("wide-creds");
    seed_creds(&dir);
    let creds_path = dir.join("credentials.json");
    fs::set_permissions(&creds_path, fs::Permissions::from_mode(0o644)).unwrap();

    let mut io = ScriptedIo::tty(&[], &[]);
    let svc = NoopServiceCtrl::new();
    let res = run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: true,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await;
    assert!(
        res.is_err(),
        "setup must reject overly wide credentials.json instead of silently ignoring it"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn b6_s1_rejected_secret_store_and_preread_recheck() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("preread-recheck");
    let store = WifiSecretStore::open(&dir).unwrap();
    store
        .set(
            "020000112233",
            "DIRECT-11111_TD-2350D",
            SecretPassphrase::new("SynthPassOne11"),
        )
        .unwrap();
    assert!(store.get("020000112233").unwrap().is_some());

    // Tamper file permissions after open: subsequent read MUST verify and reject.
    let secret_path = dir.join(WIFI_SECRETS_FILE);
    fs::set_permissions(&secret_path, fs::Permissions::from_mode(0o644)).unwrap();
    let read_err = store.get("020000112233").unwrap_err();
    assert!(read_err.to_string().contains("权限过宽"), "err={read_err}");

    // DeviceManager::with_wifi_state_dir attaches fail-closed rejected store rather than in-memory.
    let (mock_wifi, _hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_wifi_state_dir(Arc::new(mock_wifi), &dir);
    assert!(mgr.has_wifi_direct());
    assert!(
        mgr.wifi_pool()
            .secrets()
            .set(
                "020000112233",
                "DIRECT-11111_TD-2350D",
                SecretPassphrase::new("SynthPassTwo22"),
            )
            .is_err(),
        "rejected secret store must refuse writes instead of pretending to succeed in memory"
    );
    assert!(mgr.wifi_pool().secrets().get("020000112233").is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn s2_corrupt_selection_file_quarantines_and_rebuilds_during_setup() {
    use crate::usb::mock::MockUsbDevice;

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("corrupt-sel-setup");
    seed_creds(&dir);
    let sel_path = dir.join(crate::selection::SELECTED_DEVICES_FILE);
    fs::write(&sel_path, b"{broken-selection-json").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sel_path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let usb = MockUsbBackend::new();
    usb.attach(MockUsbDevice::brother_pt_p950nw("SN-REBUILD-1"));

    let mut io = ScriptedIo::tty(&[], &[]);
    let svc = NoopServiceCtrl::new();
    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: true,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(usb),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect("setup must quarantine corrupt selection file and rebuild cleanly");

    let quarantined: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("selected_devices.json.corrupt."))
        })
        .collect();
    assert_eq!(
        quarantined.len(),
        1,
        "expected 1 quarantined selection file"
    );
    assert_eq!(
        fs::read(&quarantined[0]).unwrap(),
        b"{broken-selection-json"
    );
    assert!(
        io.joined_output().contains("损坏"),
        "output should notify operator that corrupt selection was backed up: {}",
        io.joined_output()
    );
    let reopened = SelectedDevicesStore::open(&dir).unwrap();
    assert_eq!(reopened.entries().len(), 1);

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test]
async fn s2_wide_selection_file_fails_setup_without_quarantine() {
    use std::os::unix::fs::PermissionsExt;

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("wide-sel-setup");
    seed_creds(&dir);
    let sel_path = dir.join(crate::selection::SELECTED_DEVICES_FILE);
    fs::write(&sel_path, br#"{"version":1,"devices":[]}"#).unwrap();
    fs::set_permissions(&sel_path, fs::Permissions::from_mode(0o666)).unwrap();

    let mut io = ScriptedIo::tty(&[], &[]);
    let svc = NoopServiceCtrl::new();
    let res = run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: true,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await;
    assert!(
        res.is_err(),
        "overly wide selected_devices.json must fail setup"
    );
    assert!(
        sel_path.exists(),
        "overly wide selection file must not be quarantined or overwritten"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b8_rerun_preserves_offline_selected_device_by_default() {
    use crate::usb::mock::MockUsbDevice;

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("b8-offline-preserve");
    seed_creds(&dir);

    let offline_key = "04f9-2086-sn-OFFLINE-1".to_owned();
    SelectedDevicesStore::open(&dir)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry {
            transport: lp_agent_proto::TransportKind::Usb,
            device_key: offline_key.clone(),
            model: Some("PT-P950NW".into()),
            label: Some("OFFLINE-1".into()),

            identity: Default::default(),
        }])
        .unwrap();

    // Only a second printer is currently connected; the first selected printer is offline.
    let usb = MockUsbBackend::new();
    let online_dev = MockUsbDevice::brother_pt_p950nw("ONLINE-2");
    let online_key = online_dev.summary.device_key.clone();
    usb.attach(online_dev);

    // 1. Interactive re-run pressing Enter must keep existing selection (including offline device)
    //    and display the offline device in the list marked as offline & selected.
    let mut io_enter = ScriptedIo::tty(&[Some("")], &[]);
    let svc = NoopServiceCtrl::new();
    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(usb.clone()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io_enter,
        &svc,
    )
    .await
    .expect("Enter on re-run should keep existing selection");

    let enter_out = io_enter.joined_output();
    assert!(
        enter_out.contains("离线"),
        "re-run must list offline selected devices clearly:\n{enter_out}"
    );
    let after_enter = SelectedDevicesStore::open(&dir).unwrap();
    assert!(
        after_enter.is_selected(lp_agent_proto::TransportKind::Usb, &offline_key),
        "pressing Enter on re-run must keep the offline selected device"
    );

    // 2. Scripted `--select-all` must also preserve offline selected devices by default.
    let mut io_all = ScriptedIo::tty(&[], &[]);
    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: true,
            select: Vec::new(),
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: Arc::new(usb),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io_all,
        &svc,
    )
    .await
    .unwrap();
    let after_all = SelectedDevicesStore::open(&dir).unwrap();
    assert!(
        after_all.is_selected(lp_agent_proto::TransportKind::Usb, &offline_key),
        "--select-all must not silently drop offline selected devices"
    );
    assert!(after_all.is_selected(lp_agent_proto::TransportKind::Usb, &online_key));

    // 3. Explicit `--deselect <offline_key>` removes the offline device while keeping online device.
    let mut io_desel = ScriptedIo::tty(&[], &[]);
    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            deselect: vec![offline_key.clone()],
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
            no_service: true,
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io_desel,
        &svc,
    )
    .await
    .unwrap();
    let after_desel = SelectedDevicesStore::open(&dir).unwrap();
    assert!(!after_desel.is_selected(lp_agent_proto::TransportKind::Usb, &offline_key));
    assert!(after_desel.is_selected(lp_agent_proto::TransportKind::Usb, &online_key));

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}
