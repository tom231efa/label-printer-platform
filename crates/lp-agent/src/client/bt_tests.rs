//! End-to-end WebSocket client integration tests covering Bluetooth Classic transport reporting,
//! periodic paired/unpaired `agent.device_event` emission, remote BT probing, and job dispatch.

use super::*;
use crate::{
    bt::{
        SPP_UUID,
        mock::{
            MockBtClassicBackend, MockBtDevice, epson_ascii_bdc_st_frame, epson_bdc_st2_78b_frame,
        },
    },
    catalog::CatalogStore,
    channel::ChannelError,
    session::SessionConfig,
    state::WriteJournal,
    usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame},
};
use lp_agent_proto::{
    AgentCatalog, CatalogBtClassicRule, CatalogModel, DeviceProbeRequest, EpsonBtClassicPlan,
    EpsonBtStatusProtocol, EpsonCompletionMode, EpsonGroupPlan, IdentificationConfidence,
    PlatformWelcome, RawStatusFormat, TransportPlan,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::handshake::server::{Request as ServerReq, Response as ServerResp},
};

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

type CatalogFetchHook = Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;

#[derive(Clone)]
struct BtMockServer {
    catalog_hash: Arc<Mutex<String>>,
    second_session_catalog_hash: Arc<Mutex<Option<String>>>,
    catalog_fetch_delay: Duration,
    close_after_first_inventory: Arc<AtomicBool>,
    ws_sessions: Arc<AtomicUsize>,
    on_catalog_fetch: CatalogFetchHook,
    payloads: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    received: Arc<Mutex<Vec<Envelope>>>,
    outbound_tx: mpsc::UnboundedSender<Envelope>,
    outbound_rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<Envelope>>>,
}

impl BtMockServer {
    fn new(catalog: &AgentCatalog) -> Self {
        let (outbound_tx, outbound_rx) = mpsc::unbounded_channel();
        Self {
            catalog_hash: Arc::new(Mutex::new(catalog.catalog_hash.clone())),
            second_session_catalog_hash: Arc::new(Mutex::new(None)),
            catalog_fetch_delay: Duration::ZERO,
            close_after_first_inventory: Arc::new(AtomicBool::new(false)),
            ws_sessions: Arc::new(AtomicUsize::new(0)),
            on_catalog_fetch: Arc::new(Mutex::new(None)),
            payloads: Arc::new(Mutex::new(HashMap::new())),
            received: Arc::new(Mutex::new(Vec::new())),
            outbound_tx,
            outbound_rx: Arc::new(tokio::sync::Mutex::new(outbound_rx)),
        }
    }

    async fn spawn(self) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let st = self.clone();
                tokio::spawn(async move {
                    handle_conn(stream, st).await;
                });
            }
        });
        addr
    }
}

