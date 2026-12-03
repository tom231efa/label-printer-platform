//! Regression tests for B9: service pause confirmation, `--stop-service`, busy-print wait,
//! `.setup-paused-service` crash recovery, signal cancellation, and explicit restore error handling.

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    logging::{set_global_logger, test_global_logger_lock},
    runtime_status::{
        RUNTIME_STATUS_FILE, RuntimeStatus, SETUP_PAUSED_MARKER_FILE, SetupPausedMarker,
        current_process_identity,
    },
    state::unix_now,
    usb::mock::{MockUsbBackend, MockUsbDevice},
    wifi::unsupported::UnsupportedWifiDirectBackend,
};
use std::fs;
use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

struct B9Io {
    tty: bool,
    lines: VecDeque<Option<String>>,
    cancelled: Arc<AtomicBool>,
    transcript: Vec<String>,
}

impl B9Io {
    fn tty(lines: &[Option<&str>]) -> Self {
        Self {
            tty: true,
            lines: lines.iter().map(|l| l.map(str::to_owned)).collect(),
            cancelled: Arc::new(AtomicBool::new(false)),
            transcript: Vec::new(),
        }
    }

    fn non_tty() -> Self {
        Self {
            tty: false,
            lines: VecDeque::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            transcript: Vec::new(),
        }
    }

    fn output(&self) -> String {
        self.transcript.join("\n")
    }
}

impl SetupIo for B9Io {
    fn is_tty(&self) -> bool {
        self.tty
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn write_line(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }

    fn write_prompt(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }

    fn read_line(&mut self) -> Result<Option<String>> {
        if self.is_cancelled() {
            bail!("已取消配置");
        }
        Ok(self.lines.pop_front().flatten())
    }

    fn read_secret(&mut self) -> Result<Option<String>> {
        if self.is_cancelled() {
            bail!("已取消配置");
        }
        Ok(None)
    }
}

struct B9ServiceCtrl {
    running: AtomicBool,
    fail_start_existing: bool,
    events: Mutex<Vec<String>>,
}

impl B9ServiceCtrl {
    fn new(running: bool) -> Self {
        Self {
            running: AtomicBool::new(running),
            fail_start_existing: false,
            events: Mutex::new(Vec::new()),
        }
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl SetupServiceController for B9ServiceCtrl {
    fn ensure_privileged(&self) -> Result<()> {
        self.events.lock().unwrap().push("ensure_privileged".into());
        Ok(())
    }

    fn is_running(&self) -> Result<bool> {
        Ok(self.running.load(Ordering::Acquire))
    }

    fn stop_if_running(&self) -> Result<bool> {
        let was = self.running.swap(false, Ordering::AcqRel);
        self.events
            .lock()
            .unwrap()
            .push(format!("stop_if_running({was})"));
        Ok(was)
    }

    fn start_existing(&self) -> Result<()> {
        self.events.lock().unwrap().push("start_existing".into());
        if self.fail_start_existing {
            bail!("模拟恢复失败");
        }
        self.running.store(true, Ordering::Release);
        Ok(())
    }

    fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
        self.events.lock().unwrap().push("install_and_start".into());
        self.running.store(true, Ordering::Release);
        Ok(())
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-b9-{tag}-{}", uuid::Uuid::new_v4()))
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:8080".into(),
            agent_id: "agt-b9".into(),
            agent_token: "tok-b9".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

fn mock_ctx() -> SetupContext {
    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("B9-SN1"));
    SetupContext {
        usb,
        bt: Arc::new(UnsupportedBtClassicBackend),
        ble: Arc::new(UnsupportedBleBackend),
        wifi: Arc::new(UnsupportedWifiDirectBackend),
        wifi_uplink_hint: None,
    }
}

#[tokio::test]
async fn b9_running_service_requires_confirmation_or_stop_service_flag() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("confirm");
    seed_creds(&dir);

    // 1. Interactive decline (default Enter / "n"): must NOT stop service and exits Ok.
    let mut io = B9Io::tty(&[Some("")]);
    let svc = B9ServiceCtrl::new(true);
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        mock_ctx(),
        &mut io,
        &svc,
    )
    .await
    .unwrap();
    assert!(io.output().contains("后台服务运行中，暂停调整？[y/N]"));
    assert!(io.output().contains("未停止服务"));
    assert_eq!(svc.events(), vec!["ensure_privileged"]);
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());

