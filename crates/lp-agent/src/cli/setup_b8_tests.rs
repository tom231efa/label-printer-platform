//! Regression tests for Blocker 8: exclusive setup process lock, `--no-service` service check,
//! process-start identity on pause/runtime markers, CLI `--state-dir` recovery, setup draining
//! blocking new daemon jobs, and Windows/Linux stop confirmation.

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    cli::setup_service::ServiceRestoreGuard,
    identify::UsbDeviceSummary,
    logging::{set_global_logger, test_global_logger_lock},
    runtime_status::{SETUP_PAUSED_MARKER_FILE, is_paused_marker_stale},
    service::ServiceRunState,
    state::unix_now,
    usb::{
        BoxFuture, UsbBackend, UsbDeviceHandle, UsbHotplugEvent, UsbResult,
        mock::{MockUsbBackend, MockUsbDevice},
    },
    wifi::unsupported::UnsupportedWifiDirectBackend,
};
use std::{
    fs,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

struct CountingUsbBackend {
    inner: MockUsbBackend,
    list_calls: Arc<AtomicUsize>,
}

impl CountingUsbBackend {
    fn new(list_calls: Arc<AtomicUsize>) -> Self {
        let inner = MockUsbBackend::new();
        inner.attach(MockUsbDevice::brother_pt_p950nw("B8-SN1"));
        Self { inner, list_calls }
    }
}

impl UsbBackend for CountingUsbBackend {
    fn enumerate(&self) -> BoxFuture<'_, UsbResult<Vec<UsbDeviceSummary>>> {
        self.list_calls.fetch_add(1, Ordering::AcqRel);
        self.inner.enumerate()
    }

    fn open_exclusive<'a>(
        &'a self,
        device_key: &'a str,
    ) -> BoxFuture<'a, UsbResult<Box<dyn UsbDeviceHandle>>> {
        self.inner.open_exclusive(device_key)
    }

    fn subscribe_hotplug(&self) -> UsbResult<mpsc::UnboundedReceiver<UsbHotplugEvent>> {
        self.inner.subscribe_hotplug()
    }

    fn switch_editor_lite<'a>(
        &'a self,
        device_key: &'a str,
        timeout: Duration,
    ) -> BoxFuture<'a, UsbResult<Option<String>>> {
        self.inner.switch_editor_lite(device_key, timeout)
    }
}

struct BlockingIo {
    ready_tx: Option<std::sync::mpsc::Sender<()>>,
    release_rx: std::sync::mpsc::Receiver<Option<String>>,
    first_prompt_answered: bool,
    transcript: Vec<String>,
}

impl SetupIo for BlockingIo {
    fn is_tty(&self) -> bool {
        true
    }

    fn is_cancelled(&self) -> bool {
        false
    }

    fn write_line(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }

    fn write_prompt(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }

    fn read_line(&mut self) -> Result<Option<String>> {
        if !self.first_prompt_answered {
            self.first_prompt_answered = true;
            // Answer "y" to pause running service
            return Ok(Some("y".into()));
        }
        // Signal that first setup has paused service and reached device selection prompt
        if let Some(tx) = self.ready_tx.take() {
            let _ = tx.send(());
        }
        Ok(self.release_rx.recv().unwrap_or(None))
    }

