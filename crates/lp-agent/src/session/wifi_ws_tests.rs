//! WebSocket session lifecycle tests for Wi-Fi Direct via [`PlatformClient`]:
//! - Startup `recover_leftover_state()` cleanup before session loop
//! - `PROTOCOL_FEATURE_WIFI_DIRECT` negotiation (zero `wifi_direct` frames to old platforms)
//! - Inbound `wifi.scan`, `wifi.set_credential`, `wifi.disconnect`, `wifi.clear_credential` RPCs
//! - Mid-print platform WS drop -> local completion on secondary NIC -> `recent_outcomes` on reconnect
//! - Graceful shutdown `disconnect_all_and_restore()` leaving every secondary NIC clean.

use super::mocks::{
    MockBrotherConfig, MockBrotherServer, assert_primary_uplink_untouched, build_wifi_manager,
    sha256_hex,
};
use crate::{
    client::{ClientConfig, ClientStopReason, PlatformClient},
    state::unix_now,
    wifi::mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent},
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    AgentHello, BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, Envelope, JobDispatch,
    JobOutcome, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, PROTOCOL_VERSION, PlatformWelcome,
    SecretPassphrase, TransportKind, TransportPlan, WS_SUBPROTOCOL, WifiClearCredentialRequest,
    WifiDirectHostStatus, WifiDisconnectRequest, WifiScanRequest, WifiSetCredentialRequest,
};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Notify, mpsc, watch},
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

pub(super) struct WsServerHandle {
    pub(super) addr: SocketAddr,
    pub(super) payloads: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    /// Per-connection inbox channels delivered when a new WS session completes handshake.
    pub(super) sessions_rx: mpsc::UnboundedReceiver<ConnectedWsSession>,
}

pub(super) struct ConnectedWsSession {
    pub(super) hello: AgentHello,
    pub(super) inbound_rx: mpsc::UnboundedReceiver<Envelope>,
    pub(super) outbound_tx: mpsc::UnboundedSender<Option<Envelope>>, // None = force-drop TCP/WS
}

pub(super) async fn spawn_ws_test_server(
    advertise_wifi_direct: bool,
    catalog_hash: String,
) -> WsServerHandle {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let payloads: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
    let (sessions_tx, sessions_rx) = mpsc::unbounded_channel();

    let payloads_bg = payloads.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let payloads = payloads_bg.clone();
            let sessions_tx = sessions_tx.clone();
            let catalog_hash = catalog_hash.clone();
            tokio::spawn(async move {
                let mut peek = [0u8; 1024];
                let Ok(n) = stream.peek(&mut peek).await else {
                    return;
                };
                let head = String::from_utf8_lossy(&peek[..n]).to_ascii_lowercase();
                if head.contains("upgrade: websocket") {
                    serve_ws_conn(stream, advertise_wifi_direct, catalog_hash, sessions_tx).await;
                } else {
                    serve_http_payload(&mut stream, payloads).await;
                }
            });
        }
    });

    WsServerHandle {
        addr,
        payloads,
        sessions_rx,
    }
}

