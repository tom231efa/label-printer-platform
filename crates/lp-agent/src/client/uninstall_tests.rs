use super::*;
use crate::{
    catalog::CatalogStore,
    session::SessionConfig,
    state::WriteJournal,
    usb::mock::{BulkReadStep, MockUsbBackend, MockUsbDevice, brother_status_frame},
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherUsbPlan, ByteRange, PlatformWelcome, ProtocolErrorFrame,
    TransportPlan, messages::AgentUninstallRequest,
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

#[derive(Clone)]
enum ServerBehavior {
    SendUninstallAfterInventory,
    DispatchJobThenUninstallOnWritingStarted {
        job: Box<JobDispatch>,
        payload: Vec<u8>,
    },
    DispatchJobThenTriggerShutdownOnWritingStarted {
        job: Box<JobDispatch>,
        payload: Vec<u8>,
        shutdown_tx: Arc<watch::Sender<bool>>,
    },
    ErrorOnWelcome(ErrorCode),
    ErrorAfterInventory(ErrorCode),
    HttpRejectAgentRemoved,
}

#[derive(Clone)]
struct UninstallMockServer {
    behavior: ServerBehavior,
    ws_sessions: Arc<AtomicUsize>,
    received: Arc<Mutex<Vec<Envelope>>>,
    payloads: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl UninstallMockServer {
    fn new(behavior: ServerBehavior) -> Self {
        let payloads = HashMap::new();
        let me = Self {
            behavior: behavior.clone(),
            ws_sessions: Arc::new(AtomicUsize::new(0)),
            received: Arc::new(Mutex::new(Vec::new())),
            payloads: Arc::new(Mutex::new(payloads)),
        };
        match behavior {
            ServerBehavior::DispatchJobThenUninstallOnWritingStarted { job, payload }
            | ServerBehavior::DispatchJobThenTriggerShutdownOnWritingStarted {
                job, payload, ..
            } => {
                me.payloads.lock().unwrap().insert(job.payload_url, payload);
            }
            _ => {}
        }
        me
    }
}

async fn spawn_uninstall_server(state: UninstallMockServer) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let st = state.clone();
            tokio::spawn(async move {
                handle_conn(stream, st).await;
            });
        }
    });
    addr
}

async fn handle_conn(mut stream: TcpStream, state: UninstallMockServer) {
    let mut peek = [0u8; 2048];
    let Ok(n) = stream.peek(&mut peek).await else {
        return;
    };
    let head = String::from_utf8_lossy(&peek[..n]).to_ascii_lowercase();
    if head.contains("upgrade: websocket") {
        handle_ws(stream, state).await;
    } else {
        handle_http(&mut stream, state).await;
    }
}

