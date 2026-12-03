//! End-to-end integration test pairing the real `label-printer-platform` HTTP/WS server + worker
//! with the real `lp-agent` `PlatformClient` + `DeviceManager` + `MockBleBackend`.
//!
//! Verifies Brother (`PT-P320BT`, `PT-N25BT`) and Epson (`LW-C630`, `LW-C650`) BLE enrollment,
//! auto-registration, probing, native preview/print completion, byte-for-byte raster payload
//! parity with the platform encoders, and absence of `!` soft reset on Epson BLE.

use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{
    AppState, api,
    config::Config,
    print_profiles,
    protocol::{brother, epson},
    worker,
};
use lp_agent::{
    ble::mock::{MockBleBackend, MockBleDevice, epson_ble_bdc_st2_36b},
    catalog::CatalogStore,
    client::{ClientConfig, PlatformClient, enroll_agent},
    session::{DeviceManager, SessionConfig},
    state::{StateStore, WriteJournal},
    usb::mock::{MockUsbBackend, brother_status_frame},
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::watch};

const EPSON_SOFT_RESET_CMD: [u8; 6] = [0x1B, 0x7B, 0x03, 0x21, 0x21, 0x7D];

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn brother_status(
    series_code: u8,
    model_code: u8,
    width_mm: u8,
    state_type: u8,
    phase_type: u8,
) -> Vec<u8> {
    let mut f = brother_status_frame(model_code, width_mm, 0x01, state_type, phase_type, 0, 0);
    f[3] = series_code;
    f
}

fn tiny_png(width: u32, height: u32) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn adler32(bytes: &[u8]) -> u32 {
        let mut a = 1u32;
        let mut b = 0u32;
        for &byte in bytes {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }
    fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut raw = Vec::with_capacity(((width + 1) * height) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.push(if (x + y) % 5 == 0 { 0 } else { 255 });
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let mut pos = 0;
    while pos < raw.len() {
        let end = (pos + 65535).min(raw.len());
        let len = (end - pos) as u16;
        zlib.push(if end == raw.len() { 1 } else { 0 });
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..end]);
        pos = end;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

async fn admin_call(
    http: &Client,
    base: &str,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = http
        .request(method, format!("{base}{path}"))
        .header("authorization", format!("Bearer {token}"));
    if let Some(body) = body {
        req = req
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&body).unwrap());
    }
    let resp = req.send().await.unwrap();
    let code = resp.status();
    let bytes = resp.bytes().await.unwrap();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (code, val)
}

