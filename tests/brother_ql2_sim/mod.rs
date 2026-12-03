//! Loopback TCP simulator and HTTP helpers for Brother QL2 integration tests.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    AppState, api,
    config::{Config, PortRange},
    model::{Job, Printer, PrinterInput},
    models,
    protocol::brother_ql2::{self, QL2_INVALIDATE_BYTES, Ql2Model},
    worker,
};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};
use tower::ServiceExt;

pub fn test_app() -> (AppState, Router) {
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: vec![PortRange::range(1024, 65535)],
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    (state.clone(), api::router(state))
}

pub async fn call(
    router: &Router,
    token: &str,
    method: Method,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    let body = match payload {
        Some(value) => {
            req = req.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&value).unwrap())
        }
        None => Body::empty(),
    };
    let resp = router
        .clone()
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
    let val = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, val)
}

pub fn png_b64(width: u32, height: u32) -> String {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for y in (height / 4)..(height * 3 / 4).max(1) {
        for x in (width / 4)..(width * 3 / 4).max(1) {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

pub async fn run_one_job(state: &AppState) {
    let (job, printer) = state.store.claim().unwrap().expect("claimable job");
    let _ = worker::execute(state, &job, &printer).await;
}

pub fn confirmed_pages(job: &Job) -> Option<usize> {
    job.native.as_ref().and_then(|n| {
        n.recovery
            .as_ref()
            .and_then(|r| r.confirmed_completed_pages)
            .or(n.confirmed_pages)
    })
}

pub fn mock_printer(model: &str, width: Option<u8>) -> Printer {
    Printer {
        id: format!("mock-{model}"),
        config: PrinterInput {
            name: model.into(),
            manufacturer: "Brother".into(),
            model: model.into(),
            location: String::new(),
            adapter: models::ADAPTER_BROTHER_QL2.into(),
            endpoint: "agent://mock/usb".into(),
            web_url: None,
            media_width_mm: width,
            enabled: true,
        },
        status: "ready".into(),
        last_error: None,
        last_seen: None,
        capabilities: json!({}),
        created_at: 0,
    }
}

pub async fn probe_printer(router: &Router, tok: &str, pid: &str) -> (StatusCode, Value) {
    call(
        router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await
}

pub async fn preview_req(
    router: &Router,
    tok: &str,
    pid: &str,
    img: &str,
    copies: u16,
    settings: Value,
) -> (StatusCode, Value) {
    call(
        router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(pid, img, copies, settings)),
    )
    .await
}

pub async fn add_printer(
    router: &Router,
    tok: &str,
    adapter: &str,
    model: &str,
    endpoint: &str,
    width: Value,
) -> (StatusCode, Value) {
    let body = json!({
        "name": model,
        "manufacturer": "Brother",
        "model": model,
        "location": "",
        "adapter": adapter,
        "endpoint": endpoint,
        "web_url": null,
        "media_width_mm": width,
        "enabled": true
    });
    call(router, tok, Method::POST, "/api/printers", Some(body)).await
}

pub fn preview_body(pid: &str, img: &str, copies: u16, settings: Value) -> Value {
    json!({"printer_id": pid, "pages_base64": [img], "copies": copies, "settings": settings})
}

pub fn native_job_body(
    pid: &str,
    name: &str,
    img: &str,
    copies: u16,
    key: &str,
    prev: &Value,
) -> Value {
    json!({
        "printer_id": pid,
        "name": name,
        "pages_base64": [img],
        "copies": copies,
        "settings": prev["effective_settings"],
        "idempotency_key": key,
        "media_signature": prev["media_signature"],
        "target_fingerprint": prev["target_fingerprint"]
    })
}

#[derive(Clone, Debug)]
pub struct Ql2SimState {
    pub media_type: u8,
    pub width_code: u8,
    pub length_code: u8,
    pub two_color: bool,
    pub supports_mode9: bool,
    pub remaining_raw: u8,
    pub error_1: u8,
    pub extended_error: u8,
    pub fail_on_page: Option<usize>,
}

impl Ql2SimState {
    pub fn continuous(width_code: u8, two_color: bool, supports_mode9: bool) -> Self {
        Self {
            media_type: 0x4A,
            width_code,
            length_code: 0,
            two_color,
            supports_mode9,
            remaining_raw: 0x55, // 85.0%
            error_1: 0,
            extended_error: 0,
            fail_on_page: None,
        }
    }

    pub fn die_cut(width_code: u8, length_code: u8, supports_mode9: bool) -> Self {
        Self {
            media_type: 0x4B,
            width_code,
            length_code,
            two_color: false,
            supports_mode9,
            remaining_raw: 0x67, // 76.0%
            error_1: 0,
            extended_error: 0,
            fail_on_page: None,
        }
    }
}

fn ql2_frame(
    model: &Ql2Model,
    st: &Ql2SimState,
    status_type: u8,
    phase: u8,
    err1: u8,
    ext_err: u8,
) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, model.series_code, model.model_code, 0x30]);
    f[7] = ext_err;
    f[8] = err1;
    f[10] = st.width_code;
    f[11] = st.media_type;
    f[15] = u8::from(st.supports_mode9);
    f[16] = st.remaining_raw;
    f[17] = st.length_code;
    f[18] = status_type;
    f[19] = phase;
    f[25] = if st.two_color { 0x81 } else { 0x01 };
    f
}

