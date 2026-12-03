//! Additional security-matrix tests covering every remaining required scenario:
//! - Inspect error, incomplete/unknown response, and evidence TTL expiry revoke permit immediately.
//! - Independent uplink monitor keeps ticking & revokes even while BT enumeration stalls.
//! - NIC in `Cleaning` state is never reused until cleanup finishes.
//! - Mid-print revocation stops Epson & VC-500W I/O and returns `Uncertain` (never `Completed`).
//! - `DeviceManager::with_wifi_state_dir` passes run `state_dir` to backend `configure_state_dir`,
//!   and `lp-agent setup` leftover recovery performs zero OS writes under pure wireless / unknown.
//! - Equal-metric IPv4 dual default routes (wired + wireless) close on both Windows and Linux.

use super::mocks::{
    MockEpsonObserved, MockEpsonServer, MockVc500wServer, build_wifi_manager, fast_wifi_config,
    scan_and_find_key, sha256_hex,
};
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::{BtClassicBackend, BtClassicDeviceSummary, BtConnectOptions, BtFuture, BtResult},
    catalog::CatalogStore,
    channel::ByteChannel,
    cli::{
        setup::{SetupContext, SetupOptions, run_setup_with},
        setup_io::SetupIo,
        setup_service::SetupServiceController,
    },
    session::{DeviceManager, SessionConfig},
    state::{StateStore, StoredCredentials, WriteJournal},
    usb::mock::MockUsbBackend,
    wifi::{
        PrimaryUplinkKind, UplinkHint, WifiConnectRequest, WifiDirectBackend, WifiError,
        WifiFuture, WifiHostSnapshot, WifiInterfaceStatus, WifiLease, WifiResult,
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent},
        permit::WifiPermitConfig,
        pool::{PoolSlotSummary, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
        secrets::WifiSecretStore,
        windows_ip::{
            AdapterIpSnapshot, DefaultRouteEntry, IF_TYPE_IEEE80211_CONST,
            guard::UplinkProtectionSnapshot, uplink_kind::classify_windows_primary_uplink,
        },
    },
};
use anyhow::Result;
use lp_agent_proto::{
    BrotherVc500wDispatchPlan, BrotherVc500wUsbPlan, ByteRange, EpsonCompletionMode,
    EpsonGroupPlan, EpsonWifiDirectPlan, JobDispatch, JobOutcome, TransportKind, TransportPlan,
    WifiDirectHostStatus, WifiSecurityKind,
};
use std::{
    collections::HashSet,
    fs,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

fn open_req<'a>(device_key: &'a str, ssid: &'a str) -> WifiAcquireRequest<'a> {
    WifiAcquireRequest {
        device_key,
        ssid,
        bssid: None,
        security: WifiSecurityKind::Open,
        catalog_rule: None,
        explicit_passphrase: None,
        purpose: WifiAcquirePurpose::InteractiveOp,
        connect_timeout: None,
    }
}

/// 1. Inspect error, unknown response, and evidence TTL expiry all revoke permit immediately.
#[tokio::test]
async fn matrix_inspect_error_unknown_and_ttl_expiry_revoke_permit_and_block_io() {
    let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock.add_ap(MockWifiAp::custom(
        1,
        "DIRECT-PT-P950NW-1234",
        WifiSecurityKind::Open,
        None,
    ));

    let permit_cfg = WifiPermitConfig {
        check_interval: Duration::from_millis(50),
        evidence_ttl: Duration::from_millis(120),
        inspect_timeout: Duration::from_millis(200),
    };
    let pool = WifiConnectionPool::new(
        Arc::new(mock.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
        hint,
    );
    pool.set_permit_config(permit_cfg);

    // Initially valid under wired uplink -> acquire + release sticky lease.
    let a0 = pool.assess_host().await.unwrap();
    assert_eq!(a0.host_status, WifiDirectHostStatus::Ready);
    let guard = pool
        .acquire(open_req("wifi:dev-a", "DIRECT-PT-P950NW-1234"))
        .await
        .expect("initial wired acquire must succeed");
    let permit_lease = guard.permit().clone();
    assert!(permit_lease.check().is_ok());
    drop(guard);

    // Case A: inspect returns Io error -> permit immediately revoked and sticky lease torn down.
    mock.set_list_error(Some(WifiError::Io("simulated dbus failure".into())));
    let a_err = pool.assess_host().await;
    assert!(matches!(a_err, Err(WifiError::Io(_))));
    assert_eq!(
        pool.permit_snapshot().host_status,
        WifiDirectHostStatus::UplinkUnknown
    );
    assert!(permit_lease.is_revoked());
    assert!(
        !pool.is_device_connected("wifi:dev-a"),
        "inspect error must tear down sticky lease"
    );
    mock.set_list_error(None);

    // Re-open on Wired, then switch to Unknown (incomplete response) -> revoked immediately.
    assert_eq!(
        pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::Ready
    );
    mock.set_primary_uplink(PrimaryUplinkKind::Unknown);
    let a_unk = pool.assess_host().await.unwrap();
    assert_eq!(a_unk.host_status, WifiDirectHostStatus::UplinkUnknown);
    let acq_unk = pool
        .acquire(open_req("wifi:dev-a", "DIRECT-PT-P950NW-1234"))
        .await;
    assert!(matches!(acq_unk, Err(WifiError::UplinkUnknown)));

    // Case C: Re-open on Wired, acquire a real permit lease, wait for TTL (120ms) to expire
    // WITHOUT refreshing -> wait_revoked wakes automatically and check() fails closed!
    mock.set_primary_uplink(PrimaryUplinkKind::Wired);
    assert_eq!(
        pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::Ready
    );
    let ttl_guard = pool
        .acquire(open_req("wifi:dev-a", "DIRECT-PT-P950NW-1234"))
        .await
        .expect("fresh wired acquire");
    let ttl_lease = ttl_guard.permit().clone();
    assert!(ttl_lease.check().is_ok());
    let revoked_err = tokio::time::timeout(Duration::from_secs(1), ttl_lease.wait_revoked())
        .await
        .expect("permit lease must wake on TTL expiry");
    assert_eq!(revoked_err, WifiError::UplinkUnknown);
    assert!(ttl_lease.is_revoked());
    drop(ttl_guard);
}

/// 2. Independent process-level monitor keeps ticking & revokes even while BT enumeration stalls.
#[tokio::test]
async fn matrix_monitor_keeps_ticking_and_revokes_while_bt_enumeration_stalls() {
    struct StallingBtBackend {
        started: Arc<Notify>,
        release: Arc<Notify>,
    }
    impl BtClassicBackend for StallingBtBackend {
        fn enumerate_paired<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtClassicDeviceSummary>>> {
            let started = self.started.clone();
            let release = self.release.clone();
            Box::pin(async move {
                started.notify_waiters();
                release.notified().await;
                Ok(Vec::new())
            })
        }
        fn connect<'a>(
            &'a self,
            _address: &'a str,
            _opts: BtConnectOptions,
        ) -> BtFuture<'a, BtResult<Box<dyn ByteChannel>>> {
            Box::pin(async { Err(crate::channel::ChannelError::Unsupported("mock")) })
        }
    }

    let bt_started = Arc::new(Notify::new());
    let bt_release = Arc::new(Notify::new());
    let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock.add_ap(MockWifiAp::custom(
        1,
        "DIRECT-PT-P950NW-9999",
        WifiSecurityKind::Open,
        None,
    ));

    let pool = WifiConnectionPool::new(
        Arc::new(mock.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
        hint,
    );
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(Arc::new(StallingBtBackend {
        started: bt_started.clone(),
        release: bt_release.clone(),
    }))
    .with_wifi_pool(pool, true);
    mgr.set_wifi_feature_active(true);

    let monitor = mgr
        .spawn_wifi_uplink_monitor(Duration::from_millis(40))
        .expect("wifi monitor");

    // Wait for initial Wired assessment and establish a sticky lease on wlan0.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if mgr.wifi_pool().permit_snapshot().host_status == WifiDirectHostStatus::Ready {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .expect("initial wired assessment");

    let g = mgr
        .wifi_pool()
        .acquire(open_req("wifi:stalled-bt", "DIRECT-PT-P950NW-9999"))
        .await
        .unwrap();
    drop(g);
    assert!(mgr.wifi_pool().is_device_connected("wifi:stalled-bt"));

    // Stall BT enumeration in a concurrent task.
    let mgr_bt = mgr.clone();
    let bt_task = tokio::spawn(async move { mgr_bt.list_bt_devices().await });
    bt_started.notified().await;

    // Switch host to Wireless while BT enumeration is STILL blocked!
    mock.set_primary_uplink(PrimaryUplinkKind::Wireless);
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let status = mgr.wifi_pool().permit_snapshot().host_status;
            if status == WifiDirectHostStatus::WirelessUplinkDisabled
                && !mgr.wifi_pool().is_device_connected("wifi:stalled-bt")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("independent monitor must revoke & tear down while BT enumeration is stalled");

    // Verify BT task is still blocked before we release it.
    assert!(!bt_task.is_finished());
    bt_release.notify_waiters();
    let _ = bt_task.await;
    monitor.stop().await;
}

/// 3. A NIC actively undergoing cleanup (`Cleaning`) is never reused by another task until done.
#[tokio::test]
async fn matrix_cleaning_slot_blocks_reuse_until_disconnect_completes() {
    let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock.add_ap(MockWifiAp::custom(
        1,
        "DIRECT-PT-P950NW-1111",
        WifiSecurityKind::Open,
        None,
    ));
    mock.add_ap(MockWifiAp::custom(
        2,
        "DIRECT-PT-P950NW-2222",
        WifiSecurityKind::Open,
        None,
    ));

    let pool = WifiConnectionPool::new(
        Arc::new(mock.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
        hint,
    );
    assert_eq!(
        pool.assess_host().await.unwrap().host_status,
        WifiDirectHostStatus::Ready
    );

    let g1 = pool
        .acquire(open_req("wifi:dev-1", "DIRECT-PT-P950NW-1111"))
        .await
        .unwrap();
    drop(g1);

    // Hold `disconnect("wlan0")` in flight inside `Cleaning`.
    let disc_started = Arc::new(Notify::new());
    let disc_release = Arc::new(Notify::new());
    mock.set_disconnect_gate(Some((disc_started.clone(), disc_release.clone())));

    let pool_disc = pool.clone();
    let disc_task =
        tokio::spawn(async move { pool_disc.disconnect(Some("wifi:dev-1"), None).await });
    disc_started.notified().await;

    assert!(
        matches!(
            pool.slot_summaries().get("wlan0"),
            Some(PoolSlotSummary::Cleaning { .. })
        ),
        "slot must be Cleaning while disconnect is in flight: {:?}",
        pool.slot_summaries()
    );
    mock.clear_events();

    // Concurrently attempt to acquire the same NIC for device 2.
    let pool_acq = pool.clone();
    let acq_task = tokio::spawn(async move {
        pool_acq
            .acquire(open_req("wifi:dev-2", "DIRECT-PT-P950NW-2222"))
            .await
    });

    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !acq_task.is_finished(),
        "acquire must NOT reuse NIC while it is still Cleaning"
    );
    assert!(
        !mock
            .events()
            .iter()
            .any(|ev| matches!(ev, MockWifiEvent::ConnectAttempt { .. })),
        "no ConnectAttempt may start on a Cleaning NIC: {:?}",
        mock.events()
    );

    // Release cleanup -> disconnect finishes, then acquire proceeds cleanly.
    disc_release.notify_waiters();
    assert!(disc_task.await.unwrap().is_ok());
    let g2 = tokio::time::timeout(Duration::from_secs(2), acq_task)
        .await
        .expect("acquire must proceed once Cleaning finishes")
        .unwrap()
        .expect("acquire after cleanup must succeed");
    assert_eq!(g2.lease().ssid, "DIRECT-PT-P950NW-2222");
}

/// 4. Mid-print revocation stops Epson and VC-500W I/O and enters `Uncertain` (never `Completed`).
#[tokio::test]
async fn matrix_mid_print_revocation_epson_and_vc500w_stop_io_and_never_complete() {
    // --- Part A: Epson LW-Z5000 ---
    let (mock_ep, hint_ep) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let mut ep_obs = MockEpsonObserved::default();
    ep_obs.hold_busy_after_tcp = true;
    let srv_ep = MockEpsonServer::start(ep_obs).await;
    let ep_tcp_notified = srv_ep.observed.lock().unwrap().tcp_received.clone();
    mock_ep.add_ap(
        MockWifiAp::epson_lw_z5000(1, "_123456").with_loopback_endpoints(
            Some(srv_ep.tcp_port),
            Some(srv_ep.udp_port),
            None,
        ),
    );
    let mgr_ep = build_wifi_manager(mock_ep.clone(), hint_ep);
    let ep_key = scan_and_find_key(&mgr_ep, "LW-Z5000").await;

    let ep_payload = b"EPSON-PAGE1-PAYLOAD".to_vec();
    let ep_disp = JobDispatch {
        job_id: "job-revoke-epson".into(),
        device_key: ep_key,
        transport: TransportKind::WifiDirect,
        adapter: "epson_labelworks".into(),
        model: "LW-Z5000".into(),
        payload_url: "/p/ep".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&ep_payload),
        payload_bytes: ep_payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::EpsonWifiDirect(EpsonWifiDirectPlan {
            groups: vec![EpsonGroupPlan {
                offset: 0,
                len: ep_payload.len(),
                expected_pages: 1,
            }],
            tcp_port: 9100,
            udp_port: 9100,
            chunk_size: 4096,
            status_length: 78,
            use_ownership_lock: true,
            completion_mode: EpsonCompletionMode::PageCounter,
            connect_timeout_ms: 2_000,
            udp_timeout_ms: 1_500,
            port_ready_timeout_ms: 2_000,
            completion_timeout_ms: 8_000,
        }),
    };

    let mgr_ep_job = mgr_ep.clone();
    let ep_job =
        tokio::spawn(async move { mgr_ep_job.execute_job(&ep_disp, &ep_payload, None).await });
    tokio::time::timeout(Duration::from_secs(3), ep_tcp_notified.notified())
        .await
        .expect("Epson printer should receive TCP print bytes");

    mock_ep.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let _ = mgr_ep.wifi_pool().assess_host().await;
    let ep_res = tokio::time::timeout(Duration::from_secs(3), ep_job)
        .await
        .expect("Epson print must stop promptly on revocation")
        .unwrap();
    assert_eq!(
        ep_res.outcome,
        JobOutcome::Uncertain,
        "mid-print revoked Epson job must be Uncertain (never Completed): {ep_res:?}"
    );
    let udp_after = srv_ep.observed.lock().unwrap().observed_udp_cmds.len();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        srv_ep.observed.lock().unwrap().observed_udp_cmds.len(),
        udp_after,
        "Epson device must receive zero further UDP polls after revocation"
    );

    // --- Part B: Brother VC-500W ---
    let (mock_vc, hint_vc) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let srv_vc = MockVc500wServer::start("VC500W-REV-01", "2", false).await;
    srv_vc.observed.lock().unwrap().hold_printing_after_dispatch = true;
    let vc_dispatched = srv_vc.observed.lock().unwrap().dispatch_received.clone();
    mock_vc.add_ap(
        MockWifiAp::brother_vc500w(1, "9876").with_loopback_endpoints(
            Some(srv_vc.tcp_port),
            None,
            None,
        ),
    );
    let mgr_vc = build_wifi_manager(mock_vc.clone(), hint_vc);
    let vc_key = scan_and_find_key(&mgr_vc, "VC-500W").await;

    let rgb = vec![0x55_u8; 32];
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<print>\n<mode>vivid</mode>\n<datasize>{}</datasize>\n<cutmode>full</cutmode>\n</print>",
        rgb.len()
    );
    let mut vc_blob = rgb.clone();
    let xml_off = vc_blob.len();
    vc_blob.extend_from_slice(xml.as_bytes());
    let vc_disp = JobDispatch {
        job_id: "job-revoke-vc".into(),
        device_key: vc_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_vc500w".into(),
        model: "VC-500W".into(),
        payload_url: "/p/vc".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&vc_blob),
        payload_bytes: vc_blob.len(),
        total_pages: 2,
        expected_media: None,
        transport_plan: TransportPlan::BrotherVc500wWifiDirect(BrotherVc500wUsbPlan {
            dispatches: vec![
                BrotherVc500wDispatchPlan {
                    xml_command: ByteRange {
                        offset: xml_off,
                        len: xml.len(),
                    },
                    raw_rgb: ByteRange {
                        offset: 0,
                        len: rgb.len(),
                    },
                },
                BrotherVc500wDispatchPlan {
                    xml_command: ByteRange {
                        offset: xml_off,
                        len: xml.len(),
                    },
                    raw_rgb: ByteRange {
                        offset: 0,
                        len: rgb.len(),
                    },
                },
            ],
            chunk_size: 16,
            read_ack_timeout_ms: 1_500,
            data_ack_timeout_ms: 1_500,
            write_timeout_ms: 1_500,
            completion_timeout_ms: 8_000,
            busy_send_retries: 1,
        }),
    };

    let mgr_vc_job = mgr_vc.clone();
    let vc_job =
        tokio::spawn(async move { mgr_vc_job.execute_job(&vc_disp, &vc_blob, None).await });
    tokio::time::timeout(Duration::from_secs(3), vc_dispatched.notified())
        .await
        .expect("VC-500W should receive first dispatch");

    mock_vc.set_primary_uplink(PrimaryUplinkKind::Wireless);
    let _ = mgr_vc.wifi_pool().assess_host().await;
    let vc_res = tokio::time::timeout(Duration::from_secs(3), vc_job)
        .await
        .expect("VC-500W print must stop promptly on revocation")
        .unwrap();
    assert_eq!(
        vc_res.outcome,
        JobOutcome::Uncertain,
        "mid-print revoked VC-500W job must be Uncertain (never Completed): {vc_res:?}"
    );
    assert_eq!(
        srv_vc.observed.lock().unwrap().dispatches_accepted,
        1,
        "second VC-500W dispatch must never be sent after revocation"
    );
}