async fn handle_http(stream: &mut TcpStream, state: UninstallMockServer) {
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
    let head = String::from_utf8_lossy(&buf[..header_end]);
    let path = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("");
    let (status, body) = match state.payloads.lock().unwrap().get(path).cloned() {
        Some(data) => ("200 OK", data),
        None => ("404 Not Found", b"missing".to_vec()),
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.write_all(&body).await;
    let _ = stream.shutdown().await;
}

#[allow(clippy::result_large_err)]
async fn handle_ws(stream: TcpStream, state: UninstallMockServer) {
    let http_removed = matches!(state.behavior, ServerBehavior::HttpRejectAgentRemoved);
    let ws = accept_hdr_async(stream, move |_req: &ServerReq, mut resp: ServerResp| {
        if http_removed {
            let mut err = ErrorResponse::new(Some(
                r#"{"code":"agent_removed","message":"removed"}"#.into(),
            ));
            *err.status_mut() = StatusCode::GONE;
            return Err(err);
        }
        resp.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static(WS_SUBPROTOCOL),
        );
        Ok(resp)
    })
    .await;

    state.ws_sessions.fetch_add(1, Ordering::SeqCst);
    let Ok(mut ws) = ws else {
        return;
    };

    // Wait for `agent.hello`.
    let Some(Ok(Message::Text(hello_raw))) = ws.next().await else {
        return;
    };
    if let Ok(env) = serde_json::from_str::<Envelope>(hello_raw.as_str()) {
        state.received.lock().unwrap().push(env);
    }

    if let ServerBehavior::ErrorOnWelcome(code) = state.behavior {
        let err_env = Envelope::new(
            None,
            unix_now(),
            MessageBody::Error(ProtocolErrorFrame {
                code,
                message: "代理已移除".into(),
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
            agent_id: "ag_uninst_01".into(),
            heartbeat_secs: 20,
            idle_timeout_secs: 45,
            catalog_hash: crate::catalog::load_embedded_catalog().catalog_hash,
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

    let mut uninstall_sent = false;
    while let Some(Ok(msg)) = ws.next().await {
        match msg {
            Message::Text(txt) => {
                let Ok(env) = serde_json::from_str::<Envelope>(txt.as_str()) else {
                    continue;
                };
                let payload = env.payload.clone();
                state.received.lock().unwrap().push(env);
                match (&state.behavior, payload) {
                    (
                        ServerBehavior::SendUninstallAfterInventory,
                        MessageBody::AgentInventory(_),
                    ) => {
                        let cmd = Envelope::new(
                            Some("req-uninstall-1".into()),
                            unix_now(),
                            MessageBody::AgentUninstall(AgentUninstallRequest {}),
                        );
                        let _ = ws
                            .send(Message::Text(serde_json::to_string(&cmd).unwrap().into()))
                            .await;
                    }
                    (ServerBehavior::ErrorAfterInventory(code), MessageBody::AgentInventory(_)) => {
                        let err_env = Envelope::new(
                            None,
                            unix_now(),
                            MessageBody::Error(ProtocolErrorFrame {
                                code: *code,
                                message: "代理已从平台删除".into(),
                                retryable: false,
                            }),
                        );
                        let _ = ws
                            .send(Message::Text(
                                serde_json::to_string(&err_env).unwrap().into(),
                            ))
                            .await;
                    }
                    (
                        ServerBehavior::DispatchJobThenUninstallOnWritingStarted { job, .. }
                        | ServerBehavior::DispatchJobThenTriggerShutdownOnWritingStarted {
                            job, ..
                        },
                        MessageBody::AgentInventory(_),
                    ) => {
                        let cmd = Envelope::new(
                            Some("req-job-drain".into()),
                            unix_now(),
                            MessageBody::JobDispatch((**job).clone()),
                        );
                        let _ = ws
                            .send(Message::Text(serde_json::to_string(&cmd).unwrap().into()))
                            .await;
                    }
                    (
                        ServerBehavior::DispatchJobThenTriggerShutdownOnWritingStarted {
                            shutdown_tx,
                            ..
                        },
                        MessageBody::JobProgress(progress),
                    ) if progress.phase == JobPhase::WritingStarted && !uninstall_sent => {
                        uninstall_sent = true;
                        let _ = shutdown_tx.send(true);
                    }
                    (
                        ServerBehavior::DispatchJobThenUninstallOnWritingStarted { .. },
                        MessageBody::JobProgress(progress),
                    ) if progress.phase == JobPhase::WritingStarted && !uninstall_sent => {
                        uninstall_sent = true;
                        let cmd = Envelope::new(
                            Some("req-uninstall-during-job".into()),
                            unix_now(),
                            MessageBody::AgentUninstall(AgentUninstallRequest {}),
                        );
                        let _ = ws
                            .send(Message::Text(serde_json::to_string(&cmd).unwrap().into()))
                            .await;
                    }
                    _ => {}
                }
            }
            Message::Close(_) => {
                let _ = ws.send(Message::Close(None)).await;
                break;
            }
            _ => {}
        }
    }
}

fn make_client_cfg(addr: SocketAddr, drain_timeout: Duration) -> ClientConfig {
    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "ag_uninst_01".into(),
        agent_token: "token-uninst-test".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    });
    cfg.backoff_base = Duration::from_millis(20);
    cfg.backoff_cap = Duration::from_millis(40);
    cfg.uninstall_drain_timeout = drain_timeout;
    cfg
}

#[tokio::test]
async fn remote_uninstall_replies_accepted_and_stops_without_reconnecting() {
    let server = UninstallMockServer::new(ServerBehavior::SendUninstallAfterInventory);
    let addr = spawn_uninstall_server(server.clone()).await;

    let manager = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    );
    let client =
        PlatformClient::new(make_client_cfg(addr, Duration::from_secs(1)), manager).unwrap();
    let (_tx, rx) = watch::channel(false);
    let stop = client.run(rx).await.unwrap();

    assert!(matches!(stop, ClientStopReason::UninstallRequested(_)));
    assert_eq!(server.ws_sessions.load(Ordering::SeqCst), 1);

    let received = server.received.lock().unwrap().clone();
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::AgentUninstallResult(ref r)
            if e.req_id.as_deref() == Some("req-uninstall-1") && r.accepted
    )));
}

