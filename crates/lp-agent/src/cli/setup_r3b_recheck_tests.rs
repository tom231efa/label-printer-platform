//! Reproduction & regression tests for R3b Blocking #1 (Requirements 5 & 6):
//! - Requirement 5: `lp-agent setup` (`run_setup_with`) runs the same independent
//!   `WifiUplinkMonitor` as the service; switching from wired to pure wireless during setup
//!   revokes the permit automatically without any manual `assess_host()` call.
//! - Requirement 6: Add-by-SSID (`verify_wifi_device_without_saving`), background auto-verify
//!   (`auto_verify_selected_wifi_candidate`), and `wifi.set_credential(verify=true)` MUST finish
//!   teardown AND re-check permit generation AFTER disconnect completes before reporting success
//!   or saving/staging credentials.

use super::*;
use crate::{
    ble::unsupported::UnsupportedBleBackend,
    bt::unsupported::UnsupportedBtClassicBackend,
    logging::{set_global_logger, test_global_logger_lock},
    selection::SelectedDeviceEntry,
    session::{AutoVerifyOutcome, wifi_tests::mocks::MockVc500wServer},
    usb::mock::MockUsbBackend,
    wifi::{
        PrimaryUplinkKind, UplinkHint, WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent, MockWifiNic},
        pool::{WifiAcquirePurpose, WifiAcquireRequest},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    IdentificationConfidence, TransportKind, WifiScanRequest, WifiSecurityKind,
    WifiSetCredentialRequest,
};
use std::{
    net::Ipv4Addr,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Notify,
    time::timeout,
};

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

struct NoopSvc;

impl SetupServiceController for NoopSvc {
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
    std::env::temp_dir().join(format!("lp-agent-r3b-s3-{tag}-{}", uuid::Uuid::new_v4()))
}

fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18088".into(),
            agent_id: "agt-r3b-s3".into(),
            agent_token: "tok-r3b-s3".into(),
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
            connect_timeout: Duration::from_secs(10),
            scan_timeout: Duration::from_secs(3),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
    );
    mgr.set_wifi_uplink_hint(hint);
    mgr.set_wifi_feature_active(true);
    mgr
}

fn count_inspects(mock: &MockWifiDirectBackend) -> usize {
    mock.events()
        .iter()
        .filter(|e| matches!(e, MockWifiEvent::ListInterfaces))
        .count()
}

/// Starts a loopback counting proxy in front of `target_port` so tests can verify exact TCP
/// connection counts made to the simulated printer.
async fn start_counting_tcp_proxy(
    target_port: u16,
) -> (u16, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_bg = Arc::clone(&accepts);
    let handle = tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            accepts_bg.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                if let Ok(mut upstream) =
                    tokio::net::TcpStream::connect(("127.0.0.1", target_port)).await
                {
                    let (mut cr, mut cw) = client.split();
                    let (mut ur, mut uw) = upstream.split();
                    let a = async {
                        let mut buf = [0u8; 4096];
                        loop {
                            let n = cr.read(&mut buf).await?;
                            if n == 0 {
                                break;
                            }
                            uw.write_all(&buf[..n]).await?;
                        }
                        std::io::Result::Ok(())
                    };
                    let b = async {
                        let mut buf = [0u8; 4096];
                        loop {
                            let n = ur.read(&mut buf).await?;
                            if n == 0 {
                                break;
                            }
                            cw.write_all(&buf[..n]).await?;
                        }
                        std::io::Result::Ok(())
                    };
                    let _ = tokio::join!(a, b);
                }
            });
        }
    });
    (port, accepts, handle)
}

