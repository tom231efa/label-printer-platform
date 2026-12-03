//! Full end-to-end concurrency test pairing real `label-printer-platform` server + worker
//! with real `lp-agent` `PlatformClient` + `DeviceManager` + `MockBtClassicBackend`.
//! Verifies strict single-adapter Bluetooth serialization (`max_observed_concurrent == 1`)
//! and live `agent.capabilities` updates on Bluetooth adapter hotplug.

use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{AppState, api, config::Config, worker};
use lp_agent::{
    bt::{
        BtAdapterInfo,
        mock::{BtReadStep, MockBtClassicBackend, MockBtDevice},
    },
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

fn tiny_png_b64(width: u32, height: u32) -> String {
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
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while tokio::time::Instant::now() < deadline {
        if cond().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(35)).await;
    }
    panic!("e2e concurrency timed out after 12s: {label}");
}

async fn submit_bt_job(
    http: &Client,
    base: &str,
    token: &str,
    printer_id: &str,
    key: &str,
) -> String {
    let page = tiny_png_b64(120, 64);
    let (code, prev) = admin_call(
        http,
        base,
        token,
        Method::POST,
        "/api/print/preview",
        Some(json!({ "printer_id": printer_id, "pages_base64": [&page], "copies": 1 })),
    )
    .await;
    assert_eq!(code, StatusCode::OK, "{prev}");
    let (code, job) = admin_call(
        http,
        base,
        token,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": printer_id,
            "name": format!("E2E BT {key}"),
            "pages_base64": [&page],
            "copies": 1,
            "settings": prev["effective_settings"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": key,
        })),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn real_platform_and_real_agent_serialize_two_bt_printers_and_push_adapter_hotplug() {
    let admin_token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: admin_token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 4,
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

    let agent_dir =
        std::env::temp_dir().join(format!("lp-agent-e2e-conc-{}", uuid::Uuid::new_v4()));
    let state_store = StateStore::new(&agent_dir);
    let creds = enroll_agent(&base, &pair_code, None, true, &state_store)
        .await
        .expect("enroll real lp-agent");

    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());
    let ready = brother_status_frame(0x72, 12, 1, 0x00, 0x00, 0, 0);
    let printing = brother_status_frame(0x72, 12, 1, 0x06, 0x01, 0, 0);
    let done = brother_status_frame(0x72, 12, 1, 0x01, 0x00, 0, 0);
    let waiting = brother_status_frame(0x72, 12, 1, 0x06, 0x00, 0, 0);

    let mut d1 = MockBtDevice::brother_pt_p300bt(1).with_adapter_id("hci0");
    d1.summary.connected = true;
    d1.push_read(ready.clone()); // BT discovery refinement probe
    d1.push_read(ready.clone()); // platform initial auto-register probe
    let k1 = bt.attach(d1);

    let mut d2 = MockBtDevice::brother_pt_p300bt(2).with_adapter_id("hci0");
    d2.summary.connected = true;
    d2.push_read(ready.clone()); // BT discovery refinement probe
    d2.push_read(ready.clone()); // platform initial auto-register probe
    let k2 = bt.attach(d2);

    bt.set_adapters(vec![BtAdapterInfo {
        adapter_id: "hci0".into(),
        address: None,
        powered: true,
    }]);

    let manager = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(bt.clone());
    let mut cfg = ClientConfig::from_credentials(creds);
    cfg.hostname = "e2e-bt-conc-host".into();
    cfg.bt_poll_interval = Duration::from_millis(80);
    let client = PlatformClient::new(cfg, manager).expect("PlatformClient::new");
    let (agent_stop_tx, agent_stop_rx) = watch::channel(false);
    let agent_task = tokio::spawn(async move { client.run(agent_stop_rx).await });

    // 1. Both BT printers auto-register and become ready; /api/agents reports bt_classic limit=1.
    wait_for("two BT printers ready", || async {
        let printers = state.store.printers().unwrap();
        printers.len() == 2 && printers.iter().all(|p| p.status == "ready")
    })
    .await;

    let (_, agents_before) =
        admin_call(&http, &base, &admin_token, Method::GET, "/api/agents", None).await;
    let bt_cap = agents_before["items"][0]["capacity"]["transports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["transport"] == "bt_classic")
        .expect("bt_classic capability");
    assert_eq!(bt_cap["limit"], 1);

    // Script both devices' print sequences (with a small delay so both workers overlap in time).
    for key in [&k1, &k2] {
        bt.push_read(key, ready.clone()); // worker preflight probe
        bt.push_read(key, ready.clone()); // agent pre-check
        bt.push_read_step(
            key,
            BtReadStep::DelayData(Duration::from_millis(90), printing.clone()),
        );
        bt.push_read(key, done.clone());
        bt.push_read(key, waiting.clone());
    }

    let printers = state.store.printers().unwrap();
    let p1 = printers
        .iter()
        .find(|p| p.config.endpoint.contains(&k1))
        .unwrap()
        .id
        .clone();
    let p2 = printers
        .iter()
        .find(|p| p.config.endpoint.contains(&k2))
        .unwrap()
        .id
        .clone();

    // 2. Submit both BT jobs simultaneously; real platform + real agent serialize them cleanly.
    let j1 = submit_bt_job(&http, &base, &admin_token, &p1, "e2e-bt-conc-1").await;
    let j2 = submit_bt_job(&http, &base, &admin_token, &p2, "e2e-bt-conc-2").await;

    wait_for("both BT jobs completed", || async {
        state.store.job(&j1).unwrap().unwrap().status == "completed"
            && state.store.job(&j2).unwrap().unwrap().status == "completed"
    })
    .await;

    assert_eq!(
        bt.max_observed_concurrent_connections(),
        1,
        "at most 1 concurrent RFCOMM connection allowed on 1 BT adapter"
    );
    assert!(bt.written_bytes(&k1).len() > 200);
    assert!(bt.written_bytes(&k2).len() > 200);

    // 3. Dynamically plug in a second powered BT adapter -> agent pushes updated capabilities live.
    bt.set_adapters(vec![
        BtAdapterInfo {
            adapter_id: "hci0".into(),
            address: None,
            powered: true,
        },
        BtAdapterInfo {
            adapter_id: "hci1".into(),
            address: None,
            powered: true,
        },
    ]);
    wait_for("live bt_classic capacity updated to 2", || async {
        let (_, body) =
            admin_call(&http, &base, &admin_token, Method::GET, "/api/agents", None).await;
        body["items"][0]["capacity"]["transports"]
            .as_array()
            .and_then(|arr| arr.iter().find(|t| t["transport"] == "bt_classic"))
            .is_some_and(|t| t["limit"] == 2)
    })
    .await;

    let _ = agent_stop_tx.send(true);
    let _ = worker_stop_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(3), agent_task).await;
    server_task.abort();
    worker_task.abort();
    let _ = std::fs::remove_dir_all(&agent_dir);
}
