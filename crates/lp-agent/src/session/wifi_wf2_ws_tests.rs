//! WebSocket session regression tests for WF2 fixes (W-14 WS startup, W-15 preemption & idle
//! timeout disconnect events, W-17 catalog refresh over WS, and W-11 non-blocking background
//! scans).

use super::mocks::{MockBrotherConfig, MockBrotherServer, fast_wifi_config};
use crate::{
    catalog::CatalogStore,
    client::{ClientConfig, ClientStopReason, PlatformClient},
    session::{DeviceManager, SessionConfig},
    state::{WriteJournal, unix_now},
    usb::mock::MockUsbBackend,
    wifi::{
        UplinkHint,
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::WifiConnectionPool,
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    },
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    AgentHello, DeviceEventKind, DeviceProbeRequest, Envelope, MessageBody,
    PROTOCOL_FEATURE_WIFI_DIRECT, PROTOCOL_VERSION, PlatformWelcome, SecretPassphrase,
    TransportKind, WS_SUBPROTOCOL,
};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    time::timeout,
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request as ServerReq, Response as ServerResp},
        http::HeaderValue,
    },
};

enum ServerCmd {
    Send(Box<Envelope>),
    Ping(Vec<u8>),
}

struct Wf2WsSession {
    #[allow(dead_code)]
    hello: AgentHello,
    inbound_rx: mpsc::UnboundedReceiver<Envelope>,
    pong_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    cmd_tx: mpsc::UnboundedSender<ServerCmd>,
}

struct Wf2WsServer {
    addr: SocketAddr,
    #[allow(dead_code)]
    http_body: Arc<Mutex<Option<Vec<u8>>>>,
    sessions_rx: mpsc::UnboundedReceiver<Wf2WsSession>,
}

async fn spawn_wf2_ws_server(catalog_hash: String) -> Wf2WsServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let http_body: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let (sessions_tx, sessions_rx) = mpsc::unbounded_channel();
    let http_bg = http_body.clone();

    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let http_bg = http_bg.clone();
            let sessions_tx = sessions_tx.clone();
            let catalog_hash = catalog_hash.clone();
            tokio::spawn(async move {
                let mut peek = [0u8; 1024];
                let Ok(n) = stream.peek(&mut peek).await else {
                    return;
                };
                let head = String::from_utf8_lossy(&peek[..n]).to_ascii_lowercase();
                if head.contains("upgrade: websocket") {
                    serve_wf2_ws(stream, catalog_hash, sessions_tx).await;
                } else {
                    serve_wf2_http(&mut stream, http_bg).await;
                }
            });
        }
    });

    Wf2WsServer {
        addr,
        http_body,
        sessions_rx,
    }
}

async fn serve_wf2_http(stream: &mut TcpStream, http_body: Arc<Mutex<Option<Vec<u8>>>>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        let Ok(n) = stream.read(&mut tmp).await else {
            return;
        };
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let body = http_body.lock().unwrap().clone();
    let resp = match body {
        Some(bytes) => {
            let mut r = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .into_bytes();
            r.extend_from_slice(&bytes);
            r
        }
        None => {
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        }
    };
    let _ = stream.write_all(&resp).await;
    let _ = stream.flush().await;
}

