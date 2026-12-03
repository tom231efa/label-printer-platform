//! Unit & end-to-end tests for G1 interactive/scripted CLI setup (`lp-agent setup`).

use super::*;
use crate::{
    ble::mock::{MockBleBackend, MockBleDevice},
    bt::mock::{MockBtClassicBackend, MockBtDevice},
    cli::{Command, parse_args, parse_args_with_default_setup},
    logging::{read_recent_logs, set_global_logger, test_global_logger_lock},
    selection::SelectedDeviceEntry,
    usb::mock::{MockUsbBackend, MockUsbDevice},
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::WifiSecretStore,
    },
};
use lp_agent_proto::{EnrollResponse, TransportKind};
use std::{collections::VecDeque, path::Path, sync::Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

struct FakeSetupIo {
    tty: bool,
    lines: VecDeque<Option<String>>,
    secrets: VecDeque<Option<String>>,
    transcript: Vec<String>,
    read_line_calls: usize,
    read_secret_calls: usize,
}

impl FakeSetupIo {
    fn tty(lines: &[&str], secrets: &[&str]) -> Self {
        Self {
            tty: true,
            lines: lines.iter().map(|s| Some((*s).to_owned())).collect(),
            secrets: secrets.iter().map(|s| Some((*s).to_owned())).collect(),
            transcript: Vec::new(),
            read_line_calls: 0,
            read_secret_calls: 0,
        }
    }

    fn non_tty() -> Self {
        Self {
            tty: false,
            lines: VecDeque::new(),
            secrets: VecDeque::new(),
            transcript: Vec::new(),
            read_line_calls: 0,
            read_secret_calls: 0,
        }
    }

    fn joined_output(&self) -> String {
        self.transcript.join("\n")
    }
}

impl SetupIo for FakeSetupIo {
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
        self.read_line_calls += 1;
        Ok(self.lines.pop_front().flatten())
    }

    fn read_secret(&mut self) -> Result<Option<String>> {
        self.read_secret_calls += 1;
        Ok(self.secrets.pop_front().flatten())
    }
}

struct FakeServiceCtrl {
    privileged: bool,
    initially_running: bool,
    events: Mutex<Vec<String>>,
}

impl FakeServiceCtrl {
    fn new(initially_running: bool) -> Self {
        Self {
            privileged: true,
            initially_running,
            events: Mutex::new(Vec::new()),
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl SetupServiceController for FakeServiceCtrl {
    fn ensure_privileged(&self) -> Result<()> {
        if self.privileged {
            self.events.lock().unwrap().push("ensure_privileged".into());
            Ok(())
        } else {
            bail!("请使用管理员权限运行")
        }
    }

    fn is_running(&self) -> Result<bool> {
        Ok(self.initially_running)
    }

    fn stop_if_running(&self) -> Result<bool> {
        self.events
            .lock()
            .unwrap()
            .push(format!("stop_if_running({})", self.initially_running));
        Ok(self.initially_running)
    }

    fn start_existing(&self) -> Result<()> {
        self.events.lock().unwrap().push("start_existing".into());
        Ok(())
    }

    fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
        self.events.lock().unwrap().push("install_and_start".into());
        Ok(())
    }
}

async fn spawn_mock_enroll_server(
    expected_code: &'static str,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let body_str = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let code_ok = serde_json::from_str::<serde_json::Value>(body_str)
                .ok()
                .and_then(|v| {
                    v.get("pair_code")
                        .and_then(|c| c.as_str())
                        .map(str::to_owned)
                })
                .is_some_and(|c| c == expected_code);
            let (status, json_body) = if code_ok {
                let resp = EnrollResponse {
                    agent_id: "agt-setup-test".into(),
                    agent_token: "tok-setup-test".into(),
                    ws_path: Some("/api/agent/ws".into()),
                    catalog_hash: None,
                };
                ("200 OK", serde_json::to_string(&resp).unwrap())
            } else {
                ("401 Unauthorized", r#"{"error":"配对码无效"}"#.to_owned())
            };
            let http = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
                json_body.len()
            );
            let _ = stream.write_all(http.as_bytes()).await;
        }
    });
    (format!("http://{addr}"), handle)
}