async fn serve_http_payload(
    stream: &mut TcpStream,
    payloads: Arc<Mutex<HashMap<String, Vec<u8>>>>,
) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let Ok(n) = stream.read(&mut tmp).await else {
            return;
        };
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let text = String::from_utf8_lossy(&buf[..header_end]);
    let path = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("");
    let body = payloads.lock().unwrap().get(path).cloned();
    let resp = match body {
        Some(bytes) => {
            let mut r = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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

async fn serve_ws_conn(
    stream: TcpStream,
    advertise_wifi_direct: bool,
    catalog_hash: String,
    sessions_tx: mpsc::UnboundedSender<ConnectedWsSession>,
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

    // Wait for `agent.hello`.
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

    let features = if advertise_wifi_direct && hello.supports_feature(PROTOCOL_FEATURE_WIFI_DIRECT)
    {
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.to_owned()]
    } else {
        Vec::new()
    };
    let welcome = Envelope::new(
        hello_env.req_id,
        unix_now(),
        MessageBody::PlatformWelcome(PlatformWelcome {
            negotiated_version: PROTOCOL_VERSION,
            agent_id: "agent-wifi-test".into(),
            heartbeat_secs: 30,
            idle_timeout_secs: 60,
            catalog_hash,
            min_recommended_agent_version: None,
            latest_agent_version: None,
            features,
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
    let (outbound_tx, mut outbound_rx) = mpsc::unbounded_channel::<Option<Envelope>>();
    let _ = sessions_tx.send(ConnectedWsSession {
        hello,
        inbound_rx,
        outbound_tx,
    });

    let (mut sink, mut rx) = ws.split();
    loop {
        tokio::select! {
            out = outbound_rx.recv() => {
                match out {
                    Some(Some(env)) => {
                        let txt = serde_json::to_string(&env).unwrap();
                        if sink.send(Message::Text(txt.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(None) | None => {
                        // Force-drop connection abruptly (simulating network loss).
                        drop(sink);
                        drop(rx);
                        return;
                    }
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
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
    }
}

pub(super) fn make_ws_client_config(addr: SocketAddr) -> ClientConfig {
    ClientConfig {
        server_url: format!("http://{addr}"),
        ws_path: None,
        agent_id: "agent-wifi-test".into(),
        agent_token: "test-token".into(),
        ca_cert_path: None,
        allow_insecure_lan: true,
        hostname: "test-host".into(),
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

pub(super) async fn recv_matching<F>(
    rx: &mut mpsc::UnboundedReceiver<Envelope>,
    mut pred: F,
) -> Envelope
where
    F: FnMut(&Envelope) -> bool,
{
    timeout(Duration::from_secs(5), async {
        while let Some(env) = rx.recv().await {
            if pred(&env) {
                return env;
            }
        }
        panic!("WS inbound stream ended before expected envelope arrived");
    })
    .await
    .expect("timed out waiting for expected WS envelope")
}

#[tokio::test]
async fn wifi_ws_disconnect_finishes_locally_and_reports_recent_outcomes_on_reconnect() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    // Simulate leftover crash state on wlan0 before startup.
    mock_wifi.set_leftover_dirty_state("wlan0", true);

    let gate = Arc::new(Notify::new());
    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-WS-01".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: Some(gate.clone()),
        parallel_barrier: None,
    })
    .await;
    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "50505")
            .with_passphrase("unit-ws-pass-01")
            .with_loopback_endpoints(Some(srv_pt.tcp_port), None, Some(srv_pt.snmp_port)),
    );

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    // Let PlatformClient control `wifi_feature_active` via handshake negotiation.
    mgr.set_wifi_feature_active(false);

    let mut ws_srv = spawn_ws_test_server(true, mgr.catalog().current_hash()).await;
    let payload = b"WS-LOCAL-FINISH-PAGE\x1a".to_vec();
    ws_srv
        .payloads
        .lock()
        .unwrap()
        .insert("/api/agent/jobs/ws-1/payload".into(), payload.clone());

    let client = PlatformClient::new(make_ws_client_config(ws_srv.addr), mgr.clone()).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    // Session 1 connects.
    let mut sess1 = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();

    // 1. Verify startup recovery ran & cleaned wlan0 before connecting.
    assert!(
        mock_wifi
            .events()
            .iter()
            .any(|e| matches!(e, MockWifiEvent::RecoverLeftoverState)),
        "startup crash recovery must run once on PlatformClient::run"
    );
    assert!(mock_wifi.all_nics_clean());

    // 2. Verify initial AgentHello advertises `wifi_direct` feature while omitting WifiDirect
    //    from pre-welcome transports/capabilities for old-platform safety.
    assert!(sess1.hello.supports_feature(PROTOCOL_FEATURE_WIFI_DIRECT));
    assert!(!sess1.hello.transports.contains(&TransportKind::WifiDirect));
    assert!(
        sess1
            .hello
            .capabilities
            .as_ref()
            .and_then(|c| c.wifi_direct_status)
            .is_none()
    );

    // 3. Post-welcome: client pushes AgentCapabilities (with WifiDirect Ready + max_concurrent=1)
    //    and AgentInventory containing the scanned PT-P950NW.
    let caps_env = recv_matching(&mut sess1.inbound_rx, |e| {
        matches!(e.payload, MessageBody::AgentCapabilities(_))
    })
    .await;
    if let MessageBody::AgentCapabilities(caps) = caps_env.payload {
        assert_eq!(caps.wifi_direct_status, Some(WifiDirectHostStatus::Ready));
        assert_eq!(
            caps.transport(TransportKind::WifiDirect)
                .and_then(|t| t.max_concurrent),
            Some(1)
        );
    }

    let inv_env = recv_matching(&mut sess1.inbound_rx, |e| {
        matches!(e.payload, MessageBody::AgentInventory(_))
    })
    .await;
    let inv_device_key = match inv_env.payload {
        MessageBody::AgentInventory(inv) => inv
            .devices
            .into_iter()
            .find(|d| d.transport == TransportKind::WifiDirect)
            .map(|d| d.device_key),
        _ => unreachable!(),
    };
    let device_key = match inv_device_key {
        Some(key) => key,
        None => {
            let ev_env = recv_matching(&mut sess1.inbound_rx, |e| {
                matches!(
                    &e.payload,
                    MessageBody::AgentDeviceEvent(ev)
                        if ev.transport == TransportKind::WifiDirect
                )
            })
            .await;
            match ev_env.payload {
                MessageBody::AgentDeviceEvent(ev) => ev.device_key,
                _ => unreachable!(),
            }
        }
    };

    // 4. Exercise `wifi.scan`, `wifi.set_credential` (verify=true), and `wifi.disconnect` over WS.
    sess1
        .outbound_tx
        .send(Some(Envelope::new(
            Some("req-scan".into()),
            unix_now(),
            MessageBody::WifiScan(WifiScanRequest {
                include_unrecognized: true,
            }),
        )))
        .unwrap();
    let scan_reply = recv_matching(&mut sess1.inbound_rx, |e| {
        e.req_id.as_deref() == Some("req-scan")
    })
    .await;
    assert!(matches!(
        scan_reply.payload,
        MessageBody::WifiScanResult(ref r) if r.ok && !r.devices.is_empty()
    ));

    sess1
        .outbound_tx
        .send(Some(Envelope::new(
            Some("req-cred".into()),
            unix_now(),
            MessageBody::WifiSetCredential(WifiSetCredentialRequest {
                device_key: device_key.clone(),
                ssid: "DIRECT-50505_PT-P950NW".into(),
                password: SecretPassphrase::new("unit-ws-pass-01"),
                adapter: None,
                model: None,
                verify: true,
            }),
        )))
        .unwrap();
    let cred_reply = recv_matching(&mut sess1.inbound_rx, |e| {
        e.req_id.as_deref() == Some("req-cred")
    })
    .await;
    assert!(matches!(
        cred_reply.payload,
        MessageBody::WifiSetCredentialResult(ref r)
            if r.ok && r.verified_serial.as_deref() == Some("SYNTH-WS-01")
    ));

    sess1
        .outbound_tx
        .send(Some(Envelope::new(
            Some("req-disc".into()),
            unix_now(),
            MessageBody::WifiDisconnect(WifiDisconnectRequest {
                device_key: device_key.clone(),
                adapter_id: None,
                ssid: "DIRECT-50505_PT-P950NW".into(),
            }),
        )))
        .unwrap();
    let disc_reply = recv_matching(&mut sess1.inbound_rx, |e| {
        e.req_id.as_deref() == Some("req-disc")
    })
    .await;
    assert!(matches!(
        disc_reply.payload,
        MessageBody::WifiDisconnectResult(ref r) if r.ok
    ));

    // 5. Dispatch print job over WS, wait until printer starts receiving bytes, DROP WS mid-print!
    let dispatch = JobDispatch {
        job_id: "job-ws-reconnect-1".into(),
        device_key: device_key.clone(),
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/api/agent/jobs/ws-1/payload".into(),
        payload_ticket: "ticket-ws-1".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            invalidate_bytes: 0,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 300,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };
    sess1
        .outbound_tx
        .send(Some(Envelope::new(
            Some("req-job".into()),
            unix_now(),
            MessageBody::JobDispatch(dispatch),
        )))
        .unwrap();

    // Wait for printer to receive bytes (`WritingStarted`), then abruptly kill WS!
    timeout(Duration::from_secs(4), srv_pt.writing_started.notified())
        .await
        .expect("printer began receiving print job");
    let _ = sess1.outbound_tx.send(None);

    // Let the print finish locally while disconnected, then accept reconnect (might happen either
    // right before or right after completion; wait until `recent_outcomes` carries Completed).
    gate.notify_one();
    let sess2 = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();

    // If reconnect happened immediately before the local job completed, trigger one more drop once
    // job completes so we deterministically verify `AgentHello.recent_outcomes` delivery on reconnect.
    let mut sess_active = sess2;
    let mut reported_in_hello = sess_active
        .hello
        .recent_outcomes
        .iter()
        .any(|o| o.job_id == "job-ws-reconnect-1" && o.outcome == JobOutcome::Completed);

    if !reported_in_hello {
        // Wait for local journal to record Completed (may finish ~100ms after reconnect).
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            if mgr
                .recent_job_outcomes()
                .iter()
                .any(|o| o.job_id == "job-ws-reconnect-1" && o.outcome == JobOutcome::Completed)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let _ = sess_active.outbound_tx.send(None);
        sess_active = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
            .await
            .unwrap()
            .unwrap();
        reported_in_hello = sess_active
            .hello
            .recent_outcomes
            .iter()
            .any(|o| o.job_id == "job-ws-reconnect-1" && o.outcome == JobOutcome::Completed);
    }
    assert!(
        reported_in_hello,
        "reconnecting AgentHello.recent_outcomes must report locally completed Wi-Fi Direct job"
    );

    // 6. Exercise `wifi.clear_credential` over WS.
    sess_active
        .outbound_tx
        .send(Some(Envelope::new(
            Some("req-clear".into()),
            unix_now(),
            MessageBody::WifiClearCredential(WifiClearCredentialRequest {
                device_key,
                ssid: "DIRECT-50505_PT-P950NW".into(),
            }),
        )))
        .unwrap();
    let clear_reply = recv_matching(&mut sess_active.inbound_rx, |e| {
        e.req_id.as_deref() == Some("req-clear")
    })
    .await;
    assert!(matches!(
        clear_reply.payload,
        MessageBody::WifiClearCredentialResult(ref r) if r.ok
    ));

    // 7. Graceful shutdown must disconnect and restore all managed NICs.
    let _ = shutdown_tx.send(true);
    let reason = timeout(Duration::from_secs(5), client_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
    assert!(mock_wifi.all_nics_clean());
    assert_primary_uplink_untouched(&mock_wifi);
}

#[tokio::test]
async fn wifi_ws_old_platform_without_feature_receives_zero_wifi_frames() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(MockWifiAp::brother_vc500w(1, "4321"));

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.set_wifi_feature_active(false);

    // Simulated old platform: does NOT return `"wifi_direct"` in `PlatformWelcome.features`.
    let mut ws_srv = spawn_ws_test_server(false, mgr.catalog().current_hash()).await;
    let client = PlatformClient::new(make_ws_client_config(ws_srv.addr), mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let client_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    let mut sess = timeout(Duration::from_secs(5), ws_srv.sessions_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(!sess.hello.transports.contains(&TransportKind::WifiDirect));
    assert!(
        sess.hello
            .capabilities
            .as_ref()
            .and_then(|c| c.wifi_direct_status)
            .is_none()
    );

    let inv_env = recv_matching(&mut sess.inbound_rx, |e| {
        matches!(e.payload, MessageBody::AgentInventory(_))
    })
    .await;
    if let MessageBody::AgentInventory(inv) = inv_env.payload {
        assert!(
            inv.devices
                .iter()
                .all(|d| d.transport != TransportKind::WifiDirect),
            "old platform without wifi_direct feature must not receive WifiDirect devices"
        );
    }

    // Drain briefly to verify no stray AgentCapabilities or wifi.* frames are sent.
    let stray = timeout(Duration::from_millis(120), sess.inbound_rx.recv()).await;
    if let Ok(Some(env)) = stray {
        let json = serde_json::to_string(&env).unwrap();
        assert!(
            !json.contains("wifi_direct") && !json.contains("wifi."),
            "unexpected wifi frame sent to old platform: {json}"
        );
    }

    let _ = shutdown_tx.send(true);
    let reason = timeout(Duration::from_secs(5), client_task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(reason, ClientStopReason::Shutdown);
}
