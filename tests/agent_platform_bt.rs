//! Platform-side Bluetooth Classic (SPP / RFCOMM) integration tests:
//! catalog rules & hash sync, auto-registration, Brother 32B and Epson Gen1 (64B ASCII `@BDC ST`) /
//! Gen2 (91B & 92B `@BDC ST2`) status decoding, unpair auto-disappearance, full BT Classic printing,
//! pre-start failure vs mid-print interruption (`needs_review`), and unsupported op rejection.

#[path = "common/agent_harness.rs"]
mod harness;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, brother_status_32b, epson_status_78b, ok_probe_result,
    recv_dispatch_answering_probes, recv_env, send_env, test_png_b64, wait_until,
};
use lp_agent_proto::{
    AgentCatalog, AgentDeviceEvent, AgentHello, AgentInventory, DeviceEventKind,
    EpsonBtStatusProtocol, EpsonCompletionMode, ErrorCode, IdentificationConfidence, JobOutcome,
    JobPhase, JobProgress, JobResult, MessageBody, RawStatusFormat, ReportedDevice, TransportKind,
    TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn epson_ascii_bdc_st_64b(tw: u8, tr: u8, st: u8, er: u8) -> Vec<u8> {
    let body = format!("@BDC ST\r\nST:{st:02X};ER:{er:02X};TW:{tw:02X};TR:{tr:02X};EI:00;\r\n");
    let mut frame = body.into_bytes();
    frame.resize(63, b' ');
    frame.push(0xFF);
    frame
}

fn epson_bdc_st2_frame(inner_78b: &[u8], with_trailer: bool) -> Vec<u8> {
    let declared: u16 = if with_trailer { 80 } else { 79 };
    let mut frame = Vec::with_capacity(12 + usize::from(declared));
    frame.extend_from_slice(b"@BDC ST2\r\n");
    frame.extend_from_slice(&declared.to_le_bytes());
    frame.push(0x00);
    frame.extend_from_slice(inner_78b);
    if with_trailer {
        frame.push(0x00);
    }
    frame
}

fn bt_device(
    mac_key: &str,
    port_mac: &str,
    manufacturer: &str,
    adapter: &str,
    model: &str,
    online: bool,
) -> ReportedDevice {
    ReportedDevice {
        device_key: mac_key.into(),
        transport: TransportKind::BtClassic,
        online,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: None,
        port_path: Some(port_mac.into()),
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: None,
        wifi_direct: None,
    }
}

async fn handshake_usb_bt(srv: &AgentTestServer, token: &str, hostname: &str) -> harness::WsClient {
    let mut ws = srv.connect_ws(token).await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.2.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: hostname.into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let welcome = recv_env(&mut ws).await;
    assert!(matches!(welcome.payload, MessageBody::PlatformWelcome(_)));
    ws
}

fn bt_selection(keys: &[&str]) -> lp_agent_proto::AgentSelectionState {
    lp_agent_proto::AgentSelectionState::from_selected(
        keys.iter()
            .map(|k| lp_agent_proto::SelectedDeviceRef::new(TransportKind::BtClassic, *k))
            .collect(),
    )
}

fn completed_job_result(job_id: &str, device_key: &str, raw: &[u8]) -> MessageBody {
    MessageBody::JobResult(JobResult {
        job_id: job_id.to_owned(),
        device_key: device_key.to_owned(),
        outcome: JobOutcome::Completed,
        confirmed_pages: 1,
        transmitted_pages: Some(1),
        total_pages: 1,
        busy: false,
        error_code: None,
        message: None,
        final_raw_status_b64: Some(STANDARD.encode(raw)),
    })
}

async fn submit_native_job(
    srv: &AgentTestServer,
    printer_id: &str,
    pages: &[String],
    key: &str,
) -> String {
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({ "printer_id": printer_id, "pages_base64": pages, "copies": 1 })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer_id,
                "name": format!("BT Job {key}"),
                "pages_base64": pages,
                "copies": 1,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(c_code, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn bt_classic_catalog_auto_register_status_decode_and_unpair_lifecycle() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "bt-workstation").await;

    // 1. GET /api/agent/catalog exposes bluetooth_classic rules and matches embedded catalog.
    let cat_resp = srv
        .client
        .get(format!("{}/api/agent/catalog", srv.base))
        .bearer_auth(&enrolled.agent_token)
        .send()
        .await
        .unwrap();
    assert_eq!(cat_resp.status(), StatusCode::OK);
    let cat_bytes = cat_resp.bytes().await.unwrap();
    let catalog: AgentCatalog = serde_json::from_slice(&cat_bytes).unwrap();
    let bt_models: Vec<&str> = catalog
        .models
        .iter()
        .filter(|m| m.bluetooth_classic.is_some())
        .map(|m| m.model.as_str())
        .collect();
    assert_eq!(bt_models.len(), 63, "bt_models={bt_models:?}");
    for expected in [
        "PT-P300BT",
        "PT-P300BTz",
        "PT-P710BT",
        "PT-P910BT",
        "QL-820NWB",
        "QL-2150NWB",
        "TD-2350D (203 dpi)",
        "RJ-4250WB",
        "RJ-2035B",
        "TD-4650TNWB",
        "LW-C410",
        "LW-C610",
        "LW-600P",
    ] {
        assert!(bt_models.contains(&expected), "missing {expected}");
    }
    let embedded_raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/crates/lp-agent/data/catalog.json"
    ))
    .unwrap();
    let embedded: AgentCatalog = serde_json::from_str(&embedded_raw).unwrap();
    assert_eq!(catalog.catalog_hash, embedded.catalog_hash);

    let (ov_code, ov_body) = srv.admin(Method::GET, "/api/overview", None).await;
    assert_eq!(ov_code, StatusCode::OK);
    assert_eq!(ov_body["capabilities"]["bt_classic_agent"], true);

    let mut ws = handshake_usb_bt(&srv, &enrolled.agent_token, "bt-workstation").await;

    // 2. Push 3 BT-only printers -> auto-register & probe (Brother 32B, Epson 64B ASCII, Epson 92B ST2).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device(
                    "020000000101",
                    "02:00:00:00:01:01",
                    "Brother",
                    "brother_raster",
                    "PT-P300BT",
                    true,
                ),
                bt_device(
                    "020000000102",
                    "02:00:00:00:01:02",
                    "Epson",
                    "epson_labelworks",
                    "LW-C410",
                    true,
                ),
                bt_device(
                    "020000000103",
                    "02:00:00:00:01:03",
                    "Epson",
                    "epson_labelworks",
                    "LW-C610",
                    true,
                ),
            ],
        }),
    )
    .await;

    for _ in 0..3 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::BtClassic);
        let reply = match req.device_key.as_str() {
            "020000000101" => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x72, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P300BT",
                Some((0x30, 0x72)),
            ),
            "020000000102" => ok_probe_result(
                req.device_key,
                &epson_ascii_bdc_st_64b(3, 0, 0, 0),
                RawStatusFormat::EpsonAsciiBdcSt,
                "LW-C410",
                None,
            ),
            "020000000103" => ok_probe_result(
                req.device_key,
                &epson_bdc_st2_frame(&epson_status_78b(5, 0, 0, 0, 7), true),
                RawStatusFormat::EpsonBdcSt2,
                "LW-C610",
                None,
            ),
            other => panic!("unexpected probe key {other}"),
        };
        send_env(&mut ws, env.req_id, reply).await;
    }

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 3 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let (pc, printers) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(pc, StatusCode::OK);
    let plist = printers.as_array().unwrap();
    let p300 = plist.iter().find(|p| p["model"] == "PT-P300BT").unwrap();
    let c410 = plist.iter().find(|p| p["model"] == "LW-C410").unwrap();
    let c610 = plist.iter().find(|p| p["model"] == "LW-C610").unwrap();

    assert_eq!(p300["capabilities"]["source"], "brother_agent_bt");
    assert_eq!(p300["active_transport"], "bt_classic");
    assert_eq!(c410["capabilities"]["source"], "epson_agent_bt");
    assert_eq!(c410["capabilities"]["media_width_mm"], 12);
    assert_eq!(c410["media_width_mm"], 12);
    assert_eq!(c610["capabilities"]["source"], "epson_agent_bt");
    assert_eq!(c610["capabilities"]["media_width_mm"], 24);
    assert_eq!(c610["capabilities"]["completed_pages"], 7);

    // 3. 91-byte `@BDC ST2` frame (trailer omitted) decodes cleanly on LW-C610.
    let c610_id = c610["id"].as_str().unwrap().to_owned();
    let probe91_http = srv.admin(Method::POST, format!("/api/printers/{c610_id}/probe"), None);
    let probe91_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                "020000000103",
                &epson_bdc_st2_frame(&epson_status_78b(4, 0, 0, 0, 9), false),
                RawStatusFormat::EpsonBdcSt2,
                "LW-C610",
                None,
            ),
        )
        .await;
    };
    let ((p91_code, p91_body), ()) = tokio::join!(probe91_http, probe91_ws);
    assert_eq!(p91_code, StatusCode::OK, "{p91_body}");
    assert_eq!(p91_body["capabilities"]["media_width_mm"], 18);
    assert_eq!(p91_body["capabilities"]["completed_pages"], 9);

    // 4. Scope guards: reject BLE-only, non-BT hardware, and mismatched transport models.
    for (transport, adapter, model) in [
        ("bt_classic", "brother_raster", "PT-P320BT"),
        ("bt_classic", "brother_raster", "PT-N25BT"),
        ("bt_classic", "brother_ql", "QL-800"),
        ("bt_classic", "brother_vc500w", "VC-500W"),
        ("bt_classic", "brother_raster", "PT-P950NW"),
        ("usb", "brother_raster", "PT-P300BT"),
        ("usb", "epson_labelworks", "LW-C410"),
        ("usb", "epson_labelworks", "LW-C610"),
    ] {
        let (bad_code, _) = srv
            .admin(
                Method::POST,
                format!("/api/agents/{}/devices/register", enrolled.agent_id),
                Some(json!({
                    "device_key": "020000000999",
                    "transport": transport,
                    "adapter": adapter,
                    "model": model
                })),
            )
            .await;
        assert_eq!(
            bad_code,
            StatusCode::BAD_REQUEST,
            "{transport}/{adapter}/{model}"
        );
    }

    // 5. BT Updated(online: false) marks PT-P300BT offline WITHOUT removing it (still paired).
    let p300_id = p300["id"].as_str().unwrap().to_owned();
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: "020000000101".into(),
            transport: TransportKind::BtClassic,
            device: Some(bt_device(
                "020000000101",
                "02:00:00:00:01:01",
                "Brother",
                "brother_raster",
                "PT-P300BT",
                false,
            )),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&p300_id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;

    // 6. Operator explicitly cancels PT-P300BT -> PT-P300BT is removed via cancellation evidence.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(lp_agent_proto::AgentSelectionSnapshot {
            selection_version: 2,
            selection: bt_selection(&["020000000102", "020000000103"]),
            pending_cancellations: vec![lp_agent_proto::SelectionCancellation {
                id: "cancel-p300".into(),
                transport: TransportKind::BtClassic,
                device_key: "020000000101".into(),
                cancelled_at: 1_700_000_001,
                selection_version: 2,
            }],
        }),
    )
    .await;
    let ack1 = recv_env(&mut ws).await;
    assert!(matches!(
        ack1.payload,
        MessageBody::PlatformCancellationAck(_)
    ));
    wait_until(|| async { srv.state.store.printer(&p300_id).unwrap().is_none() }).await;

    // 7. BT printer with an unresolved job stays offline on Detached (never deleted mid-queue).
    let c410_id = c410["id"].as_str().unwrap().to_owned();
    let _queued =
        submit_native_job(&srv, &c410_id, &[test_png_b64(120, 72)], "bt-keep-queued").await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: "020000000102".into(),
            transport: TransportKind::BtClassic,
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&c410_id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;

    // 8. WS disconnect marks remaining BT printer offline WITHOUT deleting it.
    drop(ws);
    wait_until(|| async {
        srv.state
            .store
            .printer(&c610_id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;

    // 9. Reconnect with explicit cancellations -> idle LW-C610 disappears while busy LW-C410 stays.
    let mut ws2 = handshake_usb_bt(&srv, &enrolled.agent_token, "bt-workstation").await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentSelectionSnapshot(lp_agent_proto::AgentSelectionSnapshot {
            selection_version: 3,
            selection: lp_agent_proto::AgentSelectionState::Empty,
            pending_cancellations: vec![
                lp_agent_proto::SelectionCancellation {
                    id: "cancel-c610".into(),
                    transport: TransportKind::BtClassic,
                    device_key: "020000000103".into(),
                    cancelled_at: 1_700_000_002,
                    selection_version: 3,
                },
                lp_agent_proto::SelectionCancellation {
                    id: "cancel-c410".into(),
                    transport: TransportKind::BtClassic,
                    device_key: "020000000102".into(),
                    cancelled_at: 1_700_000_002,
                    selection_version: 3,
                },
            ],
        }),
    )
    .await;
    let ack2 = recv_env(&mut ws2).await;
    assert!(matches!(
        ack2.payload,
        MessageBody::PlatformCancellationAck(_)
    ));
    wait_until(|| async { srv.state.store.printer(&c610_id).unwrap().is_none() }).await;
    assert!(srv.state.store.printer(&c410_id).unwrap().is_some());
}

#[tokio::test]
async fn bt_classic_printing_brother_epson_gen1_gen2_failures_and_unsupported_ops() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "bt-print-host").await;
    let mut ws = handshake_usb_bt(&srv, &enrolled.agent_token, "bt-print-host").await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device(
                    "020000000301",
                    "02:00:00:00:03:01",
                    "Brother",
                    "brother_raster",
                    "PT-P300BT",
                    true,
                ),
                bt_device(
                    "020000000302",
                    "02:00:00:00:03:02",
                    "Epson",
                    "epson_labelworks",
                    "LW-C410",
                    true,
                ),
                bt_device(
                    "020000000303",
                    "02:00:00:00:03:03",
                    "Epson",
                    "epson_labelworks",
                    "LW-C610",
                    true,
                ),
            ],
        }),
    )
    .await;

    let p300_raw = brother_status_32b(0x72, 12, 1);
    let c410_raw = epson_ascii_bdc_st_64b(3, 0, 0, 0);
    let c610_raw = epson_bdc_st2_frame(&epson_status_78b(5, 0, 0, 0, 0), true);

    for _ in 0..3 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe");
        };
        let reply = match req.device_key.as_str() {
            "020000000301" => ok_probe_result(
                req.device_key,
                &p300_raw,
                RawStatusFormat::Brother32b,
                "PT-P300BT",
                Some((0x30, 0x72)),
            ),
            "020000000302" => ok_probe_result(
                req.device_key,
                &c410_raw,
                RawStatusFormat::EpsonAsciiBdcSt,
                "LW-C410",
                None,
            ),
            "020000000303" => ok_probe_result(
                req.device_key,
                &c610_raw,
                RawStatusFormat::EpsonBdcSt2,
                "LW-C610",
                None,
            ),
            other => panic!("unexpected key {other}"),
        };
        send_env(&mut ws, env.req_id, reply).await;
    }
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 3 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let find_id = |model: &str| {
        printers
            .iter()
            .find(|p| p.config.model == model)
            .unwrap()
            .id
            .clone()
    };
    let (p300_id, c410_id, c610_id) =
        (find_id("PT-P300BT"), find_id("LW-C410"), find_id("LW-C610"));
    let page_p300 = test_png_b64(120, 64);
    let page_c410 = test_png_b64(120, 72);
    let page_c610 = test_png_b64(200, 256);

    // Unsupported ops on BT-only Epson models must return 400 Bad Request.
    for pid in [&c410_id, &c610_id] {
        let (fc, _) = srv
            .admin(
                Method::POST,
                format!("/api/printers/{pid}/tape-feed"),
                Some(json!({"cut": false})),
            )
            .await;
        assert_eq!(fc, StatusCode::BAD_REQUEST);
        let (rc, _) = srv
            .admin(
                Method::POST,
                format!("/api/printers/{pid}/device-settings/read"),
                None,
            )
            .await;
        assert_eq!(rc, StatusCode::BAD_REQUEST);
        let (wc, _) = srv
            .admin(
                Method::PUT,
                format!("/api/printers/{pid}/device-settings"),
                Some(json!({"power_off": 1})),
            )
            .await;
        assert_eq!(wc, StatusCode::BAD_REQUEST);
    }

    // 1. Brother PT-P300BT full print over BT Classic.
    let job_p300 = submit_native_job(
        &srv,
        &p300_id,
        std::slice::from_ref(&page_p300),
        "bt-p300-ok",
    )
    .await;
    let d_p300 = recv_dispatch_answering_probes(
        &mut ws,
        &p300_raw,
        RawStatusFormat::Brother32b,
        "PT-P300BT",
        Some((0x30, 0x72)),
    )
    .await;
    assert_eq!(d_p300.transport, TransportKind::BtClassic);
    match &d_p300.transport_plan {
        TransportPlan::BrotherBtClassic(plan) => {
            assert!(plan.insecure_rfcomm);
            assert_eq!(plan.chunk_size, 1_000);
            assert_eq!(plan.post_connect_delay_ms, 100);
            assert_eq!(plan.pre_close_delay_ms, 200);
        }
        other => panic!("expected BrotherBtClassic, got {other:?}"),
    }
    let dl = srv
        .client
        .get(format!("{}{}", srv.base, d_p300.payload_url))
        .bearer_auth(&enrolled.agent_token)
        .header("X-Payload-Ticket", &d_p300.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(dl.status(), StatusCode::OK);
    let bytes = dl.bytes().await.unwrap();
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(sha, d_p300.payload_sha256);

    send_env(
        &mut ws,
        None,
        completed_job_result(&job_p300, "020000000301", &p300_raw),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_p300).unwrap().unwrap().status == "completed" })
        .await;

    // 2. Pre-start failure (non-busy) over BT Classic -> failed (never needs_review).
    let job_pre = submit_native_job(&srv, &p300_id, &[page_p300], "bt-pre-fail").await;
    let d_pre = recv_dispatch_answering_probes(
        &mut ws,
        &p300_raw,
        RawStatusFormat::Brother32b,
        "PT-P300BT",
        Some((0x30, 0x72)),
    )
    .await;
    assert_eq!(d_pre.job_id, job_pre);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_pre.clone(),
            device_key: "020000000301".into(),
            outcome: JobOutcome::PreStartFailed,
            confirmed_pages: 0,
            transmitted_pages: Some(0),
            total_pages: 1,
            busy: false,
            error_code: Some(ErrorCode::MediaChanged),
            message: Some("装载耗材已变化".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_pre).unwrap().unwrap().status == "failed" })
        .await;

    // 3. Epson Gen1 Q (LW-C410) full print over BT Classic.
    let job_c410 = submit_native_job(&srv, &c410_id, &[page_c410], "bt-c410-ok").await;
    let d_c410 = recv_dispatch_answering_probes(
        &mut ws,
        &c410_raw,
        RawStatusFormat::EpsonAsciiBdcSt,
        "LW-C410",
        None,
    )
    .await;
    assert_eq!(d_c410.transport, TransportKind::BtClassic);
    match &d_c410.transport_plan {
        TransportPlan::EpsonBtClassic(plan) => {
            assert_eq!(plan.status_protocol, EpsonBtStatusProtocol::Gen1Q);
            assert_eq!(plan.completion_mode, EpsonCompletionMode::StatusMotionOnly);
            assert_eq!(plan.chunk_size, 1_024);
        }
        other => panic!("expected EpsonBtClassic Gen1Q, got {other:?}"),
    }
    send_env(
        &mut ws,
        None,
        completed_job_result(&job_c410, "020000000302", &c410_raw),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_c410).unwrap().unwrap().status == "completed" })
        .await;

    // 4. Epson Gen2 I (LW-C610) full print over BT Classic.
    let job_c610 = submit_native_job(
        &srv,
        &c610_id,
        std::slice::from_ref(&page_c610),
        "bt-c610-ok",
    )
    .await;
    let d_c610 = recv_dispatch_answering_probes(
        &mut ws,
        &c610_raw,
        RawStatusFormat::EpsonBdcSt2,
        "LW-C610",
        None,
    )
    .await;
    assert_eq!(d_c610.transport, TransportKind::BtClassic);
    match &d_c610.transport_plan {
        TransportPlan::EpsonBtClassic(plan) => {
            assert_eq!(plan.status_protocol, EpsonBtStatusProtocol::Gen2I);
            assert_eq!(plan.completion_mode, EpsonCompletionMode::PageCounter);
            assert_eq!(plan.chunk_size, 1_024);
        }
        other => panic!("expected EpsonBtClassic Gen2I, got {other:?}"),
    }
    let c610_after = epson_bdc_st2_frame(&epson_status_78b(5, 0, 0, 0, 1), true);
    send_env(
        &mut ws,
        None,
        completed_job_result(&job_c610, "020000000303", &c610_after),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_c610).unwrap().unwrap().status == "completed" })
        .await;
    let updated_c610 = srv.state.store.printer(&c610_id).unwrap().unwrap();
    assert_eq!(updated_c610.capabilities["source"], "epson_agent_bt");
    assert_eq!(updated_c610.capabilities["completed_pages"], 1);

    // 5. Mid-print interruption over BT Classic -> needs_review (never auto-resent).
    let job_dc = submit_native_job(&srv, &c610_id, &[page_c610], "bt-c610-dc").await;
    let d_dc = recv_dispatch_answering_probes(
        &mut ws,
        &c610_after,
        RawStatusFormat::EpsonBdcSt2,
        "LW-C610",
        None,
    )
    .await;
    assert_eq!(d_dc.job_id, job_dc);
    send_env(
        &mut ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: job_dc.clone(),
            device_key: "020000000303".into(),
            phase: JobPhase::WritingStarted,
            confirmed_pages: 0,
            transmitted_pages: 1,
            total_pages: 1,
            raw_status_b64: None,
            detail: None,
        }),
    )
    .await;
    drop(ws);
    wait_until(|| async {
        srv.state.store.job(&job_dc).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let j_dc: Value = json!(srv.state.store.job(&job_dc).unwrap().unwrap());
    assert!(j_dc["detail"].as_str().unwrap_or("").contains("连接中断"));
}
