//! Loopback TCP simulator and HTTP helpers for Brother TD / RJ integration tests.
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
    protocol::brother_tdrj::{self, MEDIA_COMMAND_PREFIX, TdRjModel},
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

pub async fn add_printer(
    router: &Router,
    tok: &str,
    model: &str,
    endpoint: &str,
    width: Value,
) -> (StatusCode, Value) {
    let body = json!({
        "name": model, "manufacturer": "Brother", "model": model, "location": "",
        "adapter": "brother_tdrj", "endpoint": endpoint, "web_url": null,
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

pub fn tdrj_status_frame(
    model: &TdRjModel,
    (mt, w, l): (u8, u8, u8),
    st: u8,
    ph: u8,
    err1: u8,
) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..5].copy_from_slice(&[0x80, 0x20, 0x42, model.series_code, model.model_code]);
    f[5] = 0x30;
    f[6] = match model.capabilities.battery_format {
        brother_tdrj::BatteryFormat::None => 0x00,
        brother_tdrj::BatteryFormat::Legacy0To4 => 0x04,
        brother_tdrj::BatteryFormat::Td23xxByte6 => 0x30,
        brother_tdrj::BatteryFormat::RjModern
        | brother_tdrj::BatteryFormat::RjModernWithNoBattery => 0x30,
    };
    f[8] = err1;
    f[10] = w;
    f[11] = mt;
    f[17] = l;
    f[18] = st;
    f[19] = ph;
    f
}

/// Builds a valid official-layout 127-byte continuous media block for `td-g-2000` 300 dpi tests.
pub fn official_td2130n_block_b64() -> String {
    let model = brother_tdrj::find_model("TD-2130N").unwrap();
    let paper = brother_tdrj::papers_for_model(model)
        .iter()
        .filter(|p| p.sensor_mode == brother_tdrj::MediaSensorMode::Continuous)
        .max_by_key(|p| p.width_01mm)
        .unwrap();
    let block = brother_tdrj::MediaInfoBlock {
        sensor_id: brother_tdrj::FIXED_SENSOR_ID,
        energy_rank: 5,
        width_mm: ((u32::from(paper.width_01mm) + 5) / 10) as u8,
        length_mm: 0,
        roll_width_mm: paper.roll_width_mm,
        pin_offset_left: paper.pin_offset_left,
        image_area_width_dots: paper.printable_pins,
        image_area_length_dots: 0,
        media_id: paper.paper_id,
        metric_name: paper
            .name_mm
            .strip_prefix("RD ")
            .unwrap_or(paper.name_mm)
            .into(),
        imperial_name: paper
            .name_inch
            .strip_prefix("RD ")
            .unwrap_or(paper.name_inch)
            .into(),
        label_pitch_dots: 0,
        top_margin_dots: paper.top_margin_dots,
        mark_offset_dots: 0,
        mark_height_dots: 0,
        sensor_mode: brother_tdrj::MediaSensorMode::Continuous,
        bottom_margin_dots: paper.bottom_margin_dots,
        sensor_adjust_1: 0,
        sensor_adjust_2: 0,
        head_divide: 0,
        mark_no_check_value: 0,
        wire_sensor_mode_zero: false,
    };
    let raw = brother_tdrj::encode_media_block(&block).unwrap();
    STANDARD.encode(raw)
}

fn try_consume_tdrj_page(buf: &[u8]) -> Option<(usize, u8)> {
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
                    if buf[i + 2] == 0x55 {
                        if i + 132 > buf.len() {
                            return None;
                        }
                        i += 132;
                        continue;
                    }
                    let len = match buf[i + 2] {
                        0x7A => 13,
                        0x64 => 5,
                        0x61 | 0x21 | 0x4D | 0x41 | 0x4B | 0x77 => 4,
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
            0x0C | 0x1A if saw_info => return Some((i + 1, buf[i])),
            _ => i += 1,
        }
    }
    None
}

