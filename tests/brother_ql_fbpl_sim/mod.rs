//! Loopback TCP simulators and HTTP helpers for Brother QL & FBPL integration tests.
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
    model::Job,
    protocol::{
        brother_fbpl::{CMD_MODEL_INQUIRY, CMD_STATUS_EXTENDED},
        brother_ql,
    },
    worker,
};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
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

pub async fn add_printer(
    router: &Router,
    tok: &str,
    adapter: &str,
    model: &str,
    endpoint: &str,
    width: Value,
) -> (StatusCode, Value) {
    let body = json!({
        "name": model, "manufacturer": "Brother", "model": model, "location": "",
        "adapter": adapter, "endpoint": endpoint, "web_url": null,
        "media_width_mm": width, "enabled": true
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
        "printer_id": pid, "name": name, "pages_base64": [img], "copies": copies,
        "settings": prev["effective_settings"], "idempotency_key": key,
        "media_signature": prev["media_signature"], "target_fingerprint": prev["target_fingerprint"]
    })
}

fn ql_frame(
    model: &brother_ql::QlModel,
    (mt, w, l, tc): (u8, u8, u8, bool),
    st: u8,
    ph: u8,
    err1: u8,
) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..5].copy_from_slice(&[0x80, 0x20, 0x42, model.series_code, model.model_code]);
    f[5] = 0x30;
    f[8] = err1;
    f[10] = w;
    f[11] = mt;
    f[17] = l;
    f[18] = st;
    f[19] = ph;
    if tc {
        f[25] = 0x80;
    }
    f
}

fn fbpl_frame(b1: u8, b2: u8, b3: u8, b4: u8) -> [u8; 8] {
    [0x02, b1, b2, b3, b4, 0x03, 0x0D, 0x0A]
}

fn try_consume_ql_page(buf: &[u8]) -> Option<(usize, u8)> {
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
                if buf[i + 1] == 0x69 {
                    let len = match buf[i + 2] {
                        0x7A => 13,
                        0x64 => 5,
                        0x61 | 0x21 | 0x4D | 0x41 | 0x4B => 4,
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
                let n = usize::from(buf[i + 2]);
                if i + 3 + n > buf.len() {
                    return None;
                }
                i += 3 + n;
            }
            0x5A => i += 1,
            0x0C | 0x1A if saw_info => {
                let term = buf[i];
                let mut end = i + 1;
                if term == 0x1A
                    && end + 4 <= buf.len()
                    && buf[end..end + 4] == [0x1B, 0x69, 0x61, 0xFF]
                {
                    end += 4;
                }
                return Some((end, term));
            }
            _ => i += 1,
        }
    }
    None
}

pub async fn spawn_ql_sim(
    model: &'static brother_ql::QlModel,
    media_state: Arc<Mutex<(u8, u8, u8, bool)>>,
    fail_on_page: Option<usize>,
) -> (String, Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let recorded = Arc::new(Mutex::new(Vec::<u8>::new()));
    let recorded_out = recorded.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (media_state, recorded) = (media_state.clone(), recorded.clone());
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
                            let media = *media_state.lock().unwrap();
                            let f = ql_frame(model, media, 0x00, 0x00, 0x00);
                            if socket.write_all(&f).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        let Some((consumed, _)) = try_consume_ql_page(&buf) else {
                            break;
                        };
                        let page_bytes: Vec<u8> = buf.drain(..consumed).collect();
                        recorded.lock().unwrap().extend_from_slice(&page_bytes);
                        pages += 1;
                        let media = *media_state.lock().unwrap();
                        if fail_on_page == Some(pages) {
                            let _ = socket
                                .write_all(&ql_frame(model, media, 0x06, 0x01, 0x00))
                                .await;
                            let _ = socket
                                .write_all(&ql_frame(model, media, 0x02, 0x01, 0x01))
                                .await;
                            return;
                        }
                        for (st, ph) in [(0x06, 0x01), (0x01, 0x00), (0x06, 0x00)] {
                            if socket
                                .write_all(&ql_frame(model, media, st, ph, 0x00))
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
    (endpoint, recorded_out, handle)
}

pub async fn spawn_fbpl_sim(
    model_reply: &'static [u8],
    fail_after_print: Arc<AtomicBool>,
) -> (String, Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let recorded = Arc::new(Mutex::new(Vec::<u8>::new()));
    let recorded_out = recorded.clone();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (recorded, fail_after_print) = (recorded.clone(), fail_after_print.clone());
            tokio::spawn(async move {
                let (mut buf, mut tmp) = (Vec::new(), [0u8; 4096]);
                let (post_polls, mut saw_print) = (AtomicUsize::new(0), false);
                loop {
                    let Ok(n) = socket.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    while !buf.is_empty() {
                        if buf.starts_with(&CMD_STATUS_EXTENDED) {
                            buf.drain(..CMD_STATUS_EXTENDED.len());
                            let frame = if saw_print {
                                let p = post_polls.fetch_add(1, Ordering::SeqCst);
                                if fail_after_print.load(Ordering::SeqCst) {
                                    fbpl_frame(0x45, 0x40, 0x40, 0x62)
                                } else if p == 0 {
                                    fbpl_frame(0x50, 0x40, 0x40, 0x40)
                                } else {
                                    fbpl_frame(0x40, 0x40, 0x40, 0x40)
                                }
                            } else {
                                fbpl_frame(0x40, 0x40, 0x40, 0x40)
                            };
                            if socket.write_all(&frame).await.is_err() {
                                return;
                            }
                        } else if buf.starts_with(CMD_MODEL_INQUIRY) {
                            buf.drain(..CMD_MODEL_INQUIRY.len());
                            if socket.write_all(model_reply).await.is_err() {
                                return;
                            }
                        } else {
                            let split = buf
                                .windows(CMD_STATUS_EXTENDED.len())
                                .position(|w| w == CMD_STATUS_EXTENDED)
                                .unwrap_or(buf.len());
                            let chunk: Vec<u8> = buf.drain(..split).collect();
                            let mut guard = recorded.lock().unwrap();
                            guard.extend_from_slice(&chunk);
                            if guard.windows(6).any(|w| w == b"PRINT ") {
                                saw_print = true;
                            }
                        }
                    }
                }
            });
        }
    });
    (endpoint, recorded_out, handle)
}