#[tokio::test]
async fn remote_uninstall_waits_for_in_flight_usb_write_without_interrupting() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut brother = MockUsbDevice::brother_pt_p950nw("SIM-DRAIN-1");
    let dev_key = brother.summary.device_key.clone();
    // Pre-check status
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    // Slow printing notification sequence so uninstall arrives mid-write
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x06, 0x01, 0, 0),
        delay: Duration::from_millis(80),
    });
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x01, 0x01, 0, 0),
        delay: Duration::from_millis(80),
    });
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0),
        delay: Duration::from_millis(40),
    });
    backend.attach(brother);

    let payload = b"BROTHER-DRAIN-PAGE-PAYLOAD".to_vec();
    let job = JobDispatch {
        job_id: "job-drain-1".into(),
        device_key: dev_key.clone(),
        transport: TransportKind::Usb,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/api/agent/jobs/job-drain-1/payload".into(),
        payload_ticket: "ticket-drain".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            chunk_size: 64,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 500,
            print_timeout_ms: 1500,
        }),
    };

    let server =
        UninstallMockServer::new(ServerBehavior::DispatchJobThenUninstallOnWritingStarted {
            job: Box::new(job),
            payload: payload.clone(),
        });
    let addr = spawn_uninstall_server(server.clone()).await;

    let journal = Arc::new(WriteJournal::in_memory());
    let manager = DeviceManager::new(
        backend.clone(),
        CatalogStore::embedded(),
        journal.clone(),
        SessionConfig::fast_for_tests(),
    );
    let client = PlatformClient::new(
        make_client_cfg(addr, Duration::from_secs(3)),
        manager.clone(),
    )
    .unwrap();
    let (_tx, rx) = watch::channel(false);
    let stop = client.run(rx).await.unwrap();

    assert!(matches!(stop, ClientStopReason::UninstallRequested(_)));
    // Must not return before the in-flight USB write completes cleanly.
    assert_eq!(manager.active_write_count(), 0);
    assert!(backend.written_bytes(&dev_key).ends_with(&payload));
    let outcomes = journal.recent_outcomes();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].job_id, "job-drain-1");
    assert_eq!(outcomes[0].outcome, JobOutcome::Completed);

    let received = server.received.lock().unwrap().clone();
    assert!(received.iter().any(|e| matches!(
        e.payload,
        MessageBody::AgentUninstallResult(ref r)
            if e.req_id.as_deref() == Some("req-uninstall-during-job") && r.accepted
    )));
    assert_eq!(server.ws_sessions.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn remote_uninstall_drain_enforces_upper_timeout_bound() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut brother = MockUsbDevice::brother_pt_p950nw("SIM-DRAIN-CAP");
    let dev_key = brother.summary.device_key.clone();
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x06, 0x01, 0, 0),
        delay: Duration::from_secs(30),
    });
    backend.attach(brother);

    let payload = b"SLOW-JOB".to_vec();
    let job = JobDispatch {
        job_id: "job-drain-cap".into(),
        device_key: dev_key,
        transport: TransportKind::Usb,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/api/agent/jobs/job-drain-cap/payload".into(),
        payload_ticket: "ticket-cap".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            chunk_size: 64,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 1000,
            print_timeout_ms: 35_000,
        }),
    };

    let server =
        UninstallMockServer::new(ServerBehavior::DispatchJobThenUninstallOnWritingStarted {
            job: Box::new(job),
            payload,
        });
    let addr = spawn_uninstall_server(server).await;

    let journal = Arc::new(WriteJournal::in_memory());
    let manager = DeviceManager::new(
        backend,
        CatalogStore::embedded(),
        journal.clone(),
        SessionConfig::fast_for_tests(),
    );
    let client = PlatformClient::new(
        make_client_cfg(addr, Duration::from_millis(50)),
        manager.clone(),
    )
    .unwrap();
    let (_tx, rx) = watch::channel(false);
    let stop = tokio::time::timeout(Duration::from_secs(10), client.run(rx))
        .await
        .expect("drain timeout cap must stop waiting well before the 30 s stuck print")
        .unwrap();

    assert!(matches!(stop, ClientStopReason::UninstallRequested(_)));
    assert_eq!(
        manager.active_write_count(),
        1,
        "uninstall must return when drain timeout expires while the stuck write is still active"
    );
    assert!(journal.recent_outcomes().is_empty());
}

