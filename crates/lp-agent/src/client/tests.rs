use super::*;
use crate::{
    catalog::CatalogStore,
    session::SessionConfig,
    state::{StateStore, WriteJournal},
    usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame},
};
use lp_agent_proto::{
    AgentCatalog, BrotherNotifyMode, BrotherUsbPlan, ByteRange, DeviceProbeRequest, EnrollRequest,
    EnrollResponse, PlatformWelcome, ProtocolErrorFrame, TransportPlan,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::handshake::server::{ErrorResponse, Request as ServerReq, Response as ServerResp},
};

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

type PayloadMap = Arc<Mutex<HashMap<String, (String, Vec<u8>)>>>;

#[derive(Clone)]
struct FakePlatformState {
    expected_token: String,
    expected_pair_code: String,
    payloads: PayloadMap,
    catalog_json: Arc<Mutex<String>>,
    catalog_hash: Arc<Mutex<String>>,
    ws_sessions: Arc<AtomicUsize>,
    reject_protocol: Arc<Mutex<bool>>,
    drop_pong_on_first_session: Arc<Mutex<bool>>,
    script_commands: Arc<Mutex<Vec<Envelope>>>,
    received_envelopes: Arc<Mutex<Vec<Envelope>>>,
}

impl FakePlatformState {
    fn new(catalog: &AgentCatalog) -> Self {
        Self {
            expected_token: "test-agent-token-001".into(),
            expected_pair_code: "lp_pair_test_code".into(),
            payloads: Arc::new(Mutex::new(HashMap::new())),
            catalog_json: Arc::new(Mutex::new(serde_json::to_string(catalog).unwrap())),
            catalog_hash: Arc::new(Mutex::new(catalog.catalog_hash.clone())),
            ws_sessions: Arc::new(AtomicUsize::new(0)),
            reject_protocol: Arc::new(Mutex::new(false)),
            drop_pong_on_first_session: Arc::new(Mutex::new(false)),
            script_commands: Arc::new(Mutex::new(Vec::new())),
            received_envelopes: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

async fn spawn_fake_platform(state: FakePlatformState) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let st = state.clone();
            tokio::spawn(async move {
                handle_fake_conn(stream, st).await;
            });
        }
    });
    addr
}

async fn handle_fake_conn(mut stream: TcpStream, state: FakePlatformState) {
    let mut peek_buf = [0u8; 2048];
    let Ok(n) = stream.peek(&mut peek_buf).await else {
        return;
    };
    let head = String::from_utf8_lossy(&peek_buf[..n]).to_ascii_lowercase();
    if head.contains("upgrade: websocket") {
        handle_fake_ws(stream, state).await;
    } else {
        handle_fake_http(&mut stream, state).await;
    }
}

