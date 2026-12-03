//! Regression tests for Blocker 8 unified shutdown draining and single-deadline flush bounding.

use super::*;
use crate::{
    catalog::CatalogStore, session::SessionConfig, state::WriteJournal, usb::mock::MockUsbBackend,
};
use futures_util::Sink;
use lp_agent_proto::{JobOutcome, JobResult};
use std::{
    pin::Pin,
    task::{Context, Poll},
};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

struct AlwaysPendingSink;

impl Sink<Message> for AlwaysPendingSink {
    type Error = WsError;

    fn poll_ready(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Pending
    }

    fn start_send(self: Pin<&mut Self>, _item: Message) -> Result<(), Self::Error> {
        Ok(())
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Pending
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Pending
    }
}

#[tokio::test]
async fn b8_shutdown_during_ws_connect_still_drains_active_writes() {
    // Bind a TCP listener that accepts connections and stalls forever without WS upgrade.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _accept_task = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);
        }
    });

    let usb = Arc::new(MockUsbBackend::new());
    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    );
    let write_guard = mgr.enter_write_activity();
    assert_eq!(mgr.active_write_count(), 1);

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "agt-b8-connect".into(),
        agent_token: "tok-b8-connect".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: true,
    });
    cfg.handshake_timeout = Duration::from_secs(5);
    cfg.uninstall_drain_timeout = Duration::from_secs(2);

    let client = PlatformClient::new(cfg, mgr.clone()).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Trigger shutdown while WS connect is pending, and finish the active write 180ms later.
    let write_finished = Arc::new(AtomicBool::new(false));
    let wf = write_finished.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        let _ = shutdown_tx.send(true);
        tokio::time::sleep(Duration::from_millis(180)).await;
        drop(write_guard);
        wf.store(true, Ordering::Release);
    });

    let reason = client.run(shutdown_rx).await.unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
    assert!(
        write_finished.load(Ordering::Acquire),
        "shutdown during WS connect must wait for active writes to drain before returning"
    );
    assert_eq!(mgr.active_write_count(), 0);
}

#[tokio::test]
async fn b8_drain_active_writes_and_flush_bounds_stalled_ws_sink_within_single_deadline() {
    let usb = Arc::new(MockUsbBackend::new());
    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    );
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Envelope>();
    let _ = out_tx.send(Envelope::new(
        Some("req-1".into()),
        unix_now(),
        MessageBody::JobResult(JobResult {
            job_id: "job-b8-stalled".into(),
            device_key: "dev-1".into(),
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    ));

    let mut sink = AlwaysPendingSink;
    let started = Instant::now();
    let res = tokio::time::timeout(
        Duration::from_millis(600),
        ws_helpers::drain_active_writes_and_flush(
            &mgr,
            Duration::from_millis(150),
            &mut out_rx,
            &mut sink,
        ),
    )
    .await;
    assert!(
        res.is_ok(),
        "drain_active_writes_and_flush hung past deadline when WS sink stalled (elapsed={:?})",
        started.elapsed()
    );
    assert!(
        started.elapsed() < Duration::from_millis(450),
        "single drain deadline should bound stalled flush promptly, elapsed={:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn b8_shutdown_drain_timeout_still_runs_shutdown_wifi_before_stopping_monitor() {
    use crate::wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::{WifiAcquirePurpose, WifiAcquireRequest},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    };
    use lp_agent_proto::WifiSecurityKind;

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let ap = MockWifiAp::brother_vc500w(1, "8891");
    let ssid = ap.ssid.clone();
    let bssid = ap.bssid.clone();
    let dev_key = lp_agent_proto::build_wifi_direct_device_key(bssid.as_deref(), &ssid).unwrap();
    mock_wifi.add_ap(ap);

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi.clone()),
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

    // Establish a sticky secondary-NIC connection BEFORE shutdown.
    let lease = mgr
        .wifi_pool()
        .acquire(WifiAcquireRequest {
            device_key: &dev_key,
            ssid: &ssid,
            bssid: bssid.as_deref(),
            security: WifiSecurityKind::Open,
            catalog_rule: None,
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: None,
        })
        .await
        .expect("acquire sticky wifi lease");
    lease.finish().await;
    assert!(
        !mock_wifi.all_nics_clean(),
        "secondary NIC should hold sticky connection before shutdown"
    );

    // Hold a stalled active write past the short drain timeout so drain MUST time out.
    let _stalled_write = mgr.enter_write_activity();

    // Bind a TCP listener that stalls WS upgrade so shutdown enters the ws_connect drain path.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _accept_task = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);
        }
    });

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "agt-b8-timeout".into(),
        agent_token: "tok-b8-timeout".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: true,
    });
    cfg.handshake_timeout = Duration::from_secs(5);
    cfg.wifi_uplink_check_interval = Duration::from_millis(30);
    cfg.uninstall_drain_timeout = Duration::from_millis(160);

    let client = PlatformClient::new(cfg, mgr.clone()).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let inspects_before = mock_wifi.inspect_count();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(40)).await;
        let _ = shutdown_tx.send(true);
    });

    let started = Instant::now();
    let reason = tokio::time::timeout(Duration::from_secs(3), client.run(shutdown_rx))
        .await
        .expect("shutdown with timed-out drain must finish promptly")
        .unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
    assert!(
        started.elapsed() >= Duration::from_millis(160),
        "must wait up to the drain deadline before giving up"
    );
    assert!(
        mock_wifi.inspect_count() > inspects_before + 1,
        "uplink monitor must stay alive through the drain window"
    );
    assert!(
        mock_wifi.all_nics_clean(),
        "even when drain times out, shutdown_wifi() MUST run before stopping the uplink monitor"
    );
}