    fn read_secret(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
}

struct NonTtyIo {
    transcript: Vec<String>,
}

impl NonTtyIo {
    fn new() -> Self {
        Self {
            transcript: Vec::new(),
        }
    }
}

impl SetupIo for NonTtyIo {
    fn is_tty(&self) -> bool {
        false
    }
    fn is_cancelled(&self) -> bool {
        false
    }
    fn write_line(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }
    fn write_prompt(&mut self, text: &str) {
        self.transcript.push(text.to_owned());
    }
    fn read_line(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
    fn read_secret(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
}

struct TrackingServiceCtrl {
    running: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<String>>>,
}

impl TrackingServiceCtrl {
    fn new(running: Arc<AtomicBool>, events: Arc<Mutex<Vec<String>>>) -> Self {
        Self { running, events }
    }
}

impl SetupServiceController for TrackingServiceCtrl {
    fn ensure_privileged(&self) -> Result<()> {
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
    std::env::temp_dir().join(format!("lp-agent-b8-{tag}-{}", uuid::Uuid::new_v4()))
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:8080".into(),
            agent_id: "agt-b8".into(),
            agent_token: "tok-b8".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

#[tokio::test]
async fn b8_concurrent_second_setup_exits_without_scanning_or_clearing_first_pause_marker() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("concurrent-setup");
    seed_creds(&dir);
    let _rt = crate::runtime_status::RuntimeStatusTracker::new(&dir);

    let running = Arc::new(AtomicBool::new(true));
    let events1 = Arc::new(Mutex::new(Vec::new()));
    let events2 = Arc::new(Mutex::new(Vec::new()));
    let usb_calls1 = Arc::new(AtomicUsize::new(0));
    let usb_calls2 = Arc::new(AtomicUsize::new(0));

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<Option<String>>();

    // Run first setup on a dedicated thread/runtime task so blocking read_line pauses mid-wizard.
    let dir1 = dir.clone();
    let running1 = running.clone();
    let events1_cl = events1.clone();
    let usb_calls1_cl = usb_calls1.clone();
    let first_handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let mut io = BlockingIo {
                ready_tx: Some(ready_tx),
                release_rx,
                first_prompt_answered: false,
                transcript: Vec::new(),
            };
            let svc = TrackingServiceCtrl::new(running1, events1_cl);
            let ctx = SetupContext {
                usb: Arc::new(CountingUsbBackend::new(usb_calls1_cl)),
                bt: Arc::new(UnsupportedBtClassicBackend),
                ble: Arc::new(UnsupportedBleBackend),
                wifi: Arc::new(UnsupportedWifiDirectBackend),
                wifi_uplink_hint: None,
            };
            run_setup_with(
                SetupOptions {
                    state_dir: dir1,
                    allow_insecure_lan: true,
                    ..SetupOptions::default()
                },
                ctx,
                &mut io,
                &svc,
            )
            .await
        })
    });

    // Wait until setup #1 has paused the service and written `.setup-paused-service`.
    ready_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("setup #1 must reach selection prompt");
    assert!(
        dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "setup #1 must hold pause marker"
    );