#[tokio::test]
async fn agent_removed_in_welcome_mid_session_or_http_rejection_triggers_uninstall() {
    for behavior in [
        ServerBehavior::ErrorOnWelcome(ErrorCode::AgentRemoved),
        ServerBehavior::ErrorAfterInventory(ErrorCode::AgentRemoved),
        ServerBehavior::HttpRejectAgentRemoved,
    ] {
        let server = UninstallMockServer::new(behavior);
        let addr = spawn_uninstall_server(server.clone()).await;

        let manager = DeviceManager::new(
            Arc::new(MockUsbBackend::new()),
            CatalogStore::embedded(),
            Arc::new(WriteJournal::in_memory()),
            SessionConfig::fast_for_tests(),
        );
        let client =
            PlatformClient::new(make_client_cfg(addr, Duration::from_secs(1)), manager).unwrap();
        let (_tx, rx) = watch::channel(false);
        let stop = client.run(rx).await.unwrap();

        assert!(matches!(stop, ClientStopReason::UninstallRequested(_)));
        assert_eq!(server.ws_sessions.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn b9_normal_shutdown_drains_in_flight_write_before_exiting() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut brother = MockUsbDevice::brother_pt_p950nw("SIM-SHUTDOWN-DRAIN");
    let dev_key = brother.summary.device_key.clone();
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x06, 0x01, 0, 0),
        delay: Duration::from_millis(80),
    });
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x01, 0x01, 0, 0),
        delay: Duration::from_millis(80),
    });
    brother.push_bulk_read_step(BulkReadStep::Bytes {
        data: brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0),
        delay: Duration::from_millis(40),
    });
    backend.attach(brother);

    let payload = b"SHUTDOWN-DRAIN-JOB".to_vec();
    let job = JobDispatch {
        job_id: "job-shutdown-drain".into(),
        device_key: dev_key,
        transport: TransportKind::Usb,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/api/agent/jobs/job-shutdown-drain/payload".into(),
        payload_ticket: "ticket-sd".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            chunk_size: 64,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 1000,
            print_timeout_ms: 5000,
        }),
    };

    let (tx, rx) = watch::channel(false);
    let server = UninstallMockServer::new(
        ServerBehavior::DispatchJobThenTriggerShutdownOnWritingStarted {
            job: Box::new(job),
            payload,
            shutdown_tx: Arc::new(tx),
        },
    );
    let addr = spawn_uninstall_server(server.clone()).await;

    let journal = Arc::new(WriteJournal::in_memory());
    let manager = DeviceManager::new(
        backend,
        CatalogStore::embedded(),
        journal.clone(),
        SessionConfig::fast_for_tests(),
    );
    let client = PlatformClient::new(
        make_client_cfg(addr, Duration::from_secs(5)),
        manager.clone(),
    )
    .unwrap();
    let stop = tokio::time::timeout(Duration::from_secs(10), client.run(rx))
        .await
        .expect("normal shutdown should finish after draining")
        .unwrap();

    assert_eq!(stop, ClientStopReason::Shutdown);
    assert_eq!(
        manager.active_write_count(),
        0,
        "normal shutdown must wait for active print writes to finish before exiting"
    );
    let outcomes = journal.recent_outcomes();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].outcome, JobOutcome::Completed);
    let mut saw_job_result = false;
    for _ in 0..50 {
        let received = server.received.lock().unwrap().clone();
        if received.iter().any(|env| matches!(
            &env.payload,
            MessageBody::JobResult(res) if res.job_id == "job-shutdown-drain" && res.outcome == JobOutcome::Completed
        )) {
            saw_job_result = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        saw_job_result,
        "draining shutdown should flush the completed JobResult before closing WS"
    );
}