struct BlockingBtEnumBackend {
    entered: Arc<tokio::sync::Notify>,
}

impl crate::bt::BtClassicBackend for BlockingBtEnumBackend {
    fn enumerate_adapters<'a>(
        &'a self,
    ) -> crate::bt::BtFuture<'a, crate::bt::BtResult<Vec<crate::bt::BtAdapterInfo>>> {
        Box::pin(async move {
            Ok(vec![crate::bt::BtAdapterInfo {
                adapter_id: "hci0".into(),
                address: Some("02:00:00:00:00:01".into()),
                powered: true,
            }])
        })
    }

    fn enumerate_paired<'a>(
        &'a self,
    ) -> crate::bt::BtFuture<'a, crate::bt::BtResult<Vec<crate::bt::BtClassicDeviceSummary>>> {
        let entered = self.entered.clone();
        Box::pin(async move {
            entered.notify_one();
            std::future::pending().await
        })
    }

    fn connect<'a>(
        &'a self,
        _device_key: &'a str,
        _opts: crate::bt::BtConnectOptions,
    ) -> crate::bt::BtFuture<'a, crate::bt::BtResult<Box<dyn crate::channel::ByteChannel>>> {
        Box::pin(async move { Err(crate::channel::ChannelError::NotFound) })
    }
}

#[tokio::test]
async fn r3_shutdown_abandons_blocked_bt_enumeration_within_single_budget() {
    use lp_agent_proto::{PlatformWelcome, WS_SUBPROTOCOL};
    use tokio_tungstenite::{
        accept_hdr_async,
        tungstenite::handshake::server::{Request, Response},
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        #[allow(clippy::result_large_err)]
        let Ok(mut ws) = accept_hdr_async(stream, |_req: &Request, mut resp: Response| {
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(WS_SUBPROTOCOL),
            );
            Ok(resp)
        })
        .await
        else {
            return;
        };
        // Read agent.hello and reply with platform.welcome so session enters initial inventory().
        let _ = ws.next().await;
        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: PROTOCOL_VERSION,
                agent_id: "agt-r3-bt-stall".into(),
                heartbeat_secs: 30,
                idle_timeout_secs: 90,
                catalog_hash: String::new(),
                min_recommended_agent_version: None,
                latest_agent_version: None,
                features: vec![],
            }),
        );
        let _ = ws
            .send(Message::Text(
                serde_json::to_string(&welcome).unwrap().into(),
            ))
            .await;
        while let Some(Ok(_)) = ws.next().await {}
    });

    let entered_bt = Arc::new(tokio::sync::Notify::new());
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_bluetooth(Arc::new(BlockingBtEnumBackend {
        entered: entered_bt.clone(),
    }));

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "agt-r3-bt-stall".into(),
        agent_token: "tok-r3-bt-stall".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: true,
    });
    cfg.handshake_timeout = Duration::from_secs(5);
    cfg.uninstall_drain_timeout = Duration::from_millis(75);

    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let run_handle = tokio::spawn(async move { client.run(shutdown_rx).await });
    tokio::time::timeout(Duration::from_secs(3), entered_bt.notified())
        .await
        .expect("session must enter blocked BT enumeration inside initial inventory()");

    let triggered_at = Instant::now();
    let _ = shutdown_tx.send(true);
    let outcome = tokio::time::timeout(Duration::from_millis(280), run_handle)
        .await
        .expect("blocked BT enumeration MUST be abandoned within the 75ms shutdown budget")
        .unwrap()
        .unwrap();
    assert_eq!(outcome, ClientStopReason::Shutdown);
    assert!(
        triggered_at.elapsed() < Duration::from_millis(250),
        "shutdown should exit promptly without waiting on stalled BT enum, elapsed={:?}",
        triggered_at.elapsed()
    );
}