/// 5. Setup leftover recovery refuses OS writes under wireless & unknown uplink AND passes the
///    exact run `state_dir` into `WifiDirectBackend::configure_state_dir`.
#[tokio::test]
async fn matrix_setup_leftover_recovery_refuses_wireless_and_unknown_and_configures_state_dir() {
    // `run_setup_with` replaces the process-wide logger; hold the shared lock so tests that read
    // their own log file are not redirected mid-run.
    let _log_lock = crate::logging::test_global_logger_lock().lock().await;
    struct SpyStateDirBackend {
        inner: MockWifiDirectBackend,
        configured_dir: Arc<Mutex<Option<PathBuf>>>,
    }
    impl WifiDirectBackend for SpyStateDirBackend {
        fn is_supported(&self) -> bool {
            self.inner.is_supported()
        }
        fn inspect_host<'a>(
            &'a self,
            hint: UplinkHint,
        ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
            self.inner.inspect_host(hint)
        }
        fn scan<'a>(
            &'a self,
            nic_id: &'a str,
            timeout: Duration,
            permit: &'a crate::wifi::permit::WifiPermitLease,
            cap: crate::wifi::pool::PoolWriteCap,
        ) -> WifiFuture<'a, WifiResult<Vec<lp_agent_proto::ScannedWifiAp>>> {
            self.inner.scan(nic_id, timeout, permit, cap)
        }
        fn connect<'a>(
            &'a self,
            req: WifiConnectRequest<'a>,
            permit: &'a crate::wifi::permit::WifiPermitLease,
            cap: crate::wifi::pool::PoolWriteCap,
        ) -> WifiFuture<'a, WifiResult<WifiLease>> {
            self.inner.connect(req, permit, cap)
        }
        fn disconnect<'a>(
            &'a self,
            nic_id: &'a str,
            permit: &'a crate::wifi::permit::WifiCleanupPermit,
            cap: crate::wifi::pool::PoolWriteCap,
        ) -> WifiFuture<'a, WifiResult<crate::wifi::WifiDisconnectOutcome>> {
            self.inner.disconnect(nic_id, permit, cap)
        }
        fn query_status<'a>(
            &'a self,
            nic_id: &'a str,
        ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
            self.inner.query_status(nic_id)
        }
        fn recover_leftover_state<'a>(
            &'a self,
            permit: &'a crate::wifi::permit::WifiRecoveryPermit,
            cap: crate::wifi::pool::PoolWriteCap,
        ) -> WifiFuture<'a, WifiResult<()>> {
            self.inner.recover_leftover_state(permit, cap)
        }
        fn configure_state_dir(&self, state_dir: &Path) {
            *self.configured_dir.lock().unwrap() = Some(state_dir.to_path_buf());
        }
    }

    struct NonTtyIo;
    impl SetupIo for NonTtyIo {
        fn is_tty(&self) -> bool {
            false
        }
        fn write_line(&mut self, _text: &str) {}
        fn write_prompt(&mut self, _text: &str) {}
        fn read_line(&mut self) -> Result<Option<String>> {
            Ok(None)
        }
        fn read_secret(&mut self) -> Result<Option<String>> {
            Ok(None)
        }
    }
    struct NoopService;
    impl SetupServiceController for NoopService {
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

    for (label, setup_tuple, dirty_nic) in [
        (
            "wireless",
            MockWifiDirectBackend::with_wifi_uplink_and_secondary(1),
            "wlan1",
        ),
        (
            "unknown",
            MockWifiDirectBackend::with_unknown_uplink_and_secondary(1),
            "wlan0",
        ),
    ] {
        let (mock, hint) = setup_tuple;
        mock.set_leftover_dirty_state(dirty_nic, true);
        let dir =
            std::env::temp_dir().join(format!("lp-setup-b4-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let store = StateStore::new(&dir);
        store
            .save_credentials(&StoredCredentials {
                server_url: "https://platform.example.invalid".into(),
                agent_id: format!("agent-b4-{label}"),
                agent_token: "test-token".into(),
                ws_path: None,
                ca_cert_path: None,
                allow_insecure_lan: false,
            })
            .unwrap();

        let configured_dir = Arc::new(Mutex::new(None));
        let spy = Arc::new(SpyStateDirBackend {
            inner: mock.clone(),
            configured_dir: configured_dir.clone(),
        });
        let mut io = NonTtyIo;
        let svc = NoopService;
        run_setup_with(
            SetupOptions {
                server: None,
                code: None,
                state_dir: dir.clone(),
                ca_cert: None,
                allow_insecure_lan: false,
                select_all: true,
                select: Vec::new(),
                no_service: true,
                ..SetupOptions::default()
            },
            SetupContext {
                usb: Arc::new(MockUsbBackend::new()),
                bt: Arc::new(crate::bt::unsupported::UnsupportedBtClassicBackend),
                ble: Arc::new(UnsupportedBleBackend),
                wifi: spy,
                wifi_uplink_hint: Some(hint),
            },
            &mut io,
            &svc,
        )
        .await
        .expect("setup must complete cleanly without crashing");

        assert_eq!(
            configured_dir.lock().unwrap().as_deref(),
            Some(dir.as_path()),
            "setup ({label}) must configure the backend with that run's exact state_dir"
        );
        assert!(
            mock.nic_snapshot(dirty_nic).unwrap().leftover_dirty_state,
            "setup ({label}) must NOT perform leftover OS recovery writes under {label} uplink"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

/// 6. Equal-metric IPv4 dual default routes (wired + wireless) close on both Windows and Linux.
#[test]
fn matrix_equal_metric_ipv4_dual_default_routes_close_on_both_windows_and_linux() {
    // Windows: eth0 (metric 25) + wlan0 (metric 25) -> Wireless.
    let eth = AdapterIpSnapshot {
        nic_id: "{AAAAAAAA-1111-2222-3333-444444444444}".into(),
        friendly_name: "Ethernet".into(),
        description: "Intel(R) Ethernet Connection".into(),
        if_index: 3,
        ipv6_if_index: 3,
        oper_up: true,
        ipv4_metric: 25,
        ipv6_metric: 25,
        ..AdapterIpSnapshot::default()
    }
    .with_physical_wired_proof();
    let wifi = AdapterIpSnapshot {
        nic_id: "{BBBBBBBB-1111-2222-3333-444444444444}".into(),
        friendly_name: "Wi-Fi".into(),
        description: "Wireless Adapter".into(),
        if_index: 7,
        ipv6_if_index: 7,
        if_type: IF_TYPE_IEEE80211_CONST,
        oper_up: true,
        ipv4_metric: 25,
        ipv6_metric: 25,
        ..AdapterIpSnapshot::default()
    };
    let win_snap = UplinkProtectionSnapshot::build(
        UplinkHint::local_platform(),
        vec![eth, wifi],
        vec![
            DefaultRouteEntry {
                if_index: 3,
                next_hop: Ipv4Addr::new(203, 0, 113, 1),
                route_metric: 0,
                interface_metric: 25,
            },
            DefaultRouteEntry {
                if_index: 7,
                next_hop: Ipv4Addr::new(198, 51, 100, 1),
                route_metric: 0,
                interface_metric: 25,
            },
        ],
        None,
    );
    assert_eq!(
        classify_windows_primary_uplink(&win_snap, &HashSet::new()),
        PrimaryUplinkKind::Wireless
    );

    #[cfg(target_os = "linux")]
    {
        use crate::wifi::linux::{
            nm::{NM_DEVICE_STATE_ACTIVATED, NM_DEVICE_TYPE_ETHERNET, NM_DEVICE_TYPE_WIFI},
            test_helpers::{
                LinuxDefaultRoute, LinuxDeviceSummary, LinuxLiveRouteSnapshot,
                LinuxSysfsNicEvidence, classify_linux_primary_uplink_with_routes,
                empty_manager_snapshot,
            },
        };
        let eth_l = LinuxDeviceSummary {
            path: "/org/freedesktop/NetworkManager/Devices/1".into(),
            device_type: NM_DEVICE_TYPE_ETHERNET,
            interface: "eth0".into(),
            if_index: Some(2),
            nm_state: NM_DEVICE_STATE_ACTIVATED,
            real: true,
            ipv4_addrs: Vec::new(),
            sysfs_evidence: Some(LinuxSysfsNicEvidence::proven_wired_for_tests("eth0")),
        };
        let wifi_l = LinuxDeviceSummary {
            path: "/org/freedesktop/NetworkManager/Devices/2".into(),
            device_type: NM_DEVICE_TYPE_WIFI,
            interface: "wlan0".into(),
            if_index: Some(3),
            nm_state: NM_DEVICE_STATE_ACTIVATED,
            real: true,
            ipv4_addrs: Vec::new(),
            sysfs_evidence: None,
        };
        let lr = LinuxLiveRouteSnapshot {
            peer_routes: Vec::new(),
            default_routes: vec![
                LinuxDefaultRoute {
                    family_v6: false,
                    if_index: 2,
                    if_name: Some("eth0".into()),
                    metric: 100,
                    table: 254,
                },
                LinuxDefaultRoute {
                    family_v6: false,
                    if_index: 3,
                    if_name: Some("wlan0".into()),
                    metric: 100,
                    table: 254,
                },
            ],
            sysfs_by_if: Default::default(),
        };
        let local_hint = UplinkHint::local_platform();
        assert_eq!(
            classify_linux_primary_uplink_with_routes(
                &empty_manager_snapshot(),
                &[eth_l, wifi_l],
                Some(&local_hint),
                Some(&lr),
            ),
            PrimaryUplinkKind::Wireless
        );
    }
}