async fn wait_for<F, Fut>(label: &str, mut cond: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while tokio::time::Instant::now() < deadline {
        if cond().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("e2e BLE condition timed out after 12s: {label}");
}

#[tokio::test]
async fn real_platform_and_lp_agent_ble_end_to_end_brother_and_epson_with_payload_parity() {
    let admin_token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: admin_token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server_state = state.clone();
    let server_task = tokio::spawn(async move {
        let _ = api::serve(listener, server_state).await;
    });
    let (worker_stop_tx, worker_stop_rx) = watch::channel(false);
    let worker_task = tokio::spawn(worker::run(state.clone(), worker_stop_rx));
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();

    // Verify /api/overview reports ble_agent capability.
    let (ov_code, ov) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::GET,
        "/api/overview",
        None,
    )
    .await;
    assert_eq!(ov_code, StatusCode::OK);
    assert_eq!(ov["capabilities"]["ble_agent"], true);

    // Issue pair code & enroll real lp-agent.
    let (pc_code, pc) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/agents/pair-codes",
        None,
    )
    .await;
    assert_eq!(pc_code, StatusCode::CREATED, "{pc}");
    let pair_code = pc["pair_code"].as_str().unwrap().to_owned();

    let agent_dir = std::env::temp_dir().join(format!("lp-agent-e2e-ble-{}", uuid::Uuid::new_v4()));
    let state_store = StateStore::new(&agent_dir);
    let creds = enroll_agent(&base, &pair_code, None, true, &state_store)
        .await
        .expect("BLE e2e enroll");

    // Prepare MockBleBackend with Brother PT-P320BT (0x30/0x83) and Epson LW-C650 (speed_type=1).
    let ble = Arc::new(MockBleBackend::new());

    let mut p320 = MockBleDevice::brother_pt_p320bt(1);
    p320.fallback_reply = Some(brother_status(0x30, 0x83, 12, 0x00, 0x00));
    let p320_key = ble.attach(p320);

    let mut c650 = MockBleDevice::epson_lw_c650(2);
    c650.fallback_reply = Some(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0));
    let c650_key = ble.attach(c650);

    let manager = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_ble(ble.clone());

    let mut cfg = ClientConfig::from_credentials(creds);
    cfg.hostname = "e2e-ble-host".into();
    let client = PlatformClient::new(cfg, manager).expect("PlatformClient::new");
    let (agent_stop_tx, agent_stop_rx) = watch::channel(false);
    let agent_task = tokio::spawn(async move { client.run(agent_stop_rx).await });

    // Wait for both BLE printers to auto-register and complete initial probe to `ready`.
    wait_for("BLE auto-register and probe", || async {
        let printers = state.store.printers().unwrap();
        printers.len() == 2 && printers.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = state.store.printers().unwrap();
    let p_brother = printers
        .iter()
        .find(|p| p.config.model == "PT-P320BT")
        .unwrap()
        .clone();
    let p_epson = printers
        .iter()
        .find(|p| p.config.model == "LW-C650")
        .unwrap()
        .clone();
    assert!(p_brother.config.endpoint.contains("/ble/"));
    assert!(p_epson.config.endpoint.contains("/ble/"));
    assert_eq!(p_brother.capabilities["source"], "brother_agent_ble");
    assert_eq!(p_epson.capabilities["source"], "epson_agent_ble");
    assert_eq!(p_brother.config.media_width_mm, Some(12));
    assert_eq!(p_epson.config.media_width_mm, Some(24));

    // Epson USB-only tape feed must be rejected on BLE.
    let (feed_code, _) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        &format!("/api/printers/{}/tape-feed", p_epson.id),
        Some(json!({"cut": false})),
    )
    .await;
    assert_eq!(feed_code, StatusCode::BAD_REQUEST);

    // 1. Brother PT-P320BT native print job + byte-for-byte parity check against encoder.
    // PT-P320BT has a 64-dot print head at 180 dpi (exact printable height 64 dots for 12 mm tape).
    let b_png = tiny_png(120, 64);
    let b_png_b64 = STANDARD.encode(&b_png);
    let (code, b_prev) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/print/preview",
        Some(json!({"printer_id": p_brother.id, "pages_base64": [&b_png_b64], "copies": 1})),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{b_prev}");

    // Compute expected Brother raster wire payload directly from platform encoder.
    let b_settings: label_printer_platform::print_settings::PrintSettings =
        serde_json::from_value(b_prev["effective_settings"].clone()).unwrap();
    let b_opts = print_profiles::brother_options(&b_settings, &p_brother).unwrap();
    let expected_brother_page = brother::encode_job(&[b_png.as_slice()], 12, &b_opts)
        .unwrap()
        .pages
        .remove(0);

    // Queue 3-frame completion notifications for the Brother BLE print job.
    ble.with_device(&p320_key, |d| {
        d.scripted_replies.clear();
        d.push_reply(brother_status(0x30, 0x83, 12, 0x00, 0x00)); // worker preflight
        d.push_reply(brother_status(0x30, 0x83, 12, 0x00, 0x00)); // agent pre-check
        d.push_reply(brother_status(0x30, 0x83, 12, 0x06, 0x01)); // printing
        d.push_reply(brother_status(0x30, 0x83, 12, 0x01, 0x00)); // completed
        d.push_reply(brother_status(0x30, 0x83, 12, 0x06, 0x00)); // waiting
    });

    let (code, b_job) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": p_brother.id,
            "name": "E2E Brother BLE",
            "pages_base64": [&b_png_b64],
            "copies": 1,
            "settings": b_prev["effective_settings"],
            "media_signature": b_prev["media_signature"],
            "target_fingerprint": b_prev["target_fingerprint"],
            "idempotency_key": "e2e-ble-brother-1"
        })),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{b_job}");
    let b_job_id = b_job["job"]["id"].as_str().unwrap().to_owned();

    // 2. Epson LW-C650 native print job + byte-for-byte parity check + zero `!` soft reset.
    // LW-C650 has a 256-dot print head at 360 dpi for 24 mm tape.
    let e_png = tiny_png(240, 256);
    let e_png_b64 = STANDARD.encode(&e_png);
    let (code, e_prev) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/print/preview",
        Some(json!({"printer_id": p_epson.id, "pages_base64": [&e_png_b64], "copies": 1})),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{e_prev}");

    let e_settings: label_printer_platform::print_settings::PrintSettings =
        serde_json::from_value(e_prev["effective_settings"].clone()).unwrap();
    let e_opts = print_profiles::epson_options("LW-C650", &e_settings).unwrap();
    let e_status: epson::EpsonStatus =
        serde_json::from_value(p_epson.capabilities.clone()).unwrap();
    let expected_epson_group =
        epson::encode_pages_with_status("LW-C650", &[e_png.as_slice()], 24, 1, &e_opts, &e_status)
            .unwrap()
            .groups
            .remove(0)
            .data;

    ble.with_device(&c650_key, |d| {
        d.scripted_replies.clear();
        d.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0)); // worker preflight
        d.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0)); // agent pre-check
        d.push_reply(epson_ble_bdc_st2_36b(0x01, 0x00, 0x00, 0x05, 0x00, 0)); // moving pp=0
        d.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 1)); // idle pp=1
        d.fallback_reply = Some(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 1));
    });

    let (code, e_job) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": p_epson.id,
            "name": "E2E Epson BLE",
            "pages_base64": [&e_png_b64],
            "copies": 1,
            "settings": e_prev["effective_settings"],
            "media_signature": e_prev["media_signature"],
            "target_fingerprint": e_prev["target_fingerprint"],
            "idempotency_key": "e2e-ble-epson-1"
        })),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{e_job}");
    let e_job_id = e_job["job"]["id"].as_str().unwrap().to_owned();

    wait_for("BLE print jobs completed", || async {
        let bj = state.store.job(&b_job_id).unwrap().unwrap();
        let ej = state.store.job(&e_job_id).unwrap().unwrap();
        bj.status == "completed" && ej.status == "completed"
    })
    .await;

    // Verify exact byte-for-byte raster payload parity on both BLE printers!
    let brother_written = ble.logical_written(&p320_key);
    assert!(
        contains_subslice(&brother_written, &expected_brother_page),
        "Brother BLE logical payload must match brother::encode_job byte-for-byte"
    );

    let epson_written = ble.logical_written(&c650_key);
    assert!(
        contains_subslice(&epson_written, &expected_epson_group),
        "Epson BLE logical payload must match epson::encode_pages_with_status byte-for-byte"
    );
    assert!(
        !contains_subslice(&epson_written, &EPSON_SOFT_RESET_CMD),
        "Epson BLE must never send `!` soft reset"
    );
    assert_eq!(ble.active_connections(), 0);

    let _ = agent_stop_tx.send(true);
    let _ = worker_stop_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(3), agent_task).await;
    server_task.abort();
    worker_task.abort();
    let _ = std::fs::remove_dir_all(&agent_dir);
}