async fn handle_conn(mut stream: TcpStream, state: BtMockServer) {
    let mut peek = [0u8; 1024];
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

async fn handle_http(stream: &mut TcpStream, state: BtMockServer) {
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
    let text = String::from_utf8_lossy(&buf);
    let path = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("");
    if path == "/api/agent/catalog" {
        if !state.catalog_fetch_delay.is_zero() {
            tokio::time::sleep(state.catalog_fetch_delay).await;
        }
        if let Some(cb) = state.on_catalog_fetch.lock().unwrap().as_ref() {
            cb();
        }
    }
    let body = state
        .payloads
        .lock()
        .unwrap()
        .get(path)
        .cloned()
        .unwrap_or_default();
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.write_all(&body).await;
}

#[allow(clippy::result_large_err)]
async fn handle_ws(stream: TcpStream, state: BtMockServer) {
    let ws = accept_hdr_async(stream, |_req: &ServerReq, mut resp: ServerResp| {
        resp.headers_mut().insert(
            "sec-websocket-protocol",
            HeaderValue::from_static(WS_SUBPROTOCOL),
        );
        Ok(resp)
    })
    .await
    .unwrap();
    let (mut sink, mut rx) = ws.split();

    let Some(Ok(Message::Text(hello_raw))) = rx.next().await else {
        return;
    };
    let hello: Envelope = serde_json::from_str(hello_raw.as_str()).unwrap();
    let req_id = hello.req_id.clone();
    state.received.lock().unwrap().push(hello);

    let session_no = state.ws_sessions.fetch_add(1, Ordering::SeqCst) + 1;
    let catalog_hash = if session_no >= 2 {
        state
            .second_session_catalog_hash
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| state.catalog_hash.lock().unwrap().clone())
    } else {
        state.catalog_hash.lock().unwrap().clone()
    };

    let welcome = Envelope::new(
        req_id,
        unix_now(),
        MessageBody::PlatformWelcome(PlatformWelcome {
            negotiated_version: 1,
            agent_id: "ag_bt_test".into(),
            heartbeat_secs: 30,
            idle_timeout_secs: 60,
            catalog_hash,
            min_recommended_agent_version: None,
            latest_agent_version: None,
            features: Vec::new(),
        }),
    );
    sink.send(Message::Text(
        serde_json::to_string(&welcome).unwrap().into(),
    ))
    .await
    .unwrap();

    let mut out_rx = state.outbound_rx.lock().await;
    loop {
        tokio::select! {
            maybe_cmd = out_rx.recv() => {
                let Some(cmd) = maybe_cmd else { break; };
                if sink.send(Message::Text(serde_json::to_string(&cmd).unwrap().into())).await.is_err() {
                    break;
                }
            }
            maybe_msg = rx.next() => {
                match maybe_msg {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(env) = serde_json::from_str::<Envelope>(txt.as_str()) {
                            let is_inv = matches!(env.payload, MessageBody::AgentInventory(_));
                            state.received.lock().unwrap().push(env);
                            if session_no == 1
                                && is_inv
                                && state.close_after_first_inventory.load(Ordering::Acquire)
                            {
                                let _ = sink.send(Message::Close(None)).await;
                                break;
                            }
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

async fn wait_until<F>(timeout: Duration, mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    pred()
}

#[tokio::test]
async fn client_reports_bt_transports_periodic_pair_unpair_events_and_executes_bt_probe_and_job() {
    let usb = Arc::new(MockUsbBackend::new());
    usb.attach(MockUsbDevice::brother_pt_p950nw("SIM-USB-1"));

    let bt = Arc::new(MockBtClassicBackend::new());
    let mut c410 = MockBtDevice::epson_lw_c410(1);
    c410.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let c410_key = bt.attach(c410);

    let catalog = CatalogStore::embedded();
    let server = BtMockServer::new(&catalog.current());
    let addr = server.clone().spawn().await;

    let mgr = DeviceManager::new(
        usb,
        catalog,
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(bt.clone());

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "ag_bt_test".into(),
        agent_token: "test-bt-token".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    });
    cfg.bt_poll_interval = Duration::from_millis(35);
    cfg.heartbeat_override = Some(Duration::from_secs(10));

    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let task = tokio::spawn(async move { client.run(shutdown_rx).await });

    // 1. Verify AgentHello reports [Usb, BtClassic] and initial AgentInventory includes both.
    assert!(
        wait_until(Duration::from_secs(15), || {
            server
                .received
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e.payload, MessageBody::AgentInventory(_)))
        })
        .await
    );

    {
        let frames = server.received.lock().unwrap();
        let hello = frames
            .iter()
            .find_map(|e| match &e.payload {
                MessageBody::AgentHello(h) => Some(h),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            hello.transports,
            vec![TransportKind::Usb, TransportKind::BtClassic]
        );

        let inv = frames
            .iter()
            .find_map(|e| match &e.payload {
                MessageBody::AgentInventory(i) => Some(i),
                _ => None,
            })
            .unwrap();
        assert_eq!(inv.devices.len(), 2);
        assert!(
            inv.devices
                .iter()
                .any(|d| d.transport == TransportKind::Usb)
        );
        assert!(
            inv.devices
                .iter()
                .any(|d| d.transport == TransportKind::BtClassic && d.device_key == c410_key)
        );
    }

    // 2. Pair a new LW-C610 and unpair LW-C410; periodic scan emits Attached + Detached events.
    let mut c610 = MockBtDevice::epson_lw_c610(7);
    // Frame 1 confirms initial reachability during periodic scan; Frame 2 answers remote DeviceProbe.
    c610.push_read(epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, true));
    c610.push_read(epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, true));
    let c610_key = bt.attach(c610);
    bt.detach(&c410_key);

    assert!(
        wait_until(Duration::from_secs(15), || {
            let frames = server.received.lock().unwrap();
            let attached = frames.iter().any(|e| {
                matches!(
                    &e.payload,
                    MessageBody::AgentDeviceEvent(ev)
                        if ev.kind == DeviceEventKind::Attached
                            && ev.transport == TransportKind::BtClassic
                            && ev.device_key == c610_key
                )
            });
            let detached = frames.iter().any(|e| {
                matches!(
                    &e.payload,
                    MessageBody::AgentDeviceEvent(ev)
                        if ev.kind == DeviceEventKind::Detached
                            && ev.transport == TransportKind::BtClassic
                            && ev.device_key == c410_key
                )
            });
            attached && detached
        })
        .await
    );

    // 3. Remote BT Classic probe over WebSocket.
    server
        .outbound_tx
        .send(Envelope::new(
            Some("req-bt-probe".into()),
            unix_now(),
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: c610_key.clone(),
                transport: TransportKind::BtClassic,
                adapter: Some("epson_labelworks".into()),
                model: Some("LW-C610".into()),
                timeout_ms: Some(300),
                no_connect: false,
            }),
        ))
        .unwrap();

    assert!(
        wait_until(Duration::from_secs(15), || {
            server.received.lock().unwrap().iter().any(|e| {
                e.req_id.as_deref() == Some("req-bt-probe")
                    && matches!(
                        &e.payload,
                        MessageBody::DeviceProbeResult(r)
                            if r.ok && r.status_format == Some(RawStatusFormat::EpsonBdcSt2)
                    )
            })
        })
        .await
    );
    assert_eq!(bt.open_count(&c610_key), 0);

    // 4. Remote BT Classic job dispatch over WebSocket + HTTP payload fetch.
    let payload = b"EPSON-C610-WS-PAYLOAD".to_vec();
    server.payloads.lock().unwrap().insert(
        "/api/agent/jobs/job-ws-bt-1/payload".into(),
        payload.clone(),
    );
    bt.push_read(
        &c610_key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 0, true),
    );
    bt.push_read(
        &c610_key,
        epson_bdc_st2_78b_frame(0x01, 0x00, 0x05, 0x00, 0, true),
    );
    bt.push_read(
        &c610_key,
        epson_bdc_st2_78b_frame(0x00, 0x00, 0x05, 0x00, 1, true),
    );

    server
        .outbound_tx
        .send(Envelope::new(
            Some("req-bt-job".into()),
            unix_now(),
            MessageBody::JobDispatch(JobDispatch {
                job_id: "job-ws-bt-1".into(),
                device_key: c610_key.clone(),
                transport: TransportKind::BtClassic,
                adapter: "epson_labelworks".into(),
                model: "LW-C610".into(),
                payload_url: "/api/agent/jobs/job-ws-bt-1/payload".into(),
                payload_ticket: "ticket-ws-bt".into(),
                payload_sha256: sha256_hex(&payload),
                payload_bytes: payload.len(),
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::EpsonBtClassic(EpsonBtClassicPlan {
                    groups: vec![EpsonGroupPlan {
                        offset: 0,
                        len: payload.len(),
                        expected_pages: 1,
                    }],
                    chunk_size: 1_024,
                    status_protocol: EpsonBtStatusProtocol::Gen2I,
                    completion_mode: EpsonCompletionMode::PageCounter,
                    post_connect_delay_ms: 0,
                    pre_close_delay_ms: 0,
                    status_timeout_ms: 500,
                    completion_timeout_ms: 1_000,
                }),
            }),
        ))
        .unwrap();

    assert!(
        wait_until(Duration::from_secs(15), || {
            server.received.lock().unwrap().iter().any(|e| {
                matches!(
                    &e.payload,
                    MessageBody::JobResult(r)
                        if r.job_id == "job-ws-bt-1"
                            && r.outcome == JobOutcome::Completed
                            && r.confirmed_pages == 1
                )
            })
        })
        .await
    );
    assert_eq!(bt.open_count(&c610_key), 0);

    let _ = shutdown_tx.send(true);
    let stop = task.await.unwrap().unwrap();
    assert_eq!(stop, ClientStopReason::Shutdown);
}

