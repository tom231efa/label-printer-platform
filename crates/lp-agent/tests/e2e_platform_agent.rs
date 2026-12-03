//! Full end-to-end integration test pairing the real `label-printer-platform` server + worker
//! with the real `lp-agent` `PlatformClient` + `DeviceManager` + `MockUsbBackend`.
//! No real hardware or fixed local ports are used.

use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{AppState, api, config::Config, worker};
use lp_agent::{
    catalog::CatalogStore,
    client::{ClientConfig, PlatformClient, enroll_agent},
    session::{DeviceManager, SessionConfig},
    state::{StateStore, WriteJournal},
    usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame, epson_status_78b},
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::watch};

fn tiny_png_b64(width: u32, height: u32) -> String {
    // Minimal uncompressed-free valid grayscale PNG via `flate2` isn't in lp-agent dev-deps,
    // so build a valid 1-color PNG using `label_printer_platform`'s own preview/raster?
    // Even simpler: pre-encode a real 32x32 PNG or use CRC32 + stored deflate block!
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
        raw.push(0); // filter: None
        for x in 0..width {
            raw.push(if (x + y) % 7 == 0 { 0 } else { 255 });
        }
    }
    // Wrap raw scanlines in valid zlib stored blocks (max 65535 bytes per block).
    let mut zlib = vec![0x78, 0x01];
    let mut pos = 0;
    while pos < raw.len() {
        let end = (pos + 65535).min(raw.len());
        let is_final = end == raw.len();
        let len = (end - pos) as u16;
        zlib.push(if is_final { 1 } else { 0 });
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
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]); // 8-bit grayscale
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    STANDARD.encode(png)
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
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline {
        if cond().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("e2e condition timed out after 10s: {label}");
}