async fn serve_wf2_ws(
    stream: TcpStream,
    catalog_hash: String,
    sessions_tx: mpsc::UnboundedSender<Wf2WsSession>,
) {
    #[allow(clippy::result_large_err)]
    let callback = |_req: &ServerReq, mut resp: ServerResp| -> Result<ServerResp, ErrorResponse> {
        resp.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static(WS_SUBPROTOCOL),
        );
        Ok(resp)
    };
    let Ok(mut ws) = accept_hdr_async(stream, callback).await else {
        return;
    };

    let hello_env = loop {
        match ws.next().await {
            Some(Ok(Message::Text(txt))) => {
                if let Ok(env) = serde_json::from_str::<Envelope>(txt.as_str()) {
                    break env;
                }
            }
            Some(Ok(Message::Ping(p))) => {
                let _ = ws.send(Message::Pong(p)).await;
            }
            _ => return,
        }
    };
    let MessageBody::AgentHello(hello) = hello_env.payload else {
        return;
    };

    let welcome = Envelope::new(
        hello_env.req_id,
        unix_now(),
        MessageBody::PlatformWelcome(PlatformWelcome {
            negotiated_version: PROTOCOL_VERSION,
            agent_id: "agent-wf2-ws".into(),
            heartbeat_secs: 30,
            idle_timeout_secs: 60,
            catalog_hash,
            min_recommended_agent_version: None,
            latest_agent_version: None,
            features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.to_owned()],
        }),
    );
    if ws
        .send(Message::Text(
            serde_json::to_string(&welcome).unwrap().into(),
        ))
        .await
        .is_err()
    {
        return;
    }

    let (inbound_tx, inbound_rx) = mpsc::unbounded_channel();
    let (pong_tx, pong_rx) = mpsc::unbounded_channel();
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
    let _ = sessions_tx.send(Wf2WsSession {
        hello,
        inbound_rx,
        pong_rx,
        cmd_tx,
    });

    let (mut sink, mut rx) = ws.split();
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(ServerCmd::Send(env)) => {
                        let txt = serde_json::to_string(&env).unwrap();
                        if sink.send(Message::Text(txt.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(ServerCmd::Ping(payload)) => {
                        if sink.send(Message::Ping(payload.into())).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            msg = rx.next() => {
                match msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(env) = serde_json::from_str::<Envelope>(txt.as_str()) {
                            let _ = inbound_tx.send(env);
                        }
                    }
                    Some(Ok(Message::Ping(p))) => {
                        let _ = sink.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Pong(p))) => {
                        let _ = pong_tx.send(p.to_vec());
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
    }
}

fn ws_client_config(addr: SocketAddr) -> ClientConfig {
    ClientConfig {
        server_url: format!("http://{addr}"),
        ws_path: None,
        agent_id: "agent-wf2-ws".into(),
        agent_token: "synth-wf2-ws-token".into(),
        ca_cert_path: None,
        allow_insecure_lan: true,
        hostname: "wf2-test-host".into(),
        handshake_timeout: Duration::from_secs(5),
        payload_timeout: Duration::from_secs(5),
        backoff_base: Duration::from_millis(40),
        backoff_cap: Duration::from_millis(100),
        heartbeat_override: Some(Duration::from_secs(30)),
        idle_timeout_override: Some(Duration::from_secs(60)),
        uninstall_drain_timeout: Duration::from_secs(5),
        bt_poll_interval: Duration::from_secs(30),
        wifi_uplink_check_interval: Duration::from_secs(5),
    }
}

async fn recv_env_matching<F>(rx: &mut mpsc::UnboundedReceiver<Envelope>, mut pred: F) -> Envelope
where
    F: FnMut(&Envelope) -> bool,
{
    timeout(Duration::from_secs(4), async {
        while let Some(env) = rx.recv().await {
            if pred(&env) {
                return env;
            }
        }
        panic!("WS inbound channel closed before matching envelope arrived");
    })
    .await
    .expect("timed out waiting for expected WS envelope")
}

fn build_manager_with_config(
    mock_wifi: MockWifiDirectBackend,
    hint: UplinkHint,
    secrets: Arc<WifiSecretStore>,
    cfg: WifiDirectConfig,
) -> DeviceManager {
    let pool = WifiConnectionPool::new(Arc::new(mock_wifi), secrets, cfg, hint);
    DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_pool(pool, true)
}

/// W-15: When a device is preempted by another printer on the same secondary NIC OR disconnected
/// by sticky idle timeout, the agent must IMMEDIATELY push `AgentDeviceEvent::Updated` with
/// `wifi_direct.connected == false` (without waiting for the 60 s periodic scan).
#[tokio::test]
async fn w15_preemption_and_idle_timeout_immediately_emit_disconnected_update() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let srv_a = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-W15-A".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_b = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-W15-B".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    let ap_a = MockWifiAp::brother_pt_p950nw(1, "15001")
        .with_passphrase("synth-w15-pass-a")
        .with_loopback_endpoints(Some(srv_a.tcp_port), None, Some(srv_a.snmp_port));
    let ap_b = MockWifiAp::brother_pt_p950nw(2, "15002")
        .with_passphrase("synth-w15-pass-b")
        .with_loopback_endpoints(Some(srv_b.tcp_port), None, Some(srv_b.snmp_port));
    mock_wifi.add_ap(ap_a.clone());
    mock_wifi.add_ap(ap_b.clone());

    let key_a = "020000020001".to_owned();
    let key_b = "020000020002".to_owned();
    let secrets = Arc::new(WifiSecretStore::in_memory());
    secrets
        .set(
            &key_a,
            &ap_a.ssid,
            SecretPassphrase::new("synth-w15-pass-a"),
        )
        .unwrap();
    secrets
        .set(
            &key_b,
            &ap_b.ssid,
            SecretPassphrase::new("synth-w15-pass-b"),
        )
        .unwrap();

    // Very short sticky idle timeout (250 ms) and long scan interval (60 s) so any disconnect
    // event MUST come immediately from pool notifications, never from periodic scan.
    let mut cfg = fast_wifi_config();
    cfg.idle_timeout = Duration::from_millis(250);
    cfg.scan_interval = Duration::from_secs(60);

    let mgr = build_manager_with_config(mock_wifi.clone(), hint, secrets, cfg);
    let mut ws_srv = spawn_wf2_ws_server(mgr.catalog().current_hash()).await;
    let client = PlatformClient::new(ws_client_config(ws_srv.addr), mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    let mut sess = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();

    // Wait for initial inventory so startup scan/hydration has completed.
    let _ = recv_env_matching(&mut sess.inbound_rx, |e| {
        matches!(e.payload, MessageBody::AgentInventory(_))
    })
    .await;

    // 1. Probe device A -> acquires wlan0 and becomes StickyIdle (connected=true).
    sess.cmd_tx
        .send(ServerCmd::Send(Box::new(Envelope::new(
            Some("probe-a".into()),
            unix_now(),
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: key_a.clone(),
                transport: TransportKind::WifiDirect,
                adapter: None,
                model: None,
                timeout_ms: Some(1_500),
                no_connect: false,
            }),
        ))))
        .unwrap();
    let _ = recv_env_matching(&mut sess.inbound_rx, |e| {
        matches!(
            &e.payload,
            MessageBody::AgentDeviceEvent(ev)
                if ev.device_key == key_a
                    && ev.kind == DeviceEventKind::Updated
                    && ev.device.as_ref().and_then(|d| d.wifi_direct.as_ref()).is_some_and(|w| w.connected)
        )
    })
    .await;

    // 2. Immediately probe device B -> preempts device A on the single NIC!
    //    MUST immediately receive Updated(connected=false) for A, then Updated(connected=true) for B.
    sess.cmd_tx
        .send(ServerCmd::Send(Box::new(Envelope::new(
            Some("probe-b".into()),
            unix_now(),
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: key_b.clone(),
                transport: TransportKind::WifiDirect,
                adapter: None,
                model: None,
                timeout_ms: Some(1_500),
                no_connect: false,
            }),
        ))))
        .unwrap();

    let mut saw_a_disconnected = false;
    let mut saw_b_connected = false;
    timeout(Duration::from_secs(3), async {
        while !(saw_a_disconnected && saw_b_connected) {
            let env = sess.inbound_rx.recv().await.expect("ws open");
            if let MessageBody::AgentDeviceEvent(ev) = env.payload
                && ev.kind == DeviceEventKind::Updated
                && let Some(wd) = ev.device.as_ref().and_then(|d| d.wifi_direct.as_ref())
            {
                if ev.device_key == key_a && !wd.connected {
                    saw_a_disconnected = true;
                }
                if ev.device_key == key_b && wd.connected {
                    saw_b_connected = true;
                }
            }
        }
    })
    .await
    .expect(
        "must immediately receive connected=false for preempted device A and connected=true for B",
    );

    // 3. Wait for B's 250 ms sticky idle timeout (with 60 s scan interval!) -> MUST immediately
    //    receive Updated(connected=false) for B!
    let b_idle_ev = timeout(Duration::from_secs(2), async {
        loop {
            let env = sess.inbound_rx.recv().await.expect("ws open");
            if let MessageBody::AgentDeviceEvent(ev) = env.payload
                && ev.kind == DeviceEventKind::Updated
                && ev.device_key == key_b
                && ev
                    .device
                    .as_ref()
                    .and_then(|d| d.wifi_direct.as_ref())
                    .is_some_and(|w| !w.connected)
            {
                return ev;
            }
        }
    })
    .await
    .expect("must immediately receive connected=false for B when sticky idle timeout expires");
    assert_eq!(b_idle_ev.device_key, key_b);
    assert!(!b_idle_ev.device.unwrap().wifi_direct.unwrap().connected);

    let _ = shutdown_tx.send(true);
    let reason = timeout(Duration::from_secs(5), client_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
    assert!(mock_wifi.all_nics_clean());
}

