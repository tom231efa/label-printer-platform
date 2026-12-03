//! Round 3 regression tests for Blocker 8 (host-level setup mutex & actual service state dir)
//! and Should-fix #2 (live draining/active-write markers never expire at 600s).

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    logging::{set_global_logger, test_global_logger_lock},
    runtime_status::{
        RUNTIME_STATUS_FILE, RuntimeStatus, SETUP_DRAINING_MARKER_FILE, SETUP_PAUSED_MARKER_FILE,
        SetupDrainGuard, SetupProcessLock, current_process_identity, is_setup_draining,
        write_paused_marker,
    },
    service::{ServiceRunState, parse_state_dir_from_service_cmdline},
    state::{StateStore, StoredCredentials, unix_now},
    usb::mock::{MockUsbBackend, MockUsbDevice},
    wifi::unsupported::UnsupportedWifiDirectBackend,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

struct DummyIo {
    out: String,
}

impl SetupIo for DummyIo {
    fn is_tty(&self) -> bool {
        false
    }
    fn write_line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }
    fn write_prompt(&mut self, prompt: &str) {
        self.out.push_str(prompt);
    }
    fn read_line(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
    fn read_secret(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
}

struct CrossDirServiceCtrl {
    service_dir: PathBuf,
    running: AtomicBool,
    stop_calls: AtomicUsize,
    start_calls: AtomicUsize,
    saw_draining_on_stop: AtomicBool,
    saw_paused_marker_on_stop: AtomicBool,
}

impl CrossDirServiceCtrl {
    fn new(service_dir: PathBuf, initially_running: bool) -> Self {
        Self {
            service_dir,
            running: AtomicBool::new(initially_running),
            stop_calls: AtomicUsize::new(0),
            start_calls: AtomicUsize::new(0),
            saw_draining_on_stop: AtomicBool::new(false),
            saw_paused_marker_on_stop: AtomicBool::new(false),
        }
    }
}

impl SetupServiceController for CrossDirServiceCtrl {
    fn ensure_privileged(&self) -> Result<()> {
        Ok(())
    }

    fn is_running(&self) -> Result<bool> {
        Ok(self.running.load(Ordering::Acquire))
    }

    fn service_state(&self) -> Result<ServiceRunState> {
        Ok(if self.running.load(Ordering::Acquire) {
            ServiceRunState::Running
        } else {
            ServiceRunState::Stopped
        })
    }

    fn stop_if_running(&self) -> Result<bool> {
        self.stop_calls.fetch_add(1, Ordering::AcqRel);
        if is_setup_draining(&self.service_dir) {
            self.saw_draining_on_stop.store(true, Ordering::Release);
        }
        if self.service_dir.join(SETUP_PAUSED_MARKER_FILE).exists() {
            self.saw_paused_marker_on_stop
                .store(true, Ordering::Release);
        }
        Ok(self.running.swap(false, Ordering::AcqRel))
    }

    fn start_existing(&self) -> Result<()> {
        self.start_calls.fetch_add(1, Ordering::AcqRel);
        self.running.store(true, Ordering::Release);
        Ok(())
    }

    fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
        self.running.store(true, Ordering::Release);
        Ok(())
    }

    fn service_state_dir(&self) -> Option<PathBuf> {
        Some(self.service_dir.clone())
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lp-agent-r3-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18080".into(),
            agent_id: "agt-r3".into(),
            agent_token: "tok-r3".into(),
            ws_path: Some("/api/agent/ws".into()),
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

#[tokio::test]
async fn r3_host_mutex_blocks_no_service_in_different_state_dir() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    let dir_a = temp_dir("host-lock-a");
    let dir_b = temp_dir("host-lock-b");
    seed_creds(&dir_a);
    seed_creds(&dir_b);

    // Dir A holds the official setup lock, draining marker, and pause marker.
    let lock_a = SetupProcessLock::try_acquire(&dir_a)
        .unwrap()
        .expect("dir_a acquires host + dir lock");
    let drain_a = SetupDrainGuard::enter(&dir_a, &lock_a).unwrap();
    write_paused_marker(&dir_a).unwrap();

    // Dir B attempts `setup --no-service --select-all`: MUST fail immediately without scanning or
    // saving a selection file, and MUST leave dir A's markers untouched.
    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("R3-HOST-1"));
    let svc = CrossDirServiceCtrl::new(dir_a.clone(), false);
    let mut io = DummyIo { out: String::new() };

    let err = run_setup_with(
        SetupOptions {
            state_dir: dir_b.clone(),
            select_all: true,
            no_service: true,
            ..Default::default()
        },
        SetupContext {
            usb,
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect_err("second setup in a different state_dir MUST be rejected by host mutex");

    assert!(err.to_string().contains("已有配置引导运行中"), "err={err}");
    assert!(
        !dir_b.join(crate::selection::SELECTED_DEVICES_FILE).exists(),
        "rejected setup must not write selected_devices.json in dir_b"
    );
    assert!(is_setup_draining(&dir_a), "dir_a draining marker intact");
    assert!(
        dir_a.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "dir_a pause marker intact"
    );

    drop(drain_a);
    drop(lock_a);
    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}

#[tokio::test]
async fn r3_no_service_coordinates_draining_and_pause_in_actual_service_dir() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    let service_dir = temp_dir("svc-dir-a");
    let user_dir = temp_dir("user-dir-b");
    seed_creds(&service_dir);
    seed_creds(&user_dir);

    // Seed an active print in `service_dir` with a >600s old timestamp owned by our live process!
    // Setup targeting `user_dir` (--no-service) MUST see it in `service_dir`, write
    // `service_dir/.setup-draining`, and wait until the active print completes before stopping.
    let me = current_process_identity().unwrap();
    let initial_status = RuntimeStatus {
        pid: me.pid,
        start_time: Some(me.start_time),
        boot_id: me.boot_id.clone(),
        active_writes: 1,
        updated_at: unix_now() - 605,
    };
    fs::write(
        service_dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&initial_status).unwrap(),
    )
    .unwrap();

    let svc = CrossDirServiceCtrl::new(service_dir.clone(), true);
    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("R3-XDIR-1"));

    let saw_draining_while_busy = Arc::new(AtomicBool::new(false));
    let saw_flag = saw_draining_while_busy.clone();
    let svc_dir_bg = service_dir.clone();
    let bg = tokio::spawn(async move {
        for _ in 0..40 {
            if is_setup_draining(&svc_dir_bg) {
                saw_flag.store(true, Ordering::Release);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        // Finish the long-running active write in `service_dir`.
        let done_status = RuntimeStatus {
            pid: me.pid,
            start_time: Some(me.start_time),
            boot_id: me.boot_id,
            active_writes: 0,
            updated_at: unix_now(),
        };
        fs::write(
            svc_dir_bg.join(RUNTIME_STATUS_FILE),
            serde_json::to_vec(&done_status).unwrap(),
        )
        .unwrap();
    });

    let mut io = DummyIo { out: String::new() };
    run_setup_with(
        SetupOptions {
            state_dir: user_dir.clone(),
            select_all: true,
            stop_service: true,
            no_service: true,
            ..Default::default()
        },
        SetupContext {
            usb,
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect("cross-dir --no-service setup must drain service_dir, pause, commit user_dir, restore");

    bg.await.unwrap();
    assert!(
        saw_draining_while_busy.load(Ordering::Acquire),
        "setup must write .setup-draining into actual service_dir while waiting"
    );
    assert!(
        io.out.contains("正在打印，请稍候"),
        "setup must wait on live >600s active print in service_dir, out={}",
        io.out
    );
    assert!(svc.saw_draining_on_stop.load(Ordering::Acquire));
    assert!(svc.saw_paused_marker_on_stop.load(Ordering::Acquire));
    assert_eq!(svc.stop_calls.load(Ordering::Acquire), 1);
    assert_eq!(svc.start_calls.load(Ordering::Acquire), 1);
    assert!(
        !service_dir.join(SETUP_DRAINING_MARKER_FILE).exists(),
        "draining marker in service_dir must be cleaned up"
    );
    assert!(
        !service_dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "pause marker in service_dir must be cleared after restore"
    );
    assert!(
        !user_dir.join(SETUP_DRAINING_MARKER_FILE).exists()
            && !user_dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "markers must not leak into user_dir"
    );
    assert_eq!(
        SelectedDevicesStore::open_or_empty(&user_dir)
            .entries()
            .len(),
        1
    );

    let _ = fs::remove_dir_all(&service_dir);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn r3_parse_state_dir_from_service_cmdline_covers_linux_and_windows_formats() {
    assert_eq!(
        parse_state_dir_from_service_cmdline(
            "ExecStart=/usr/local/bin/lp-agent run --state-dir /var/lib/lp-agent"
        ),
        Some(PathBuf::from("/var/lib/lp-agent"))
    );
    assert_eq!(
        parse_state_dir_from_service_cmdline(
            "{ path=/usr/local/bin/lp-agent ; argv[]=/usr/local/bin/lp-agent run --state-dir /srv/custom-agent ; ignore_errors=no }"
        ),
        Some(PathBuf::from("/srv/custom-agent"))
    );
    assert_eq!(
        parse_state_dir_from_service_cmdline(
            "\"C:\\Program Files\\LabelPrinterAgent\\lp-agent.exe\" run --service --state-dir \"C:\\ProgramData\\lp-agent\""
        ),
        Some(PathBuf::from("C:\\ProgramData\\lp-agent"))
    );
    assert_eq!(
        parse_state_dir_from_service_cmdline(
            "/usr/local/bin/lp-agent run --state-dir=\"/var/lib/my lp agent\""
        ),
        Some(PathBuf::from("/var/lib/my lp agent"))
    );
    assert_eq!(
        parse_state_dir_from_service_cmdline("/usr/local/bin/lp-agent run"),
        None
    );
}

#[test]
fn r3_setup_completion_summary_stays_within_20_chars_for_three_digit_counts() {
    for count in [0usize, 1, 9, 10, 99, 100, 999] {
        for no_service in [false, true] {
            let msg = format_setup_completion_summary(count, no_service);
            assert!(
                msg.chars().count() <= 20,
                "completion summary exceeded 20 chars (count={count}, no_service={no_service}): {msg} ({})",
                msg.chars().count()
            );
        }
    }
}

#[tokio::test]
async fn r4_missing_corrupt_or_stale_runtime_status_refuses_to_stop_running_service() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    let cases: [(&str, Option<Vec<u8>>); 3] = [
        ("missing", None),
        ("corrupt", Some(b"{not-json".to_vec())),
        (
            "dead-idle",
            Some(
                serde_json::to_vec(&RuntimeStatus {
                    pid: 999_999_999,
                    start_time: Some(12345),
                    boot_id: None,
                    active_writes: 0,
                    updated_at: unix_now(),
                })
                .unwrap(),
            ),
        ),
    ];

    for (tag, payload) in cases {
        let service_dir = temp_dir(&format!("r4-drain-{tag}"));
        seed_creds(&service_dir);
        if let Some(bytes) = payload {
            fs::write(service_dir.join(RUNTIME_STATUS_FILE), bytes).unwrap();
        }
        let svc = CrossDirServiceCtrl::new(service_dir.clone(), true);
        let usb = Arc::new(MockUsbBackend::new());
        usb.attach(MockUsbDevice::brother_pt_p950nw("R4-DRAIN-1"));
        let mut io = DummyIo { out: String::new() };

        let err = run_setup_with(
            SetupOptions {
                state_dir: service_dir.clone(),
                select_all: true,
                stop_service: true,
                no_service: true,
                ..Default::default()
            },
            SetupContext {
                usb,
                bt: Arc::new(UnsupportedBtClassicBackend),
                ble: Arc::new(UnsupportedBleBackend),
                wifi: Arc::new(UnsupportedWifiDirectBackend),
                wifi_uplink_hint: None,
            },
            &mut io,
            &svc,
        )
        .await
        .expect_err(&format!(
            "case={tag}: missing/corrupt/stale runtime_status must refuse stopping service"
        ));

        let msg = err.to_string();
        assert!(
            msg.chars().count() <= 20,
            "case={tag}: error message must be <= 20 chars, got '{msg}' ({})",
            msg.chars().count()
        );
        assert_eq!(
            svc.stop_calls.load(Ordering::Acquire),
            0,
            "case={tag}: MUST NOT call stop_if_running when drain cannot be positively confirmed"
        );
        assert!(
            svc.running.load(Ordering::Acquire),
            "case={tag}: service must remain running"
        );
        assert!(
            !service_dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
            "case={tag}: must not write pause marker when stop was aborted"
        );
        assert!(
            !service_dir.join(SETUP_DRAINING_MARKER_FILE).exists(),
            "case={tag}: draining marker must be cleaned up on error"
        );
        let _ = fs::remove_dir_all(&service_dir);
    }
}

#[tokio::test]
async fn r4_no_service_stop_service_recovers_stale_pause_marker_and_restarts_service() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    let service_dir = temp_dir("r4-stale-nosvc");
    seed_creds(&service_dir);

    // Previous setup crashed after pausing the service, leaving a stale marker while service is Stopped.
    let stale = crate::runtime_status::SetupPausedMarker {
        pid: 999_999_999,
        start_time: Some(1),
        boot_id: None,
        paused_at: unix_now() - 60,
    };
    crate::service::private_acl::write_private_file_atomic(
        &service_dir.join(SETUP_PAUSED_MARKER_FILE),
        &serde_json::to_vec(&stale).unwrap(),
    )
    .unwrap();

    let svc = CrossDirServiceCtrl::new(service_dir.clone(), false);
    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("R4-STALE-1"));
    let mut io = DummyIo { out: String::new() };

    run_setup_with(
        SetupOptions {
            state_dir: service_dir.clone(),
            select_all: true,
            stop_service: true,
            no_service: true,
            ..Default::default()
        },
        SetupContext {
            usb,
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect("setup --no-service --stop-service must adopt stale pause and restore service");

    assert!(
        svc.running.load(Ordering::Acquire),
        "service left stopped by crashed setup MUST be restarted after --no-service finishes"
    );
    assert!(
        svc.start_calls.load(Ordering::Acquire) >= 1,
        "start_existing must have been called to recover paused service"
    );
    assert!(
        !service_dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "stale pause marker must be removed once service is restored"
    );

    let _ = fs::remove_dir_all(&service_dir);
}

#[tokio::test]
async fn r4_unresolvable_running_service_dir_refuses_to_stop_service() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    struct UnknownDirRunningSvc {
        stop_calls: AtomicUsize,
    }

    impl SetupServiceController for UnknownDirRunningSvc {
        fn ensure_privileged(&self) -> Result<()> {
            Ok(())
        }
        fn is_running(&self) -> Result<bool> {
            Ok(true)
        }
        fn stop_if_running(&self) -> Result<bool> {
            self.stop_calls.fetch_add(1, Ordering::AcqRel);
            Ok(true)
        }
        fn start_existing(&self) -> Result<()> {
            Ok(())
        }
        fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
            Ok(())
        }
        fn resolve_running_service_state_dir(&self, _fallback_dir: &Path) -> Result<PathBuf> {
            anyhow::bail!("无法确认服务目录，未停止服务")
        }
    }

    let user_dir = temp_dir("r4-unknown-svc-dir");
    seed_creds(&user_dir);
    let _rt = crate::runtime_status::RuntimeStatusTracker::new(&user_dir);
    let svc = UnknownDirRunningSvc {
        stop_calls: AtomicUsize::new(0),
    };
    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("R4-UNK-DIR"));
    let mut io = DummyIo { out: String::new() };

    let err = run_setup_with(
        SetupOptions {
            state_dir: user_dir.clone(),
            select_all: true,
            stop_service: true,
            no_service: true,
            ..Default::default()
        },
        SetupContext {
            usb,
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect_err("unresolvable running service dir must abort without stopping service");

    let msg = err.to_string();
    assert!(msg.chars().count() <= 20, "err={msg}");
    assert_eq!(svc.stop_calls.load(Ordering::Acquire), 0);

    let _ = fs::remove_dir_all(&user_dir);
}

#[tokio::test]
async fn r4_cross_transport_same_key_deselect_rejects_ambiguous_and_supports_transport_prefix() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    let dir = temp_dir("r4-deselect-ambig");
    seed_creds(&dir);
    let shared_mac = "020000112233";
    let store = SelectedDevicesStore::open(&dir).unwrap();
    store
        .replace_all(vec![
            crate::selection::SelectedDeviceEntry {
                transport: TransportKind::BtClassic,
                device_key: shared_mac.into(),
                model: Some("LW-C410".into()),
                label: Some("BT-C410".into()),
                identity: Default::default(),
            },
            crate::selection::SelectedDeviceEntry {
                transport: TransportKind::Ble,
                device_key: shared_mac.into(),
                model: Some("LW-C630".into()),
                label: Some("BLE-C630".into()),
                identity: Default::default(),
            },
        ])
        .unwrap();

    let svc = CrossDirServiceCtrl::new(dir.clone(), false);
    let mut io = DummyIo { out: String::new() };

    // 1. Bare `--deselect 020000112233` matches BOTH BtClassic and BLE -> MUST reject!
    let err = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            deselect: vec![shared_mac.into()],
            no_service: true,
            ..Default::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect_err("ambiguous cross-transport --deselect must fail");

    let msg = err.to_string();
    assert!(msg.chars().count() <= 20, "err={msg}");
    assert!(msg.contains("传输"), "err={msg}");
    let after_fail = SelectedDevicesStore::open(&dir).unwrap();
    assert!(after_fail.is_selected(TransportKind::BtClassic, shared_mac));
    assert!(after_fail.is_selected(TransportKind::Ble, shared_mac));
    assert!(after_fail.pending_cancellations().is_empty());

    // 2. Qualified `--deselect ble:020000112233` removes ONLY BLE and leaves BtClassic intact!
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            deselect: vec![format!("ble:{shared_mac}")],
            no_service: true,
            ..Default::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io,
        &svc,
    )
    .await
    .expect("transport-qualified --deselect must succeed");

    let after_ok = SelectedDevicesStore::open(&dir).unwrap();
    assert!(after_ok.is_selected(TransportKind::BtClassic, shared_mac));
    assert!(!after_ok.is_selected(TransportKind::Ble, shared_mac));
    let cancels = after_ok.pending_cancellations();
    assert_eq!(cancels.len(), 1);
    assert_eq!(cancels[0].transport, TransportKind::Ble);
    assert_eq!(cancels[0].device_key, shared_mac);

    let _ = fs::remove_dir_all(&dir);
}