async fn handle_fake_http(stream: &mut TcpStream, state: FakePlatformState) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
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
    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = header_text.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_len = 0usize;
    let mut auth_header = String::new();
    let mut ticket_header = String::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("authorization") {
                auth_header = v.trim().to_owned();
            } else if k.eq_ignore_ascii_case("x-payload-ticket") {
                ticket_header = v.trim().to_owned();
            }
        }
    }
    while buf.len() < header_end + content_len {
        let Ok(n) = stream.read(&mut tmp).await else {
            return;
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = &buf[header_end..header_end + content_len];

    let (status, ctype, resp_body): (&str, &str, Vec<u8>) = match (method, path) {
        ("POST", "/api/agents/enroll") => {
            if let Ok(req) = serde_json::from_slice::<EnrollRequest>(body)
                && req.pair_code == state.expected_pair_code
            {
                let resp = EnrollResponse {
                    agent_id: "ag_fake_01".into(),
                    agent_token: state.expected_token.clone(),
                    ws_path: Some("/api/agent/ws".into()),
                    catalog_hash: Some(state.catalog_hash.lock().unwrap().clone()),
                };
                (
                    "200 OK",
                    "application/json",
                    serde_json::to_vec(&resp).unwrap(),
                )
            } else {
                ("401 Unauthorized", "text/plain", b"bad code".to_vec())
            }
        }
        ("GET", "/api/agent/catalog") => {
            if auth_header == format!("Bearer {}", state.expected_token) {
                let json = state.catalog_json.lock().unwrap().clone();
                ("200 OK", "application/json", json.into_bytes())
            } else {
                ("401 Unauthorized", "text/plain", b"unauthorized".to_vec())
            }
        }
        ("GET", p) if p.starts_with("/api/agent/jobs/") => {
            if auth_header != format!("Bearer {}", state.expected_token) {
                ("401 Unauthorized", "text/plain", b"unauthorized".to_vec())
            } else if let Some((expected_ticket, data)) =
                state.payloads.lock().unwrap().get(p).cloned()
            {
                if ticket_header == expected_ticket {
                    ("200 OK", "application/octet-stream", data)
                } else {
                    ("403 Forbidden", "text/plain", b"bad ticket".to_vec())
                }
            } else {
                ("404 Not Found", "text/plain", b"not found".to_vec())
            }
        }
        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
    };

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        resp_body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.write_all(&resp_body).await;
    let _ = stream.shutdown().await;
}

#[allow(clippy::result_large_err)]
async fn handle_fake_ws(stream: TcpStream, state: FakePlatformState) {
    let expected_auth = format!("Bearer {}", state.expected_token);
    let ws = accept_hdr_async(stream, move |req: &ServerReq, mut resp: ServerResp| {
        let auth = req
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        let proto = req
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|v| v.to_str().ok());
        if auth != Some(expected_auth.as_str()) {
            let mut err = ErrorResponse::new(Some("unauthorized".into()));
            *err.status_mut() = StatusCode::UNAUTHORIZED;
            return Err(err);
        }
        if proto == Some(WS_SUBPROTOCOL) {
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(WS_SUBPROTOCOL),
            );
        }
        Ok(resp)
    })
    .await;

    let Ok(mut ws) = ws else {
        return;
    };
    let session_idx = state.ws_sessions.fetch_add(1, Ordering::SeqCst);

    // Wait for `agent.hello`.
    let Some(Ok(Message::Text(hello_raw))) = ws.next().await else {
        return;
    };
    let Ok(hello_env) = serde_json::from_str::<Envelope>(hello_raw.as_str()) else {
        return;
    };
    state.received_envelopes.lock().unwrap().push(hello_env);

    if *state.reject_protocol.lock().unwrap() {
        let err_env = Envelope::new(
            None,
            unix_now(),
            MessageBody::Error(ProtocolErrorFrame {
                code: ErrorCode::ProtocolUnsupported,
                message: "版本不兼容".into(),
                retryable: false,
            }),
        );
        let _ = ws
            .send(Message::Text(
                serde_json::to_string(&err_env).unwrap().into(),
            ))
            .await;
        let _ = ws.send(Message::Close(None)).await;
        return;
    }

    let welcome = Envelope::new(
        None,
        unix_now(),
        MessageBody::PlatformWelcome(PlatformWelcome {
            negotiated_version: PROTOCOL_VERSION,
            agent_id: "ag_fake_01".into(),
            heartbeat_secs: 20,
            idle_timeout_secs: 45,
            catalog_hash: state.catalog_hash.lock().unwrap().clone(),
            min_recommended_agent_version: None,
            latest_agent_version: None,
            features: Vec::new(),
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

    let silent_first = *state.drop_pong_on_first_session.lock().unwrap() && session_idx == 0;
    if silent_first {
        // Simulate a half-open / stalled peer: hold the socket open without reading or replying Pong.
        std::future::pending::<()>().await;
        return;
    }
    let mut commands = if session_idx == 0 {
        std::collections::VecDeque::from(
            state
                .script_commands
                .lock()
                .unwrap()
                .drain(..)
                .collect::<Vec<_>>(),
        )
    } else {
        std::collections::VecDeque::new()
    };

    while let Some(Ok(msg)) = ws.next().await {
        match msg {
            Message::Text(txt) => {
                if let Ok(env) = serde_json::from_str::<Envelope>(txt.as_str()) {
                    let advance = matches!(
                        env.payload,
                        MessageBody::AgentInventory(_)
                            | MessageBody::DeviceProbeResult(_)
                            | MessageBody::JobResult(_)
                    );
                    state.received_envelopes.lock().unwrap().push(env);
                    if advance && let Some(cmd) = commands.pop_front() {
                        let _ = ws
                            .send(Message::Text(serde_json::to_string(&cmd).unwrap().into()))
                            .await;
                    }
                }
            }
            Message::Ping(p) => {
                let _ = ws.send(Message::Pong(p)).await;
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
}

#[tokio::test]
async fn enroll_and_url_tls_policy_enforcement() {
    let embedded = crate::catalog::load_embedded_catalog();
    let state = FakePlatformState::new(&embedded);
    let addr = spawn_fake_platform(state).await;

    // Non-loopback plain HTTP must be rejected unless `allow_insecure_lan` is true.
    assert!(normalize_server_url("http://192.0.2.10:8080", false).is_err());
    assert!(normalize_server_url("http://192.0.2.10:8080", true).is_ok());
    assert!(normalize_server_url("https://labels.example.test", false).is_ok());
    assert!(normalize_server_url("http://127.0.0.1:8080", false).is_ok());

    let dir = std::env::temp_dir().join(format!("lp-agent-enroll-{}", uuid::Uuid::new_v4()));
    let store = StateStore::new(&dir);
    let creds = enroll_agent(
        &format!("http://{addr}"),
        "lp_pair_test_code",
        None,
        false,
        &store,
    )
    .await
    .unwrap();
    assert_eq!(creds.agent_id, "ag_fake_01");
    assert_eq!(creds.agent_token, "test-agent-token-001");
    assert_eq!(store.load_credentials().unwrap().unwrap(), creds);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn client_full_handshake_probe_job_dispatch_checksum_ssrf_and_hotplug() {
    let embedded = crate::catalog::load_embedded_catalog();
    let fake = FakePlatformState::new(&embedded);

    let backend = Arc::new(MockUsbBackend::new());
    let mut brother = MockUsbDevice::brother_pt_p950nw("SIM-WS-1");
    let dev_key = brother.summary.device_key.clone();
    // 1st probe reply
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    // Job pre-check + 1-page 3-frame completion notifications
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x01, 0, 0));
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x01, 0x01, 0, 0));
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0));
    backend.attach(brother);

    // Register valid payload + tampered payload on fake platform.
    let valid_payload = b"BROTHER-ENCODED-PAGE-1".to_vec();
    fake.payloads.lock().unwrap().insert(
        "/api/agent/jobs/job-ws-1/payload".into(),
        ("ticket-ok".into(), valid_payload.clone()),
    );
    fake.payloads.lock().unwrap().insert(
        "/api/agent/jobs/job-ws-bad/payload".into(),
        ("ticket-bad".into(), b"CORRUPTED".to_vec()),
    );

    // Queue commands to be dispatched once inventory arrives.
    {
        let mut cmds = fake.script_commands.lock().unwrap();
        cmds.push(Envelope::new(
            Some("req-probe-1".into()),
            unix_now(),
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: dev_key.clone(),
                transport: TransportKind::Usb,
                adapter: Some("brother_raster".into()),
                model: Some("PT-P950NW".into()),
                timeout_ms: Some(300),
                no_connect: false,
            }),
        ));
        cmds.push(Envelope::new(
            Some("req-job-ok".into()),
            unix_now(),
            MessageBody::JobDispatch(JobDispatch {
                job_id: "job-ws-1".into(),
                device_key: dev_key.clone(),
                transport: TransportKind::Usb,
                adapter: "brother_raster".into(),
                model: "PT-P950NW".into(),
                payload_url: "/api/agent/jobs/job-ws-1/payload".into(),
                payload_ticket: "ticket-ok".into(),
                payload_sha256: sha256_hex(&valid_payload),
                payload_bytes: valid_payload.len(),
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
                    pages: vec![ByteRange {
                        offset: 0,
                        len: valid_payload.len(),
                    }],
                    chunk_size: 64,
                    invalidate_bytes: 200,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 300,
                    print_timeout_ms: 500,
                }),
            }),
        ));
        // Tampered checksum job must fail PreStart without touching hardware.
        cmds.push(Envelope::new(
            Some("req-job-bad-sha".into()),
            unix_now(),
            MessageBody::JobDispatch(JobDispatch {
                job_id: "job-ws-bad".into(),
                device_key: dev_key.clone(),
                transport: TransportKind::Usb,
                adapter: "brother_raster".into(),
                model: "PT-P950NW".into(),
                payload_url: "/api/agent/jobs/job-ws-bad/payload".into(),
                payload_ticket: "ticket-bad".into(),
                payload_sha256: sha256_hex(b"EXPECTED"),
                payload_bytes: 9,
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
                    pages: vec![ByteRange { offset: 0, len: 9 }],
                    chunk_size: 64,
                    invalidate_bytes: 200,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 300,
                    print_timeout_ms: 500,
                }),
            }),
        ));
        // Cross-origin payload_url must be blocked (SSRF protection).
        cmds.push(Envelope::new(
            Some("req-job-ssrf".into()),
            unix_now(),
            MessageBody::JobDispatch(JobDispatch {
                job_id: "job-ws-ssrf".into(),
                device_key: dev_key.clone(),
                transport: TransportKind::Usb,
                adapter: "brother_raster".into(),
                model: "PT-P950NW".into(),
                payload_url: "https://evil.example.test/payload".into(),
                payload_ticket: "ticket-x".into(),
                payload_sha256: sha256_hex(b"X"),
                payload_bytes: 1,
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
                    pages: vec![ByteRange { offset: 0, len: 1 }],
                    chunk_size: 64,
                    invalidate_bytes: 200,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 300,
                    print_timeout_ms: 500,
                }),
            }),
        ));
    }

    let addr = spawn_fake_platform(fake.clone()).await;
    let manager = DeviceManager::new(
        backend.clone(),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    );
    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "ag_fake_01".into(),
        agent_token: "test-agent-token-001".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    });
    cfg.backoff_base = Duration::from_millis(20);
    cfg.backoff_cap = Duration::from_millis(50);

    let client = PlatformClient::new(cfg, manager).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let run_task = tokio::spawn(async move { client.run(shutdown_rx).await });

    // Wait until all 4 command results arrive, then trigger a hotplug event.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let count = fake
            .received_envelopes
            .lock()
            .unwrap()
            .iter()
            .filter(|e| {
                matches!(
                    e.payload,
                    MessageBody::DeviceProbeResult(_) | MessageBody::JobResult(_)
                )
            })
            .count();
        if count >= 4 || Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Trigger live hotplug attach of an Epson printer and wait until the server observes it.
    backend.attach(MockUsbDevice::epson_lw_z5000("SIM-HP-1"));
    let hotplug_deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < hotplug_deadline {
        let seen = fake.received_envelopes.lock().unwrap().iter().any(|e| {
            matches!(
                e.payload,
                MessageBody::AgentDeviceEvent(ref ev) if ev.kind == DeviceEventKind::Attached
            )
        });
        if seen {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let _ = shutdown_tx.send(true);
    let stop = run_task.await.unwrap().unwrap();
    assert_eq!(stop, ClientStopReason::Shutdown);

    let received = fake.received_envelopes.lock().unwrap().clone();
    assert!(
        received
            .iter()
            .any(|e| matches!(e.payload, MessageBody::AgentHello(_)))
    );
    assert!(
        received.iter().any(
            |e| matches!(e.payload, MessageBody::AgentInventory(ref i) if i.devices.len() == 1)
        )
    );
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::DeviceProbeResult(ref r) if e.req_id.as_deref() == Some("req-probe-1") && r.ok
    )));
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::JobResult(ref r)
            if r.job_id == "job-ws-1" && r.outcome == JobOutcome::Completed && r.confirmed_pages == 1
    )));
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::JobResult(ref r)
            if r.job_id == "job-ws-bad"
                && r.outcome == JobOutcome::PreStartFailed
                && r.error_code == Some(ErrorCode::PayloadChecksumMismatch)
    )));
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::JobResult(ref r)
            if r.job_id == "job-ws-ssrf"
                && r.outcome == JobOutcome::PreStartFailed
                && r.error_code == Some(ErrorCode::PayloadInvalid)
    )));
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::AgentDeviceEvent(ref ev) if ev.kind == DeviceEventKind::Attached
    )));
}