fn try_consume_ql2_page(buf: &[u8]) -> Option<(usize, u8)> {
    let mut i = 0usize;
    while i < buf.len() && buf[i] == 0x00 {
        i += 1;
    }
    if i + 2 <= buf.len() && buf[i..i + 2] == [0x1B, 0x40] {
        i += 2;
    }
    let mut saw_info = false;
    while i < buf.len() {
        match buf[i] {
            0x1B => {
                if i + 3 > buf.len() {
                    return None;
                }
                if buf[i + 1] == 0x5E && buf[i + 2] == 0x39 {
                    if i + 5 > buf.len() {
                        return None;
                    }
                    let n = usize::from(u16::from_le_bytes([buf[i + 3], buf[i + 4]]));
                    if i + 5 + n > buf.len() {
                        return None;
                    }
                    i += 5 + n;
                } else if buf[i + 1] == 0x69 {
                    let len = match buf[i + 2] {
                        0x7A => 13,
                        0x55 | 0x4C => 6,
                        0x64 => 5,
                        0x61 | 0x21 | 0x70 | 0x4B | 0x4D | 0x41 => 4,
                        0x11 => {
                            if i + 8 > buf.len() {
                                return None;
                            }
                            8 + usize::from(u16::from_le_bytes([buf[i + 6], buf[i + 7]]))
                        }
                        0x43 => {
                            if i + 4 > buf.len() {
                                return None;
                            }
                            4 + 3 * usize::from(buf[i + 3])
                        }
                        _ => 3,
                    };
                    if i + len > buf.len() {
                        return None;
                    }
                    if buf[i + 2] == 0x7A {
                        saw_info = true;
                    }
                    i += len;
                } else {
                    i += 2;
                }
            }
            0x4D => {
                if i + 2 > buf.len() {
                    return None;
                }
                i += 2;
            }
            0x67 => {
                if i + 3 > buf.len() {
                    return None;
                }
                let n = usize::from(u16::from_be_bytes([buf[i + 1], buf[i + 2]]));
                if i + 3 + n > buf.len() {
                    return None;
                }
                i += 3 + n;
            }
            0x5A => i += 1,
            0x0C | 0x1A if saw_info => return Some((i + 1, buf[i])),
            _ => i += 1,
        }
    }
    None
}

pub struct Ql2SimHandle {
    pub endpoint: String,
    pub recorded_prints: Arc<Mutex<Vec<u8>>>,
    pub recorded_cancels: Arc<Mutex<Vec<Vec<u8>>>>,
    pub task: JoinHandle<()>,
}

pub async fn spawn_ql2_sim(
    model: &'static Ql2Model,
    sim_state: Arc<Mutex<Ql2SimState>>,
) -> Ql2SimHandle {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let recorded_prints = Arc::new(Mutex::new(Vec::<u8>::new()));
    let recorded_cancels = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let prints_clone = recorded_prints.clone();
    let cancels_clone = recorded_cancels.clone();
    let cancel_wire = brother_ql2::cancel_command();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (sim_state, prints, cancels, cancel_wire) = (
                sim_state.clone(),
                prints_clone.clone(),
                cancels_clone.clone(),
                cancel_wire.clone(),
            );
            tokio::spawn(async move {
                let (mut buf, mut tmp, mut pages) = (Vec::new(), [0u8; 4096], 0usize);
                loop {
                    let Ok(n) = socket.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    while !buf.is_empty() {
                        if buf.starts_with(&[0x1B, 0x69, 0x53]) {
                            buf.drain(..3);
                            let st = sim_state.lock().unwrap().clone();
                            let f =
                                ql2_frame(model, &st, 0x00, 0x00, st.error_1, st.extended_error);
                            if socket.write_all(&f).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        if buf.starts_with(&cancel_wire) {
                            let bytes: Vec<u8> = buf.drain(..cancel_wire.len()).collect();
                            cancels.lock().unwrap().push(bytes);
                            continue;
                        }
                        if buf.len() < QL2_INVALIDATE_BYTES + 3 && buf.iter().all(|&b| b == 0x00) {
                            break;
                        }
                        let Some((consumed, _)) = try_consume_ql2_page(&buf) else {
                            break;
                        };
                        let page_bytes: Vec<u8> = buf.drain(..consumed).collect();
                        prints.lock().unwrap().extend_from_slice(&page_bytes);
                        pages += 1;
                        let st = sim_state.lock().unwrap().clone();
                        if st.fail_on_page == Some(pages) {
                            let _ = socket
                                .write_all(&ql2_frame(model, &st, 0x06, 0x01, 0x00, 0x00))
                                .await;
                            let _ = socket
                                .write_all(&ql2_frame(model, &st, 0x02, 0x01, 0x00, 0x1D))
                                .await;
                            return;
                        }
                        for (status_type, phase) in [(0x06, 0x01), (0x01, 0x00), (0x06, 0x00)] {
                            if socket
                                .write_all(&ql2_frame(model, &st, status_type, phase, 0x00, 0x00))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            });
        }
    });
    Ql2SimHandle {
        endpoint,
        recorded_prints,
        recorded_cancels,
        task,
    }
}