/// Spawns a loopback bidirectional TCP simulator implementing Brother TD / RJ raster status & pages.
///
/// Updates `media_state` whenever `ESC i U w 01 <127B>` arrives, simulating how real TD / RJ
/// firmware echoes the last host-registered media block in subsequent status frames.
pub async fn spawn_tdrj_sim(
    model: &'static TdRjModel,
    media_state: Arc<Mutex<(u8, u8, u8)>>,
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
                            let f = tdrj_status_frame(model, media, 0x00, 0x00, 0x00);
                            if socket.write_all(&f).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        if buf.starts_with(&[0x1B, 0x69, 0x61, 0xFF]) {
                            let trailer: Vec<u8> = buf.drain(..4).collect();
                            recorded.lock().unwrap().extend_from_slice(&trailer);
                            continue;
                        }
                        let Some((consumed, _)) = try_consume_tdrj_page(&buf) else {
                            break;
                        };
                        let page_bytes: Vec<u8> = buf.drain(..consumed).collect();
                        if let Some(pos) = page_bytes
                            .windows(MEDIA_COMMAND_PREFIX.len())
                            .position(|w| w == MEDIA_COMMAND_PREFIX)
                            && pos + 132 <= page_bytes.len()
                            && let Ok(blk) =
                                brother_tdrj::parse_media_command(&page_bytes[pos..pos + 132])
                        {
                            let mt = match blk.sensor_mode {
                                brother_tdrj::MediaSensorMode::Continuous => 0x4A,
                                _ => 0x4B,
                            };
                            *media_state.lock().unwrap() =
                                (mt, blk.width_mm, blk.length_mm.min(255) as u8);
                        }
                        recorded.lock().unwrap().extend_from_slice(&page_bytes);
                        pages += 1;
                        let media = *media_state.lock().unwrap();
                        if fail_on_page == Some(pages) {
                            let _ = socket
                                .write_all(&tdrj_status_frame(model, media, 0x06, 0x01, 0x00))
                                .await;
                            let _ = socket
                                .write_all(&tdrj_status_frame(model, media, 0x02, 0x01, 0x02))
                                .await;
                            return;
                        }
                        for (st, ph) in [(0x06, 0x01), (0x01, 0x00), (0x06, 0x00)] {
                            if socket
                                .write_all(&tdrj_status_frame(model, media, st, ph, 0x00))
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

/// Seeds a registered TD / RJ printer as `ready` with a parsed idle 32-byte status snapshot so
/// capability and option-rejection tests exercise real validation rather than offline preflight.
pub fn seed_tdrj_ready(state: &AppState, printer_id: &str, model_name: &str) {
    let model = brother_tdrj::find_model(model_name).unwrap();
    let frame = tdrj_status_frame(model, (0x00, 0, 0), 0x00, 0x00, 0x00);
    let parsed = brother_tdrj::parse_status(&frame).unwrap();
    let eval = brother_tdrj::evaluate(&parsed);
    let mut cap = serde_json::to_value(&parsed).unwrap();
    cap["source"] = json!("brother_tdrj_status");
    cap["device_state"] = serde_json::to_value(&eval).unwrap();
    let p = state.store.printer(printer_id).unwrap().unwrap();
    state
        .store
        .probe_result(
            printer_id,
            &p.config.target_fingerprint(),
            "ready",
            Some(cap),
            None,
        )
        .unwrap();
}

/// Waits briefly for the background loopback simulator task to finish reading a trailing command
/// sequence (such as `ESC i a FF`) written right before the client drops the TCP socket.
pub async fn wait_for_wire_suffix(wire: &Arc<Mutex<Vec<u8>>>, suffix: &[u8]) -> Vec<u8> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        let snap = wire.lock().unwrap().clone();
        if snap.ends_with(suffix) {
            return snap;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    wire.lock().unwrap().clone()
}

/// Builds a white monochrome PNG sized to a custom TD / RJ media block's printable area.
pub fn custom_png_b64(
    model_name: &str,
    sensor_mode: brother_tdrj::MediaSensorMode,
    width_mm: f64,
    length_mm: f64,
    top_bottom_mm: f64,
    mark_height_mm: f64,
) -> String {
    let blk = brother_tdrj::build_media_block(
        brother_tdrj::find_model(model_name).unwrap(),
        &brother_tdrj::MediaBlockParams {
            sensor_mode,
            width_mm,
            length_mm,
            top_margin_mm: top_bottom_mm,
            bottom_margin_mm: top_bottom_mm,
            left_margin_mm: 1.5,
            right_margin_mm: 1.5,
            gap_mm: 0.0,
            mark_offset_mm: 0.0,
            mark_height_mm,
        },
    )
    .unwrap();
    let len = if length_mm > 0.0 {
        u32::from(blk.image_area_length_dots)
    } else {
        350
    };
    png_b64(len, u32::from(blk.image_area_width_dots))
}