#[tokio::test]
async fn client_reconnects_on_heartbeat_timeout_and_stops_on_protocol_unsupported() {
    let embedded = crate::catalog::load_embedded_catalog();
    let fake = FakePlatformState::new(&embedded);
    *fake.drop_pong_on_first_session.lock().unwrap() = true;
    let addr = spawn_fake_platform(fake.clone()).await;

    let manager = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    );
    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "ag_fake_01".into(),
        agent_token: "test-agent-token-001".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    });
    cfg.backoff_base = Duration::from_millis(20);
    cfg.backoff_cap = Duration::from_millis(40);
    cfg.heartbeat_override = Some(Duration::from_millis(30));
    cfg.idle_timeout_override = Some(Duration::from_millis(75));

    let client = PlatformClient::new(cfg.clone(), manager.clone()).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let handle = tokio::spawn(async move { client.run(shutdown_rx).await });

    // Wait for session 1 to time out on missing Pong and reconnect as session 2.
    let deadline = Instant::now() + Duration::from_secs(15);
    while fake.ws_sessions.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        fake.ws_sessions.load(Ordering::SeqCst) >= 2,
        "client did not reconnect after heartbeat timeout"
    );
    let _ = shutdown_tx.send(true);
    assert_eq!(handle.await.unwrap().unwrap(), ClientStopReason::Shutdown);

    // Now test fatal `ProtocolUnsupported`: client stops immediately without looping.
    *fake.reject_protocol.lock().unwrap() = true;
    let client2 = PlatformClient::new(cfg, manager).unwrap();
    let (_tx2, rx2) = watch::channel(false);
    let stop = client2.run(rx2).await.unwrap();
    assert!(matches!(stop, ClientStopReason::ProtocolUnsupported(_)));
}

#[tokio::test]
async fn client_refreshes_catalog_when_platform_hash_changes() {
    let mut updated = crate::catalog::load_embedded_catalog();
    updated.models.truncate(2);
    updated = updated.with_computed_hash();

    let fake = FakePlatformState::new(&updated);
    let addr = spawn_fake_platform(fake).await;

    let catalog_store = CatalogStore::embedded();
    assert_ne!(catalog_store.current_hash(), updated.catalog_hash);

    let manager = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        catalog_store.clone(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    );
    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "ag_fake_01".into(),
        agent_token: "test-agent-token-001".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    });
    cfg.backoff_base = Duration::from_millis(20);
    cfg.backoff_cap = Duration::from_millis(40);

    let client = PlatformClient::new(cfg, manager).unwrap();
    let (tx, rx) = watch::channel(false);
    let task = tokio::spawn(async move { client.run(rx).await });

    let deadline = Instant::now() + Duration::from_secs(15);
    while catalog_store.current_hash() != updated.catalog_hash && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = tx.send(true);
    let _ = task.await;
    assert_eq!(catalog_store.current_hash(), updated.catalog_hash);
    assert_eq!(catalog_store.current().models.len(), 2);
}