#[tokio::test]
async fn r3_handshake_agent_removed_drains_once_without_double_timeout() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let _server = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;
            let _ = stream
                .write_all(
                    b"HTTP/1.1 410 Gone\r\nX-Agent-Error: agent_removed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            let _ = stream.shutdown().await;
        }
    });

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    );
    // Keep one active write alive past the 120ms budget so draining hits the deadline once.
    let _stalled_write = mgr.enter_write_activity();

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "agt-r3-removed".into(),
        agent_token: "tok-r3-removed".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: true,
    });
    cfg.handshake_timeout = Duration::from_secs(5);
    cfg.uninstall_drain_timeout = Duration::from_millis(120);

    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (_shutdown_tx, shutdown_rx) = watch::channel(false);

    let started = Instant::now();
    let reason = client.run(shutdown_rx).await.unwrap();
    let elapsed = started.elapsed();
    assert!(
        matches!(reason, ClientStopReason::UninstallRequested(_)),
        "got {reason:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(105),
        "must drain for the single 120ms budget, elapsed={elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(215),
        "must NOT double-wait (~240ms) across inner + outer drain, elapsed={elapsed:?}"
    );
}

/// Verifies that shutdown propagates the three-state `WifiCleanupStatus` faithfully: when a
/// secondary NIC has leftover dirty state under wireless uplink, `run_with_outcome()` and
/// `last_wifi_cleanup_status()` report `PendingCleanup` (NEVER `Cleaned`), while preserving the
/// strict order (drain -> `shutdown_wifi()` -> `monitor.stop()`) with zero unsafe NIC writes.
#[tokio::test]
async fn r3_shutdown_propagates_pending_wifi_cleanup_status_without_claiming_cleaned() {
    use crate::wifi::{
        WifiCleanupStatus,
        mock::{MockWifiDirectBackend, MockWifiEvent},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    };

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wifi_uplink_and_secondary(1);
    mock_wifi.set_leftover_dirty_state("wlan1", true);

    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi.clone()),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(3),
            scan_timeout: Duration::from_secs(2),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
    );
    mgr.set_wifi_uplink_hint(hint);

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: "http://127.0.0.1:1".into(),
        agent_id: "agt-r3-pending-cleanup".into(),
        agent_token: "tok-r3-pending-cleanup".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: true,
    });
    cfg.uninstall_drain_timeout = Duration::from_millis(120);

    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(true);
    let _ = shutdown_tx;

    let outcome = client.run_with_outcome(shutdown_rx).await.unwrap();
    assert_eq!(outcome.reason, ClientStopReason::Shutdown);
    assert!(
        matches!(
            outcome.wifi_cleanup,
            WifiCleanupStatus::PendingCleanup { .. }
        ),
        "dirty secondary NIC under wireless uplink must report PendingCleanup, got {:?}",
        outcome.wifi_cleanup
    );
    assert_eq!(client.last_wifi_cleanup_status(), outcome.wifi_cleanup);
    assert!(
        mock_wifi
            .nic_snapshot("wlan1")
            .unwrap()
            .leftover_dirty_state,
        "leftover dirty state must be preserved for safe retry"
    );
    let nic_writes: Vec<_> = mock_wifi
        .events()
        .into_iter()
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
        nic_writes.is_empty(),
        "shutdown under wireless uplink must execute zero NIC writes, got {nic_writes:?}"
    );
}