    // 2. Non-interactive without `--stop-service`: must fail fast without touching service.
    let mut non_tty = B9Io::non_tty();
    let err = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select_all: true,
            ..SetupOptions::default()
        },
        mock_ctx(),
        &mut non_tty,
        &svc,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("--stop-service"), "err={err}");
    assert_eq!(svc.events(), vec!["ensure_privileged", "ensure_privileged"]);

    // 3. Non-interactive WITH `--stop-service`: pauses, completes, starts service, clears marker.
    let _rt = crate::runtime_status::RuntimeStatusTracker::new(&dir);
    let mut non_tty_ok = B9Io::non_tty();
    let svc2 = B9ServiceCtrl::new(true);
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select_all: true,
            stop_service: true,
            ..SetupOptions::default()
        },
        mock_ctx(),
        &mut non_tty_ok,
        &svc2,
    )
    .await
    .unwrap();
    assert_eq!(
        svc2.events(),
        vec![
            "ensure_privileged",
            "stop_if_running(true)",
            "install_and_start",
        ]
    );
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b9_waits_for_active_print_before_stopping_and_recovers_stale_crash_marker() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("busy-wait");
    seed_creds(&dir);

    // Seed an active print in `runtime_status.json` owned by our live process identity.
    let me = current_process_identity().unwrap();
    let busy = RuntimeStatus {
        pid: me.pid,
        start_time: Some(me.start_time),
        boot_id: me.boot_id.clone(),
        active_writes: 1,
        updated_at: unix_now(),
    };
    fs::write(
        dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&busy).unwrap(),
    )
    .unwrap();

    // Clear active print after 180 ms in background.
    let dir_bg = dir.clone();
    let me_bg = me.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(180)).await;
        let idle = RuntimeStatus {
            pid: me_bg.pid,
            start_time: Some(me_bg.start_time),
            boot_id: me_bg.boot_id,
            active_writes: 0,
            updated_at: unix_now(),
        };
        let _ = fs::write(
            dir_bg.join(RUNTIME_STATUS_FILE),
            serde_json::to_vec(&idle).unwrap(),
        );
    });

    let mut io = B9Io::tty(&[Some("y"), Some("1")]);
    let svc = B9ServiceCtrl::new(true);
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        mock_ctx(),
        &mut io,
        &svc,
    )
    .await
    .unwrap();
    assert!(
        io.output().contains("正在打印，请稍候"),
        "out={}",
        io.output()
    );
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());

    // Simulate hard crash (dead PID) leaving `.setup-paused-service` while service is stopped:
    // next invocation must automatically restart the service and remove the marker.
    let stale_marker = SetupPausedMarker {
        pid: 999_999_999,
        start_time: Some(1),
        boot_id: None,
        paused_at: unix_now() - 30,
    };
    fs::write(
        dir.join(SETUP_PAUSED_MARKER_FILE),
        serde_json::to_vec(&stale_marker).unwrap(),
    )
    .unwrap();
    let svc_recover = B9ServiceCtrl::new(false);
    let mut io2 = B9Io::tty(&[Some("")]); // decline pausing after auto-recovery restarted it
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        mock_ctx(),
        &mut io2,
        &svc_recover,
    )
    .await
    .unwrap();
    assert_eq!(
        svc_recover.events(),
        vec!["ensure_privileged", "start_existing"]
    );
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b9_signal_abort_surfaces_restore_failure_and_keeps_recovery_marker() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("restore-err");
    seed_creds(&dir);
    let _rt = crate::runtime_status::RuntimeStatusTracker::new(&dir);

    let mut io = B9Io::tty(&[Some("y")]);
    // After confirming pause, next prompt hits EOF/cancel; service restore also fails.
    let mut svc = B9ServiceCtrl::new(true);
    svc.fail_start_existing = true;

    let err = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            ..SetupOptions::default()
        },
        mock_ctx(),
        &mut io,
        &svc,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("恢复后台服务失败"),
        "restore failure must be returned as explicit error, got: {err}"
    );
    assert!(
        dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "marker must remain on disk when restore fails so next run can retry recovery"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b9_signal_cancels_busy_wait_immediately_without_stopping_service() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("sig-cancel");
    seed_creds(&dir);

    let me = current_process_identity().unwrap();
    let busy = RuntimeStatus {
        pid: me.pid,
        start_time: Some(me.start_time),
        boot_id: me.boot_id,
        active_writes: 1,
        updated_at: unix_now(),
    };
    fs::write(
        dir.join(RUNTIME_STATUS_FILE),
        serde_json::to_vec(&busy).unwrap(),
    )
    .unwrap();

    let mut io = B9Io::tty(&[Some("y")]);
    let cancel_flag = io.cancelled.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        cancel_flag.store(true, Ordering::Release);
    });
    let svc = B9ServiceCtrl::new(true);

    let err = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        run_setup_with(
            SetupOptions {
                state_dir: dir.clone(),
                allow_insecure_lan: true,
                ..SetupOptions::default()
            },
            mock_ctx(),
            &mut io,
            &svc,
        ),
    )
    .await
    .expect("cancel signal must interrupt busy-print wait promptly")
    .unwrap_err();
    assert!(err.to_string().contains("已取消"), "err={err}");
    assert_eq!(
        svc.events(),
        vec!["ensure_privileged"],
        "service must NOT be stopped when cancelled while waiting for active print"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}