    // Now launch setup #2 concurrently on the same state_dir.
    let mut io2 = NonTtyIo::new();
    let svc2 = TrackingServiceCtrl::new(running.clone(), events2.clone());
    let ctx2 = SetupContext {
        usb: Arc::new(CountingUsbBackend::new(usb_calls2.clone())),
        bt: Arc::new(UnsupportedBtClassicBackend),
        ble: Arc::new(UnsupportedBleBackend),
        wifi: Arc::new(UnsupportedWifiDirectBackend),
        wifi_uplink_hint: None,
    };
    let res2 = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select_all: true,
            stop_service: true,
            ..SetupOptions::default()
        },
        ctx2,
        &mut io2,
        &svc2,
    )
    .await;

    assert!(
        res2.is_err(),
        "concurrent second setup must fail fast without proceeding"
    );
    assert_eq!(
        usb_calls2.load(Ordering::Acquire),
        0,
        "second setup must NOT scan USB devices"
    );
    assert!(
        events2.lock().unwrap().is_empty(),
        "second setup must NOT touch background service, got {:?}",
        events2.lock().unwrap()
    );
    assert!(
        dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "second setup must NOT clear first setup's pause marker"
    );
    assert!(
        !running.load(Ordering::Acquire),
        "second setup must NOT prematurely restart background service"
    );

    // Let setup #1 finish cleanly.
    let _ = release_tx.send(Some("1".into()));
    first_handle.join().unwrap().unwrap();
    assert!(running.load(Ordering::Acquire));
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b8_no_service_still_requires_pause_confirmation_when_service_running() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("no-service-running");
    seed_creds(&dir);

    let running = Arc::new(AtomicBool::new(true));
    let events = Arc::new(Mutex::new(Vec::new()));
    let usb_calls = Arc::new(AtomicUsize::new(0));
    let mut io = NonTtyIo::new();
    let svc = TrackingServiceCtrl::new(running.clone(), events.clone());
    let ctx = SetupContext {
        usb: Arc::new(CountingUsbBackend::new(usb_calls.clone())),
        bt: Arc::new(UnsupportedBtClassicBackend),
        ble: Arc::new(UnsupportedBleBackend),
        wifi: Arc::new(UnsupportedWifiDirectBackend),
        wifi_uplink_hint: None,
    };

    let err = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select_all: true,
            no_service: true,
            stop_service: false,
            ..SetupOptions::default()
        },
        ctx,
        &mut io,
        &svc,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("--stop-service"),
        "--no-service must require pause confirmation when service is running, got: {err}"
    );
    assert_eq!(
        usb_calls.load(Ordering::Acquire),
        0,
        "--no-service must NOT scan while running service is unpaused"
    );

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b8_reused_pid_with_earlier_start_time_is_treated_as_stale_pause_marker() {
    let dir = temp_dir("pid-reuse");
    fs::create_dir_all(&dir).unwrap();
    // Write a pause marker with THIS live process's PID, but an earlier start_time (simulating
    // OS PID reuse after the crashed setup exited).
    let reused = serde_json::json!({
        "pid": std::process::id(),
        "start_time": 1u64,
        "paused_at": unix_now() - 30
    });
    fs::write(
        dir.join(SETUP_PAUSED_MARKER_FILE),
        serde_json::to_vec(&reused).unwrap(),
    )
    .unwrap();
    assert!(
        is_paused_marker_stale(&dir),
        "marker with reused PID and mismatched start_time must be treated as stale"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b8_cli_recovery_state_dir_uses_explicit_state_dir_for_commands() {
    use crate::cli::{Command, WifiDiagCommand, recovery_state_dir_for_command};

    let custom = PathBuf::from("/tmp/custom-lp-agent-state");
    assert_eq!(
        recovery_state_dir_for_command(&Command::Run {
            state_dir: custom.clone(),
            ep0_recipient: lp_agent_proto::EpsonEp0Recipient::Interface,
            service: false,
            concurrency: Default::default(),
            #[cfg(feature = "mock-wifi-cli")]
            mock_wifi_fixture: None,
        }),
        Some(custom.clone())
    );
    assert_eq!(
        recovery_state_dir_for_command(&Command::Logs {
            state_dir: Some(custom.clone()),
            lines: 50,
        }),
        Some(custom.clone())
    );
    assert_eq!(
        recovery_state_dir_for_command(&Command::WifiDiag(WifiDiagCommand::Recover {
            state_dir: custom.clone(),
            json: false,
        })),
        Some(custom.clone())
    );
    assert_eq!(
        recovery_state_dir_for_command(&Command::Uninstall {
            state_dir: custom,
            from_service: false,
        }),
        None
    );
}

#[tokio::test]
async fn b8_setup_draining_blocks_daemon_from_accepting_new_print_jobs() {
    use lp_agent_proto::{
        BrotherNotifyMode, BrotherUsbPlan, ByteRange, ErrorCode, JobDispatch, JobOutcome,
        TransportPlan,
    };
    use sha2::{Digest, Sha256};

    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("drain-blocks-jobs");
    let usb = Arc::new(MockUsbBackend::new());
    let dev = MockUsbDevice::brother_pt_p950nw("B8-DRAIN-1");
    let dev_key = dev.summary.device_key.clone();
    usb.attach(dev);

    let sel = SelectedDevicesStore::in_memory(vec![crate::selection::SelectedDeviceEntry {
        transport: TransportKind::Usb,
        device_key: dev_key.clone(),
        model: Some("PT-P950NW".into()),
        label: Some("PT-P950NW".into()),
        identity: Default::default(),
    }]);
    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_selection_store(Arc::new(sel))
    .with_runtime_status_dir(&dir);

    let lock = runtime_status::SetupProcessLock::try_acquire(&dir)
        .unwrap()
        .unwrap();
    let drain_guard = runtime_status::SetupDrainGuard::enter(&dir, &lock).unwrap();
    assert!(mgr.is_setup_draining());

    let payload = b"synthetic-label-bytes".to_vec();
    let sha: String = Sha256::digest(&payload)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dispatch = JobDispatch {
        job_id: "job-b8-drain-reject".into(),
        device_key: dev_key,
        transport: TransportKind::Usb,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/api/agent/jobs/job-b8-drain-reject/payload".into(),
        payload_ticket: "ticket-b8".into(),
        payload_sha256: sha,
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            chunk_size: 4096,
            invalidate_bytes: 0,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };

    let res = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(res.outcome, JobOutcome::PreStartFailed);
    assert!(res.busy, "draining rejection must set busy=true");
    assert_eq!(res.error_code, Some(ErrorCode::AgentBusy));

    drop(drain_guard);
    assert!(!mgr.is_setup_draining());
    drop(lock);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b8_pause_confirmed_keeps_marker_on_stop_pending_and_query_error() {
    let _log_lock = test_global_logger_lock().blocking_lock();
    struct FailingStopCtrl {
        post_state: Mutex<Result<ServiceRunState>>,
    }
    impl SetupServiceController for FailingStopCtrl {
        fn ensure_privileged(&self) -> Result<()> {
            Ok(())
        }
        fn is_running(&self) -> Result<bool> {
            Ok(true)
        }
        fn service_state(&self) -> Result<ServiceRunState> {
            match &*self.post_state.lock().unwrap() {
                Ok(s) => Ok(*s),
                Err(e) => bail!("{e}"),
            }
        }
        fn stop_if_running(&self) -> Result<bool> {
            bail!("停止服务超时")
        }
        fn start_existing(&self) -> Result<()> {
            Ok(())
        }
        fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
            Ok(())
        }
    }

    let dir = temp_dir("stop-pending-marker");
    let lock = runtime_status::SetupProcessLock::try_acquire(&dir)
        .unwrap()
        .unwrap();

    // 1. StopPending after stop timeout -> MUST KEEP `.setup-paused-service`.
    let ctrl_pending = FailingStopCtrl {
        post_state: Mutex::new(Ok(ServiceRunState::StopPending)),
    };
    assert!(ServiceRestoreGuard::pause_confirmed(&ctrl_pending, &dir, &lock).is_err());
    assert!(
        dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "StopPending must NOT clear .setup-paused-service"
    );

    // 2. Query error after stop failure -> MUST KEEP `.setup-paused-service`.
    let ctrl_err = FailingStopCtrl {
        post_state: Mutex::new(Err(anyhow::anyhow!("QueryServiceStatus failed"))),
    };
    assert!(ServiceRestoreGuard::pause_confirmed(&ctrl_err, &dir, &lock).is_err());
    assert!(
        dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "status query error must NOT clear .setup-paused-service"
    );

    // 3. Positively confirmed Running -> safe to clear `.setup-paused-service`.
    let ctrl_running = FailingStopCtrl {
        post_state: Mutex::new(Ok(ServiceRunState::Running)),
    };
    assert!(ServiceRestoreGuard::pause_confirmed(&ctrl_running, &dir, &lock).is_err());
    assert!(
        !dir.join(SETUP_PAUSED_MARKER_FILE).exists(),
        "confirmed Running may clear .setup-paused-service"
    );

    drop(lock);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn b8_no_service_with_stop_service_pauses_and_restores_running_service() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("no-service-restore");
    seed_creds(&dir);
    let _rt = crate::runtime_status::RuntimeStatusTracker::new(&dir);

    let running = Arc::new(AtomicBool::new(true));
    let events = Arc::new(Mutex::new(Vec::new()));
    let usb_calls = Arc::new(AtomicUsize::new(0));
    let mut io = NonTtyIo::new();
    let svc = TrackingServiceCtrl::new(running.clone(), events.clone());
    let ctx = SetupContext {
        usb: Arc::new(CountingUsbBackend::new(usb_calls.clone())),
        bt: Arc::new(UnsupportedBtClassicBackend),
        ble: Arc::new(UnsupportedBleBackend),
        wifi: Arc::new(UnsupportedWifiDirectBackend),
        wifi_uplink_hint: None,
    };

    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select_all: true,
            no_service: true,
            stop_service: true,
            ..SetupOptions::default()
        },
        ctx,
        &mut io,
        &svc,
    )
    .await
    .unwrap();

    assert_eq!(
        *events.lock().unwrap(),
        vec!["stop_if_running(true)", "start_existing"]
    );
    assert!(running.load(Ordering::Acquire));
    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());
    assert!(usb_calls.load(Ordering::Acquire) >= 1);

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn r3_setup_incremental_preserves_untouched_identity_and_empty_site_stays_unknown() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("r3-inc-preserve");
    seed_creds(&dir);

    let running = Arc::new(AtomicBool::new(false));
    let events = Arc::new(Mutex::new(Vec::new()));
    let svc = TrackingServiceCtrl::new(running, events);

    // 1. Empty site with missing selection file MUST stay Unknown (no file written, 0 cancellations).
    let mut empty_io = NonTtyIo::new();
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select_all: true,
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut empty_io,
        &svc,
    )
    .await
    .unwrap();
    let store0 = SelectedDevicesStore::open(&dir).unwrap();
    assert!(
        store0.is_selection_unknown(),
        "empty site setup without choosing any device must stay Unknown"
    );
    assert!(store0.pending_cancellations().is_empty());

    // 2. Seed an existing selection with a port-keyed device (SN-ORIG) + another USB device (SN-OTHER).
    let shared_key = "04f9-2086-path-1-1";
    let dev_other = MockUsbDevice::brother_pt_p950nw("SN-OTHER");
    let other_key = dev_other.summary.device_key.clone();
    let dev_third = MockUsbDevice::brother_pt_p950nw("SN-THIRD");
    let third_key = dev_third.summary.device_key.clone();

    store0
        .replace_all(vec![
            crate::selection::SelectedDeviceEntry {
                transport: TransportKind::Usb,
                device_key: shared_key.into(),
                model: Some("PT-P950NW".into()),
                label: Some("SN-ORIG".into()),
                identity: crate::selection::SelectedDeviceIdentity {
                    adapter: Some("brother_raster".into()),
                    model: Some("PT-P950NW".into()),
                    serial: Some("SN-ORIG".into()),
                    vid: Some(0x04F9),
                    pid: Some(0x2086),
                    ..Default::default()
                },
            },
            crate::selection::SelectedDeviceEntry {
                transport: TransportKind::Usb,
                device_key: other_key.clone(),
                model: Some("PT-P950NW".into()),
                label: Some("SN-OTHER".into()),
                identity: crate::selection::SelectedDeviceIdentity {
                    adapter: Some("brother_raster".into()),
                    model: Some("PT-P950NW".into()),
                    serial: Some("SN-OTHER".into()),
                    vid: Some(0x04F9),
                    pid: Some(0x2086),
                    ..Default::default()
                },
            },
        ])
        .unwrap();

    // 3. Hardware on `shared_key` is swapped to SN-SPOOF; `dev_third` is also plugged in.
    let mut swapped = MockUsbDevice::brother_pt_p950nw("SN-SPOOF");
    swapped.summary.device_key = shared_key.into();
    let usb = MockUsbBackend::new();
    usb.attach(swapped);
    usb.attach(dev_other);
    usb.attach(dev_third);
    let usb = Arc::new(usb);

    // 3a. Incremental `--select SN-THIRD` MUST NOT overwrite `shared_key`'s saved serial `SN-ORIG`,
    //     and display MUST show `SN-SPOOF` unregistered + `SN-ORIG` under 离线已选.
    let mut io_add = NonTtyIo::new();
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            select: vec![third_key.clone()],
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb: usb.clone(),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io_add,
        &svc,
    )
    .await
    .unwrap();
    let transcript = io_add.transcript.join("\n");
    assert!(
        transcript.contains("SN-SPOOF") && !transcript.contains("SN-SPOOF（已选）"),
        "swapped same-key device must be shown unregistered:\n{transcript}"
    );
    assert!(
        transcript.contains("离线已选：") && transcript.contains("SN-ORIG"),
        "original entry must remain visible under 离线已选:\n{transcript}"
    );

    let after_add = SelectedDevicesStore::open(&dir).unwrap();
    let preserved = after_add
        .entry_for(TransportKind::Usb, shared_key)
        .expect("untouched entry must stay selected");
    assert_eq!(preserved.identity.serial.as_deref(), Some("SN-ORIG"));
    assert!(after_add.is_selected(TransportKind::Usb, &third_key));
    assert!(after_add.pending_cancellations().is_empty());

    // 3b. Incremental `--deselect SN-OTHER` MUST preserve `shared_key` (`SN-ORIG`) untouched and
    //     emit an explicit cancellation record ONLY for `other_key`.
    let mut io_del = NonTtyIo::new();
    run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            deselect: vec![other_key.clone()],
            no_service: true,
            ..SetupOptions::default()
        },
        SetupContext {
            usb,
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(UnsupportedWifiDirectBackend),
            wifi_uplink_hint: None,
        },
        &mut io_del,
        &svc,
    )
    .await
    .unwrap();
    let after_del = SelectedDevicesStore::open(&dir).unwrap();
    let preserved2 = after_del
        .entry_for(TransportKind::Usb, shared_key)
        .expect("untouched entry must stay selected after deselecting another device");
    assert_eq!(preserved2.identity.serial.as_deref(), Some("SN-ORIG"));
    assert!(!after_del.is_selected(TransportKind::Usb, &other_key));
    let cancels = after_del.pending_cancellations();
    assert_eq!(cancels.len(), 1);
    assert_eq!(cancels[0].transport, TransportKind::Usb);
    assert_eq!(cancels[0].device_key, other_key);

    set_global_logger(None);
    let _ = fs::remove_dir_all(&dir);
}