#[tokio::test]
async fn client_reconnect_catalog_refresh_syncs_known_bt_devices_without_duplicate_events() {
    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());

    // 1. Custom Epson BT device is NOT in the embedded catalog initially, and will appear only
    //    after the refreshed catalog is fetched on reconnect.
    let mut custom_bt = MockBtDevice::new(
        [0x02, 0x00, 0x00, 0xCA, 0xFE, 0x01],
        Some("LW-TESTBT@01"),
        true,
        true,
    );
    custom_bt.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let custom_key = bt.attach(custom_bt);

    // 2. Brother PT-P710BT starts powered off (Candidate, online=false) during initial inventory,
    //    then powers on before the async catalog refresh completes so refreshed inventory upgrades
    //    it to Confirmed + online=true.
    let mut p710 = MockBtDevice::brother_pt_p710bt(8);
    p710.connect_error = Some(ChannelError::Detached);
    let p710_key = bt.attach(p710);

    let catalog = CatalogStore::embedded();
    let mut refreshed_catalog = catalog.current();
    refreshed_catalog.models.push(CatalogModel {
        adapter: "epson_labelworks".into(),
        manufacturer: "Epson".into(),
        model: "LW-TESTBT".into(),
        protocol_family: Some("epson_l1".into()),
        requires_local_agent: true,
        usb: None,
        bluetooth_classic: Some(CatalogBtClassicRule {
            spp_uuid: SPP_UUID.into(),
            name_filters: vec!["LW-TESTBT".into(), "LW-TESTBT@".into()],
            status_command: "Q".into(),
            insecure_rfcomm: false,
            series_code: None,
            model_code: None,
            invalidate_bytes: None,
            has_page_counter: false,
        }),
        ble: None,
        wifi_direct: None,
    });
    let refreshed_catalog = refreshed_catalog.with_computed_hash();

    let mut server = BtMockServer::new(&catalog.current());
    server.catalog_fetch_delay = Duration::from_millis(60);
    server
        .close_after_first_inventory
        .store(true, Ordering::Release);
    *server.second_session_catalog_hash.lock().unwrap() =
        Some(refreshed_catalog.catalog_hash.clone());
    server.payloads.lock().unwrap().insert(
        "/api/agent/catalog".into(),
        serde_json::to_vec(&refreshed_catalog).unwrap(),
    );
    let bt_for_cb = bt.clone();
    let p710_for_cb = p710_key.clone();
    *server.on_catalog_fetch.lock().unwrap() = Some(Box::new(move || {
        bt_for_cb.set_connect_error(&p710_for_cb, None);
        bt_for_cb.push_read(
            &p710_for_cb,
            brother_status_frame(0x76, 24, 0x01, 0x00, 0x00, 0, 0),
        );
    }));
    let addr = server.clone().spawn().await;

    let mut session_cfg = SessionConfig::fast_for_tests();
    // Keep pre-refresh cooldown longer than catalog_fetch_delay so only the post-refresh
    // `clear_bt_identity_cache()` + `inventory()` upgrades `p710`.
    session_cfg.bt_probe_cooldown = Duration::from_secs(60);
    let mgr = DeviceManager::new(
        usb,
        catalog,
        Arc::new(WriteJournal::in_memory()),
        session_cfg,
    )
    .with_bluetooth(bt.clone());

    let mut cfg = ClientConfig::from_credentials(StoredCredentials {
        server_url: format!("http://{addr}"),
        agent_id: "ag_bt_test".into(),
        agent_token: "test-bt-token".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    });
    cfg.backoff_base = Duration::from_millis(20);
    cfg.backoff_cap = Duration::from_millis(40);
    cfg.bt_poll_interval = Duration::from_millis(15);
    cfg.heartbeat_override = Some(Duration::from_secs(10));

    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let task = tokio::spawn(async move { client.run(shutdown_rx).await });

    // Wait for reconnect (session 2) and its post-refresh AgentInventory containing both devices.
    assert!(
        wait_until(Duration::from_secs(15), || {
            server.ws_sessions.load(Ordering::SeqCst) >= 2
                && server.received.lock().unwrap().iter().any(|e| {
                    matches!(
                        &e.payload,
                        MessageBody::AgentInventory(inv)
                            if inv.devices.iter().any(|d| d.device_key == custom_key)
                                && inv.devices.iter().any(|d| {
                                    d.device_key == p710_key
                                        && d.identification_confidence
                                            == IdentificationConfidence::Confirmed
                                        && d.online
                                })
                    )
                })
        })
        .await
    );

    // Wait until at least 3 BT poll ticks actually execute after the refreshed inventory;
    // NO duplicate Attached/Updated events may be emitted for devices already in the inventory.
    let polls_after_refresh = bt.enumerate_calls();
    assert!(
        wait_until(Duration::from_secs(15), || {
            bt.enumerate_calls() >= polls_after_refresh + 3
        })
        .await,
        "expected at least 3 post-refresh BT poll cycles"
    );
    {
        let frames = server.received.lock().unwrap();
        let dup_events: Vec<_> = frames
            .iter()
            .filter(|e| {
                matches!(
                    &e.payload,
                    MessageBody::AgentDeviceEvent(ev)
                        if ev.transport == TransportKind::BtClassic
                            && (ev.device_key == custom_key || ev.device_key == p710_key)
                )
            })
            .collect();
        assert!(
            dup_events.is_empty(),
            "unexpected duplicate BT device events after catalog refresh: {dup_events:?}"
        );
    }

    // Real subsequent unpair MUST still emit a Detached event.
    bt.detach(&custom_key);
    assert!(
        wait_until(Duration::from_secs(15), || {
            server.received.lock().unwrap().iter().any(|e| {
                matches!(
                    &e.payload,
                    MessageBody::AgentDeviceEvent(ev)
                        if ev.kind == DeviceEventKind::Detached
                            && ev.transport == TransportKind::BtClassic
                            && ev.device_key == custom_key
                )
            })
        })
        .await
    );

    let _ = shutdown_tx.send(true);
    let stop = task.await.unwrap().unwrap();
    assert_eq!(stop, ClientStopReason::Shutdown);
}