#[tokio::test]
async fn real_platform_and_real_lp_agent_enroll_autoregister_probe_and_print_brother_and_epson() {
    // 1. Start real platform HTTP/WS server + job worker.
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

    // 2. Issue a one-time pair code via admin API, then enroll the real lp-agent client.
    let (pc_status, pc_body) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/agents/pair-codes",
        None,
    )
    .await;
    assert_eq!(pc_status, StatusCode::CREATED, "{pc_body}");
    let pair_code = pc_body["pair_code"].as_str().unwrap().to_owned();

    let agent_dir = std::env::temp_dir().join(format!("lp-agent-e2e-{}", uuid::Uuid::new_v4()));
    let state_store = StateStore::new(&agent_dir);
    let creds = enroll_agent(&base, &pair_code, None, true, &state_store)
        .await
        .expect("real lp-agent enrollment");

    // 3. Prepare MockUsbBackend with simulated Brother PT-P950NW and Epson LW-Z5000.
    let backend = Arc::new(MockUsbBackend::new());

    let mut brother = MockUsbDevice::brother_pt_p950nw("BR950E2E");
    let brother_key = brother.summary.device_key.clone();
    // Initial auto-probe reply + pre-print status check + 3-frame completion sequence.
    let b_ready = brother_status_frame(0x70, 12, 1, 0x00, 0x00, 0, 0);
    let b_printing = brother_status_frame(0x70, 12, 1, 0x06, 0x01, 0, 0);
    let b_done = brother_status_frame(0x70, 12, 1, 0x01, 0x00, 0, 0);
    let b_waiting = brother_status_frame(0x70, 12, 1, 0x06, 0x00, 0, 0);
    brother.push_bulk_read(b_ready.clone()); // auto-register probe
    brother.push_bulk_read(b_ready.clone()); // worker preflight probe
    brother.push_bulk_read(b_ready.clone()); // agent pre-check before write
    brother.push_bulk_read(b_printing);
    brother.push_bulk_read(b_done);
    brother.push_bulk_read(b_waiting);
    backend.attach(brother);

    let mut epson = MockUsbDevice::epson_lw_z5000("EP5000E2E");
    let epson_key = epson.summary.device_key.clone();
    // Stay idle during auto-register/probe so background probes never observe mid-print motion.
    epson.fallback_status = Some(epson_status_78b(0, 0, 5, 0, 0));
    backend.attach(epson);

    let manager = DeviceManager::new(
        backend.clone(),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    );
    let mut cfg = ClientConfig::from_credentials(creds.clone());
    cfg.hostname = "e2e-workstation".into();
    let client = PlatformClient::new(cfg, manager).expect("PlatformClient::new");
    let (agent_stop_tx, agent_stop_rx) = watch::channel(false);
    let agent_task = tokio::spawn(async move { client.run(agent_stop_rx).await });

    // 4. Wait until both printers auto-register and finish initial read-only probe to `ready`.
    wait_for("auto-register and probe", || async {
        let printers = state.store.printers().unwrap();
        printers.len() == 2 && printers.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = state.store.printers().unwrap();
    let p_brother = printers
        .iter()
        .find(|p| p.config.model == "PT-P950NW")
        .unwrap()
        .clone();
    let p_epson = printers
        .iter()
        .find(|p| p.config.model == "LW-Z5000")
        .unwrap()
        .clone();
    assert!(p_brother.config.name.starts_with("PT-P950NW-"));
    assert!(p_epson.config.name.starts_with("LW-Z5000-"));
    assert_eq!(p_brother.config.media_width_mm, Some(12));
    assert_eq!(p_epson.config.media_width_mm, Some(24));

    // 5. Submit native print jobs through platform HTTP API to BOTH printers and verify completion.
    let b_page = tiny_png_b64(100, 150);
    let (code, b_prev) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/print/preview",
        Some(json!({"printer_id": p_brother.id, "pages_base64": [&b_page], "copies": 1})),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{b_prev}");
    let (code, b_job) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": p_brother.id,
            "name": "E2E Brother Print",
            "pages_base64": [&b_page],
            "copies": 1,
            "settings": b_prev["effective_settings"],
            "media_signature": b_prev["media_signature"],
            "target_fingerprint": b_prev["target_fingerprint"],
            "idempotency_key": "e2e-brother-1"
        })),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{b_job}");
    let b_job_id = b_job["job"]["id"].as_str().unwrap().to_owned();

    // Script Epson print status sequence right before submitting the Epson job:
    // worker preflight (st=0,pp=0) -> agent pre-check (st=0,pp=0) -> post-lock baseline (st=0,pp=0)
    // -> printing motion (st=1,pp=0) -> done (st=0,pp=1).
    backend.with_device(&epson_key, |d| {
        d.status_replies.clear();
        d.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
        d.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
        d.push_status_reply(epson_status_78b(0, 0, 5, 0, 0));
        d.push_status_reply(epson_status_78b(1, 0, 5, 0, 0));
        d.push_status_reply(epson_status_78b(0, 0, 5, 0, 1));
        d.fallback_status = Some(epson_status_78b(0, 0, 5, 0, 1));
    });

    let e_page = tiny_png_b64(200, 240);
    let (code, e_prev) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/print/preview",
        Some(json!({"printer_id": p_epson.id, "pages_base64": [&e_page], "copies": 1})),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{e_prev}");
    let (code, e_job) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": p_epson.id,
            "name": "E2E Epson Print",
            "pages_base64": [&e_page],
            "copies": 1,
            "settings": e_prev["effective_settings"],
            "media_signature": e_prev["media_signature"],
            "target_fingerprint": e_prev["target_fingerprint"],
            "idempotency_key": "e2e-epson-1"
        })),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{e_job}");
    let e_job_id = e_job["job"]["id"].as_str().unwrap().to_owned();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let bj = state.store.job(&b_job_id).unwrap().unwrap();
        let ej = state.store.job(&e_job_id).unwrap().unwrap();
        if bj.status == "completed" && ej.status == "completed" {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("e2e print timeout: brother={bj:?}, epson={ej:?}");
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }

    // Verify real raster payloads actually reached the simulated USB devices!
    assert!(backend.written_bytes(&brother_key).len() > 200);
    assert!(backend.written_bytes(&epson_key).len() > 200);

    // Clean shutdown.
    let _ = agent_stop_tx.send(true);
    let _ = worker_stop_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(3), agent_task).await;
    server_task.abort();
    worker_task.abort();
    let _ = std::fs::remove_dir_all(&agent_dir);
}