/// W-11: Background Wi-Fi scans must NOT block the WS main loop (heartbeat Ping/Pong and manual
/// requests must respond immediately while a scan is in flight), must enforce a re-entrancy guard
/// when periodic ticks overlap an active scan, and must deliver results back over the channel.
#[tokio::test]
async fn w11_background_scan_does_not_block_heartbeat_or_manual_rpc_and_prevents_reentrancy() {
    use lp_agent_proto::{WifiDirectHostStatus, WifiDisconnectRequest};
    use tokio::sync::Notify;

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_pt_p950nw(1, "11001"));
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    mock_wifi.set_scan_gate(Some((started.clone(), release.clone())));

    let mut cfg = fast_wifi_config();
    // Short periodic scan interval (60 ms) to verify re-entrancy guard skips overlapping triggers.
    cfg.scan_interval = Duration::from_millis(60);

    let mgr = build_manager_with_config(
        mock_wifi.clone(),
        hint,
        Arc::new(WifiSecretStore::in_memory()),
        cfg,
    );
    let mut ws_srv = spawn_wf2_ws_server(mgr.catalog().current_hash()).await;
    let client = PlatformClient::new(ws_client_config(ws_srv.addr), mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    let mut sess = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();

    // Startup background scan enters the gate and blocks there.
    timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("background startup scan should begin promptly");

    // 1. Capabilities and initial inventory must arrive immediately WITHOUT waiting for scan.
    let caps_env = timeout(Duration::from_millis(600), async {
        loop {
            let env = sess.inbound_rx.recv().await.expect("ws open");
            if matches!(env.payload, MessageBody::AgentCapabilities(_)) {
                return env;
            }
        }
    })
    .await
    .expect("AgentCapabilities must arrive while scan is blocked");
    if let MessageBody::AgentCapabilities(caps) = caps_env.payload {
        assert_eq!(caps.wifi_direct_status, Some(WifiDirectHostStatus::Ready));
    }

    // 2. Heartbeat Ping -> Pong must succeed promptly while scan is still blocked.
    sess.cmd_tx
        .send(ServerCmd::Ping(b"w11-hb-ping".to_vec()))
        .unwrap();
    let pong = timeout(Duration::from_millis(600), sess.pong_rx.recv())
        .await
        .expect("WS main loop must reply to Ping while scan is blocked")
        .unwrap();
    assert_eq!(pong, b"w11-hb-ping");

    // 3. A manual RPC (`wifi.disconnect`) must be processed promptly while scan is still blocked.
    sess.cmd_tx
        .send(ServerCmd::Send(Box::new(Envelope::new(
            Some("req-manual-disc".into()),
            unix_now(),
            MessageBody::WifiDisconnect(WifiDisconnectRequest {
                device_key: "020000020001".into(),
                adapter_id: None,
                ssid: "Brother VC-500W 1111".into(),
            }),
        ))))
        .unwrap();
    let disc_reply = timeout(Duration::from_millis(600), async {
        loop {
            let env = sess.inbound_rx.recv().await.expect("ws open");
            if env.req_id.as_deref() == Some("req-manual-disc") {
                return env;
            }
        }
    })
    .await
    .expect("manual RPC must reply while scan is blocked");
    assert!(matches!(
        disc_reply.payload,
        MessageBody::WifiDisconnectResult(ref r) if r.ok
    ));

    // 4. Re-entrancy guard: waiting > 2x scan_interval while scan is still blocked must NOT start
    //    a second scan.
    tokio::time::sleep(Duration::from_millis(180)).await;
    assert_eq!(
        mock_wifi.scan_count(),
        1,
        "re-entrancy guard must skip periodic scan while prior scan is still running"
    );

    // 5. Release the blocked scan -> scanned printer arrives via AgentDeviceEvent::Attached.
    mock_wifi.set_scan_gate(None);
    release.notify_waiters();
    let attached = recv_env_matching(&mut sess.inbound_rx, |e| {
        matches!(
            &e.payload,
            MessageBody::AgentDeviceEvent(ev)
                if ev.transport == TransportKind::WifiDirect
                    && ev.kind == DeviceEventKind::Attached
                    && ev.device_key == "020000020001"
        )
    })
    .await;
    assert!(matches!(attached.payload, MessageBody::AgentDeviceEvent(_)));

    let _ = shutdown_tx.send(true);
    let reason = timeout(Duration::from_secs(5), client_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
    assert!(mock_wifi.all_nics_clean());
}

/// W-11: Shutdown must promptly cancel an in-flight background scan and revert the NIC slot to Idle.
#[tokio::test]
async fn w11_shutdown_cancels_in_flight_background_scan_promptly() {
    use crate::wifi::pool::PoolSlotSummary;
    use tokio::sync::Notify;

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    mock_wifi.set_scan_gate(Some((started.clone(), release)));

    let mgr = build_manager_with_config(
        mock_wifi.clone(),
        hint,
        Arc::new(WifiSecretStore::in_memory()),
        fast_wifi_config(),
    );
    let mgr_check = mgr.clone();
    let mut ws_srv = spawn_wf2_ws_server(mgr.catalog().current_hash()).await;
    let client = PlatformClient::new(ws_client_config(ws_srv.addr), mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    let _sess = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(2), started.notified())
        .await
        .expect("background scan should start");

    // Never notify `release` — shutdown MUST abort the scan task immediately.
    let _ = shutdown_tx.send(true);
    let reason = timeout(Duration::from_secs(2), client_task)
        .await
        .expect("shutdown must cancel in-flight scan promptly without hanging")
        .unwrap()
        .unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
    assert_eq!(
        mgr_check.wifi_pool().slot_summaries().get("wlan0"),
        Some(&PoolSlotSummary::Idle),
        "aborted scan must revert NIC slot back to Idle"
    );
    assert!(mock_wifi.all_nics_clean());
}