/// Blocking #1 repro 1 (Requirement 5): full `run_setup_with` under `LocationPermissionDenied`
/// with `--add-wifi-ssid` switches to pure wireless mid-connect WITHOUT any manual `assess_host()`.
/// Setup's own independent `WifiUplinkMonitor` MUST inspect again, revoke the permit, abort before
/// any TCP probe connection, disconnect `wlan0`, keep `wlan9` untouched, and save 0 devices.
#[tokio::test]
async fn r3b_repro_b1_setup_independent_monitor_revokes_without_manual_assess() {
    let _log_lock = test_global_logger_lock().lock().await;
    let dir = temp_dir("setup-monitor");
    seed_creds(&dir);

    let vc_srv = MockVc500wServer::start("SYNTH-R3B-SETUP", "CZ-1004", false).await;
    let (proxy_port, tcp_accepts, proxy_handle) = start_counting_tcp_proxy(vc_srv.tcp_port).await;

    let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "位置权限关闭".into(),
    )));
    mock.add_ap(
        MockWifiAp::brother_vc500w(1, "8830").with_loopback_endpoints(Some(proxy_port), None, None),
    );
    let connect_started = Arc::new(Notify::new());
    let connect_release = Arc::new(Notify::new());
    mock.set_connect_gate(Some((connect_started.clone(), connect_release.clone())));

    let connect_waiter = connect_started.notified();
    tokio::pin!(connect_waiter);
    connect_waiter.as_mut().enable();

    let mut io = NonTtyIo::new();
    let setup_fut = run_setup_with(
        SetupOptions {
            state_dir: dir.clone(),
            allow_insecure_lan: true,
            no_service: true,
            add_wifi_ssid: Some("Brother VC-500W 8830".into()),
            ..SetupOptions::default()
        },
        SetupContext {
            usb: Arc::new(MockUsbBackend::new()),
            bt: Arc::new(UnsupportedBtClassicBackend),
            ble: Arc::new(UnsupportedBleBackend),
            wifi: Arc::new(mock.clone()),
            wifi_uplink_hint: Some(hint),
        },
        &mut io,
        &NoopSvc,
    );

    let driver_fut = async {
        timeout(Duration::from_secs(3), connect_waiter)
            .await
            .expect("setup add-by-SSID should reach connect gate");

        let inspects_before_switch = count_inspects(&mock);
        // Switch host to pure wireless WITHOUT calling `assess_host()` manually!
        mock.add_nic(MockWifiNic::primary_wifi_uplink(
            9,
            "OfficeWiFi",
            Ipv4Addr::new(203, 0, 113, 25),
        ));
        mock.set_primary_uplink(PrimaryUplinkKind::Wireless);

        // Wait 5.5s (slightly beyond DEFAULT_UPLINK_CHECK_INTERVAL = 5s) then release the connect
        // gate in case setup lacked a monitor (reproducing the exact recheck failure mode).
        tokio::time::sleep(Duration::from_millis(5500)).await;
        let inspects_after_wait = count_inspects(&mock);
        connect_release.notify_waiters();
        (inspects_before_switch, inspects_after_wait)
    };

    let (setup_res, (inspects_before_switch, inspects_after_wait)) =
        tokio::join!(setup_fut, driver_fut);

    proxy_handle.abort();

    assert!(
        inspects_after_wait > inspects_before_switch,
        "setup MUST run independent periodic uplink checks (before={inspects_before_switch}, after={inspects_after_wait})"
    );
    assert!(
        setup_res.is_err(),
        "setup add-by-SSID MUST fail when uplink flips to wireless mid-connect, got: {setup_res:?}"
    );
    assert_eq!(
        tcp_accepts.load(Ordering::SeqCst),
        0,
        "revoked setup add-by-SSID MUST NOT open any TCP probe connections"
    );
    let saved_count = SelectedDevicesStore::open(&dir)
        .map(|s| s.entries().len())
        .unwrap_or(0);
    assert_eq!(saved_count, 0, "revoked setup MUST save 0 selected devices");
    assert!(mock.all_nics_clean(), "secondary NIC must be clean");
    assert!(
        !mock.nic_snapshot("wlan9").unwrap().touched_by_agent,
        "protected primary NIC wlan9 must stay untouched"
    );

    set_global_logger(None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Blocking #1 repro 2 (Requirement 6): when revocation occurs AFTER probe succeeds and BEFORE
/// disconnect completes, `verify_wifi_device_without_saving`, `auto_verify_selected_wifi_candidate`,
/// and `set_wifi_credential(verify=true)` MUST all fail / reject and MUST NOT confirm or persist.
#[tokio::test]
async fn r3b_repro_b1_revocation_during_post_probe_disconnect_must_not_confirm() {
    let vc_srv = MockVc500wServer::start("SYNTH-R3B-POSTPROBE", "CZ-1004", false).await;

    // --- Case A: `verify_wifi_device_without_saving` ---
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        mock.add_ap(
            MockWifiAp::brother_vc500w(1, "8831").with_loopback_endpoints(
                Some(vc_srv.tcp_port),
                None,
                None,
            ),
        );
        let disc_started = Arc::new(Notify::new());
        let disc_release = Arc::new(Notify::new());
        mock.set_disconnect_gate(Some((disc_started.clone(), disc_release.clone())));

        let mgr = build_manager(mock.clone(), hint);
        let task = {
            let mgr = mgr.clone();
            tokio::spawn(async move {
                mgr.verify_wifi_device_without_saving("Brother VC-500W 8831", Some("VC-500W"), None)
                    .await
            })
        };

        // Wait until probe succeeded and teardown entered backend disconnect.
        timeout(Duration::from_secs(3), disc_started.notified())
            .await
            .expect("verify should reach post-probe disconnect");

        // Switch to wireless and revoke permit BEFORE disconnect completes.
        mock.add_nic(MockWifiNic::primary_wifi_uplink(
            9,
            "OfficeWiFi",
            Ipv4Addr::new(203, 0, 113, 30),
        ));
        mock.set_primary_uplink(PrimaryUplinkKind::Wireless);
        let _ = mgr.wifi_pool().assess_host().await;
        disc_release.notify_waiters();

        let res = timeout(Duration::from_secs(3), task)
            .await
            .expect("verify task should complete")
            .unwrap();
        assert!(
            res.is_err(),
            "verify_wifi_device_without_saving MUST NOT report success when revoked during post-probe disconnect"
        );
    }

    // --- Case B: `auto_verify_selected_wifi_candidate` ---
    {
        let dir = temp_dir("postprobe-autoverify");
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let ssid = "Brother VC-500W 8832";
        let ap = MockWifiAp::brother_vc500w(1, "8832").with_loopback_endpoints(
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

        let scan = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(scan.ok);

        let disc_started = Arc::new(Notify::new());
        let disc_release = Arc::new(Notify::new());
        mock.set_disconnect_gate(Some((disc_started.clone(), disc_release.clone())));

        let task = {
            let mgr = mgr.clone();
            let dk = dev_key.clone();
            tokio::spawn(async move { mgr.auto_verify_selected_wifi_candidate(&dk).await })
        };

        timeout(Duration::from_secs(3), disc_started.notified())
            .await
            .expect("auto_verify should reach post-probe disconnect");

        mock.add_nic(MockWifiNic::primary_wifi_uplink(
            9,
            "OfficeWiFi",
            Ipv4Addr::new(203, 0, 113, 31),
        ));
        mock.set_primary_uplink(PrimaryUplinkKind::Wireless);
        let _ = mgr.wifi_pool().assess_host().await;
        disc_release.notify_waiters();

        let outcome = timeout(Duration::from_secs(3), task)
            .await
            .expect("auto_verify task should complete")
            .unwrap();
        assert!(
            matches!(outcome, AutoVerifyOutcome::PermitRevoked),
            "auto_verify MUST return PermitRevoked when revoked during post-probe disconnect, got {:?}",
            std::mem::discriminant(&outcome)
        );
        let ident = mgr
            .wifi_state()
            .lock()
            .unwrap()
            .get_identified(&dev_key)
            .unwrap();
        assert_eq!(
            ident.confidence,
            IdentificationConfidence::Candidate,
            "device MUST NOT be promoted to Confirmed when revoked during post-probe disconnect"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- Case C: `wifi_set_credential(verify=true)` mid-connect revocation never persists ---
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let ssid = "Brother VC-500W 8833";
        let ap = MockWifiAp::brother_vc500w(1, "8833").with_loopback_endpoints(
            Some(vc_srv.tcp_port),
            None,
            None,
        );
        let dev_key =
            lp_agent_proto::build_wifi_direct_device_key(ap.bssid.as_deref(), &ap.ssid).unwrap();
        mock.add_ap(ap);
        let mgr = build_manager(mock.clone(), hint);
        assert!(
            mgr.wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await
            .ok
        );

        let conn_started = Arc::new(Notify::new());
        let conn_release = Arc::new(Notify::new());
        mock.set_connect_gate(Some((conn_started.clone(), conn_release.clone())));
        let mon = mgr
            .spawn_wifi_uplink_monitor(Duration::from_millis(40))
            .expect("wifi monitor should spawn");

        let task = {
            let mgr = mgr.clone();
            let dk = dev_key.clone();
            tokio::spawn(async move {
                mgr.wifi_set_credential(&WifiSetCredentialRequest {
                    device_key: dk,
                    ssid: ssid.into(),
                    password: lp_agent_proto::SecretPassphrase::new("testpass1234"),
                    verify: true,
                    model: Some("VC-500W".into()),
                    adapter: None,
                })
                .await
            })
        };

        timeout(Duration::from_secs(3), conn_started.notified())
            .await
            .expect("set_credential(verify=true) should reach connect gate");

        mock.add_nic(MockWifiNic::primary_wifi_uplink(
            9,
            "OfficeWiFi",
            Ipv4Addr::new(203, 0, 113, 32),
        ));
        mock.set_primary_uplink(PrimaryUplinkKind::Wireless);

        let set_res = timeout(Duration::from_secs(3), task)
            .await
            .expect("revoked set_credential(verify=true) must abort promptly")
            .unwrap();
        mon.stop().await;
        assert!(
            !set_res.ok,
            "revoked set_credential(verify=true) MUST NOT report ok"
        );
        assert!(
            mgr.wifi_pool().secrets().get(&dev_key).unwrap().is_none(),
            "revoked set_credential(verify=true) MUST NOT persist passphrase"
        );
    }
}

/// Path 3 (stale Wired permit flipped before teardown): When the pool still caches an earlier
/// `Wired` permit, `shutdown_wifi()` MUST refresh the permit BEFORE `disconnect_all_and_restore()`
/// so a newly protected uplink NIC is never disconnected, `recover_leftover_state()` is skipped,
/// and only non-protected agent-managed secondary NICs are cleanly disconnected.
#[tokio::test]
async fn p3_shutdown_wifi_refreshes_stale_wired_permit_before_teardown() {
    let vc_rule = CatalogStore::embedded()
        .current()
        .models
        .into_iter()
        .find(|m| m.model == "VC-500W")
        .and_then(|m| m.wifi_direct)
        .expect("VC-500W rule");

    // Case A: wlan0 holds a sticky lease under Wired; before shutdown, wlan0 becomes protected
    // primary wireless uplink and wlan1 has leftover dirty state.
    let (mock_a, hint_a) = MockWifiDirectBackend::with_wired_uplink_and_secondary(2);
    mock_a.add_ap(MockWifiAp::brother_vc500w(1, "8830"));
    mock_a.set_leftover_dirty_state("wlan1", true);
    let mgr_a = build_manager(mock_a.clone(), hint_a);
    let g_a = mgr_a
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: "020000020001",
            ssid: "Brother VC-500W 8830",
            bssid: None,
            security: WifiSecurityKind::Open,
            catalog_rule: Some(&vc_rule),
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(5)),
        })
        .await
        .unwrap();
    assert_eq!(g_a.lease().nic_id, "wlan0");
    g_a.finish().await;

    // Flip host state WITHOUT calling assess_host() — cached permit is still stale Wired!
    let inspects_before = mock_a.inspect_count();
    mock_a.set_nic_primary_uplink("wlan0", true);
    mock_a.set_primary_uplink(PrimaryUplinkKind::Wireless);

    mgr_a.shutdown_wifi().await;

    assert!(
        mock_a.inspect_count() > inspects_before,
        "shutdown_wifi must refresh host/uplink evidence before teardown"
    );
    assert_eq!(
        mock_a.disconnect_count_for_nic("wlan0"),
        0,
        "shutdown_wifi must NOT disconnect newly protected primary NIC wlan0"
    );
    assert!(
        mock_a.nic_snapshot("wlan1").unwrap().leftover_dirty_state,
        "shutdown_wifi must NOT invoke recover_leftover_state when refreshed uplink is wireless"
    );
    assert!(
        !mock_a
            .events()
            .iter()
            .any(|e| matches!(e, MockWifiEvent::RecoverLeftoverState)),
        "RecoverLeftoverState must not be called after refresh reveals wireless uplink"
    );

    // Case B: wlan0 holds a sticky lease; before shutdown, wlan9 becomes protected primary wireless
    // uplink while wlan0 remains a non-protected secondary NIC -> wlan0 IS safely disconnected,
    // protected wlan9 stays untouched, and RecoverLeftoverState is NOT called.
    let (mock_b, hint_b) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_b.add_ap(MockWifiAp::brother_vc500w(1, "8831"));
    let mgr_b = build_manager(mock_b.clone(), hint_b);
    let g_b = mgr_b
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: "020000020001",
            ssid: "Brother VC-500W 8831",
            bssid: None,
            security: WifiSecurityKind::Open,
            catalog_rule: Some(&vc_rule),
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(5)),
        })
        .await
        .unwrap();
    g_b.finish().await;

    mock_b.add_nic(MockWifiNic::primary_wifi_uplink(
        9,
        "OfficeWiFi",
        Ipv4Addr::new(203, 0, 113, 30),
    ));
    mock_b.set_primary_uplink(PrimaryUplinkKind::Wireless);

    mgr_b.shutdown_wifi().await;

    assert_eq!(
        mock_b.disconnect_count_for_nic("wlan0"),
        1,
        "non-protected agent-managed secondary NIC wlan0 must still disconnect cleanly"
    );
    assert!(
        !mock_b.nic_snapshot("wlan9").unwrap().touched_by_agent,
        "protected primary NIC wlan9 must stay untouched"
    );
    assert!(
        !mock_b
            .events()
            .iter()
            .any(|e| matches!(e, MockWifiEvent::RecoverLeftoverState)),
        "RecoverLeftoverState must not run under wireless uplink"
    );
}