fn temp_state_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-setup-{tag}-{}", uuid::Uuid::new_v4()))
}

fn seed_credentials(state_dir: &Path, server_url: &str) {
    let store = StateStore::new(state_dir);
    store
        .save_credentials(&StoredCredentials {
            server_url: server_url.to_owned(),
            agent_id: "agt-existing".into(),
            agent_token: "tok-existing".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

#[test]
fn setup_cli_parsing_and_selection_parser() {
    // Bare `lp-agent` enters Setup when unconfigured and Help when configured.
    assert!(matches!(
        parse_args_with_default_setup([] as [&str; 0], false).unwrap(),
        Command::Setup { .. }
    ));
    assert_eq!(
        parse_args_with_default_setup([] as [&str; 0], true).unwrap(),
        Command::Help
    );

    assert!(matches!(
        parse_args(["setup", "--select-all", "--no-service"]).unwrap(),
        Command::Setup {
            select_all: true,
            no_service: true,
            ..
        }
    ));
    assert!(parse_args(["setup", "--select-all", "--select", "k1"]).is_err());

    // Interactive selection syntax: single default Enter, multi, range, all, 0, invalid.
    assert_eq!(parse_selection_input("", 1, true), Ok(vec![0]));
    assert_eq!(parse_selection_input("", 3, false), Err(()));
    assert_eq!(parse_selection_input("0", 1, true), Ok(vec![]));
    assert_eq!(parse_selection_input("all", 3, false), Ok(vec![0, 1, 2]));
    assert_eq!(parse_selection_input("全部", 2, false), Ok(vec![0, 1]));
    assert_eq!(parse_selection_input("1, 3，1", 4, false), Ok(vec![0, 2]));
    assert_eq!(parse_selection_input("2-4", 4, false), Ok(vec![1, 2, 3]));
    assert_eq!(parse_selection_input("5", 4, false), Err(()));
    assert_eq!(parse_selection_input("abc", 4, false), Err(()));
}

#[tokio::test]
async fn g1_full_interactive_setup_covers_pairing_grouping_multiselect_and_secret_redaction() {
    let _log_lock = test_global_logger_lock().lock().await;
    let pair_code = "PAIR-SECRET-9988";
    let wifi_pass = "WifiSecretPass88";
    let (server_url, server_handle) = spawn_mock_enroll_server(pair_code).await;
    let dir = temp_state_dir("full");

    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("SN001"));

    let bt = Arc::new(MockBtClassicBackend::new());
    let mut bt_dev = MockBtDevice::epson_lw_c410(0x11);
    bt_dev.push_read(crate::bt::mock::epson_ascii_bdc_st_frame(
        0x00, 0x00, 0x03, 0x00,
    ));
    bt.attach(bt_dev);

    let ble = Arc::new(MockBleBackend::new());
    let mut ble_dev = MockBleDevice::epson_lw_c630(1);
    ble_dev.push_reply(crate::ble::mock::epson_ble_bdc_st2_36b(
        0x00, 0x00, 0x00, 0x05, 0x00, 0,
    ));
    ble.attach(ble_dev);

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    wifi_raw.add_ap(MockWifiAp::brother_vc500w(1, "1111"));
    wifi_raw.add_ap(MockWifiAp::brother_ql810w(2, "22222"));
    wifi_raw.add_ap(MockWifiAp::brother_td2350d(3, "33333", wifi_pass));
    let wifi_td_key = MockWifiAp::brother_td2350d(3, "33333", wifi_pass)
        .bssid
        .unwrap()
        .replace(':', "")
        .to_ascii_lowercase();

    // Plain lines: server URL, invalid selection "99", then valid multi-select "1,2,4,6".
    // Secrets: pair code, empty (default password for QL-810W), too-short "short", then valid wifi password.
    let mut io = FakeSetupIo::tty(
        &[&server_url, "99", "1,2,4,6"],
        &[pair_code, "", "short", wifi_pass],
    );
    let svc = FakeServiceCtrl::new(false);

    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: false,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb,
            bt,
            ble,
            wifi: Arc::new(wifi_raw),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap();

    let out = io.joined_output();
    println!("=== SETUP_SAMPLE_OUTPUT ===\n{out}\n=== END_SETUP_SAMPLE_OUTPUT ===");
    assert!(out.contains("配对成功"), "output:\n{out}");
    assert!(out.contains("发现设备："), "output:\n{out}");
    assert!(out.contains("未识别机型："), "output:\n{out}");
    assert!(out.contains("输入无效，请重试"), "output:\n{out}");
    assert!(out.contains("密码需为 8 至 63 位"), "output:\n{out}");
    assert!(
        out.contains("配置完成，已选 4 台，服务已启动"),
        "output:\n{out}"
    );

    // Secrets MUST NEVER appear in screen output or log files.
    assert!(!out.contains(pair_code), "pair code leaked to stdout");
    assert!(!out.contains(wifi_pass), "wifi password leaked to stdout");
    let logs = read_recent_logs(&dir, 200).unwrap().unwrap_or_default();
    assert!(!logs.contains(pair_code), "pair code leaked to logs");
    assert!(!logs.contains(wifi_pass), "wifi password leaked to logs");
    assert_eq!(io.read_secret_calls, 4);

    // Selection persisted and Wi-Fi Direct password stored locally.
    let sel_store = SelectedDevicesStore::open(&dir).unwrap();
    assert_eq!(sel_store.entries().len(), 4);
    let secrets = WifiSecretStore::open(&dir).unwrap();
    let stored = secrets
        .get(&wifi_td_key)
        .unwrap()
        .expect("saved wifi password");
    assert_eq!(stored.passphrase.as_str(), wifi_pass);

    assert_eq!(svc.events(), vec!["ensure_privileged", "install_and_start"]);

    server_handle.abort();
    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn g1_single_device_defaults_to_selected_on_enter() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_state_dir("single");
    seed_credentials(&dir, "http://127.0.0.1:8080");

    let usb = Arc::new(MockUsbBackend::new());
    let dev = MockUsbDevice::brother_pt_p950nw("ONLY1");
    let key = dev.summary.device_key.clone();
    usb.attach(dev);

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_single_wifi_uplink_only();
    let mut io = FakeSetupIo::tty(&[""], &[]);
    let svc = FakeServiceCtrl::new(false);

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
            usb,
            bt: Arc::new(crate::bt::unsupported::UnsupportedBtClassicBackend),
            ble: Arc::new(crate::ble::unsupported::UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw.clone()),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap();

    let out = io.joined_output();
    assert!(
        out.contains("无线直连：仅无线上网，已关闭"),
        "output:\n{out}"
    );
    assert!(out.contains("回车选中，输入 0 不选："), "output:\n{out}");
    assert!(out.contains("配置完成，已选 1 台设备"), "output:\n{out}");
    assert!(!wifi_raw.nic_snapshot("wlan0").unwrap().touched_by_agent);

    let sel = SelectedDevicesStore::open(&dir).unwrap();
    assert!(sel.is_selected(TransportKind::Usb, &key));
    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn g1_non_tty_does_not_hang_and_script_flags_work() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_state_dir("nontty");
    seed_credentials(&dir, "http://127.0.0.1:8080");

    let usb = Arc::new(MockUsbBackend::new());
    let d1 = MockUsbDevice::brother_pt_p950nw("SCR1");
    let k1 = d1.summary.device_key.clone();
    let d2 = MockUsbDevice::brother_pt_p950nw("SCR2");
    usb.attach(d1);
    usb.attach(d2);

    let (wifi_raw, wifi_hint) = MockWifiDirectBackend::with_unknown_uplink_and_secondary(1);
    wifi_raw.add_ap(MockWifiAp::brother_vc500w(1, "1111"));

    // 1. Non-TTY with no flags: never blocks, reports 0 devices, prints hint, starts service.
    let mut io = FakeSetupIo::non_tty();
    let svc = FakeServiceCtrl::new(false);
    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: false,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: usb.clone(),
            bt: Arc::new(crate::bt::unsupported::UnsupportedBtClassicBackend),
            ble: Arc::new(crate::ble::unsupported::UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw.clone()),
            wifi_uplink_hint: Some(wifi_hint.clone()),
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap();

    let out = io.joined_output();
    assert_eq!(io.read_line_calls, 0);
    assert_eq!(io.read_secret_calls, 0);
    assert!(out.contains("无线直连：无法确认联网方式"), "output:\n{out}");
    assert!(out.contains("请运行 lp-agent setup"), "output:\n{out}");
    assert!(
        out.contains("配置完成，未选设备，服务已启动"),
        "output:\n{out}"
    );
    assert!(
        !SelectedDevicesStore::open(&dir)
            .unwrap()
            .has_selected_devices()
    );

    // 2. Non-TTY with `--select <key>` selects exact target device.
    let mut io2 = FakeSetupIo::non_tty();
    run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: vec![k1.clone()],
            no_service: true,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb: usb.clone(),
            bt: Arc::new(crate::bt::unsupported::UnsupportedBtClassicBackend),
            ble: Arc::new(crate::ble::unsupported::UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw.clone()),
            wifi_uplink_hint: Some(wifi_hint.clone()),
        },
        &mut io2,
        &svc,
    )
    .await
    .unwrap();
    let sel = SelectedDevicesStore::open(&dir).unwrap();
    assert_eq!(sel.entries().len(), 1);
    assert!(sel.is_selected(TransportKind::Usb, &k1));

    // 3. Non-TTY with `--select-all` selects both USB devices (Wi-Fi Direct still gated off).
    let mut io3 = FakeSetupIo::non_tty();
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
            usb,
            bt: Arc::new(crate::bt::unsupported::UnsupportedBtClassicBackend),
            ble: Arc::new(crate::ble::unsupported::UnsupportedBleBackend),
            wifi: Arc::new(wifi_raw),
            wifi_uplink_hint: Some(wifi_hint),
        },
        &mut io3,
        &svc,
    )
    .await
    .unwrap();
    assert_eq!(SelectedDevicesStore::open(&dir).unwrap().entries().len(), 2);

    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn g1_rerun_pauses_running_service_and_restores_on_cancel() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_state_dir("rerun");
    seed_credentials(&dir, "http://127.0.0.1:8080");

    let usb = Arc::new(MockUsbBackend::new());
    let d1 = MockUsbDevice::brother_pt_p950nw("RR1");
    let k1 = d1.summary.device_key.clone();
    let d2 = MockUsbDevice::brother_pt_p950nw("RR2");
    usb.attach(d1);
    usb.attach(d2);

    SelectedDevicesStore::open(&dir)
        .unwrap()
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: k1.clone(),
            model: Some("PT-P950NW".into()),
            label: Some("RR1".into()),

            identity: Default::default(),
        }])
        .unwrap();

    // User confirms pausing running service ("y"), then cancels at device prompt (EOF):
    // running service MUST be restored and prior selection kept!
    let _rt = crate::runtime_status::RuntimeStatusTracker::new(&dir);
    let mut io = FakeSetupIo::tty(&["y"], &[]);
    let svc = FakeServiceCtrl::new(true);
    let err = run_setup_with(
        SetupOptions {
            server: None,
            code: None,
            state_dir: dir.clone(),
            ca_cert: None,
            allow_insecure_lan: true,
            select_all: false,
            select: Vec::new(),
            no_service: false,
            deselect: Vec::new(),
            replace_selection: false,
            add_wifi_ssid: None,
            add_wifi_model: None,
            stop_service: false,
        },
        SetupContext {
            usb,
            bt: Arc::new(crate::bt::unsupported::UnsupportedBtClassicBackend),
            ble: Arc::new(crate::ble::unsupported::UnsupportedBleBackend),
            wifi: Arc::new(crate::wifi::unsupported::UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .unwrap_err();

    assert!(err.to_string().contains("已取消"));
    let out = io.joined_output();
    assert!(out.contains("已连接平台，调整上报设备"), "output:\n{out}");
    assert!(out.contains("（已选）"), "output:\n{out}");
    assert_eq!(
        svc.events(),
        vec![
            "ensure_privileged",
            "stop_if_running(true)",
            "start_existing"
        ]
    );
    assert!(
        SelectedDevicesStore::open(&dir)
            .unwrap()
            .is_selected(TransportKind::Usb, &k1)
    );

    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir);
}
