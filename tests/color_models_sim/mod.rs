//! Loopback TCP simulators, raster decoders, and HTTP helpers for color model integration tests
//! (Brother VC-500W full-color ZINK and Brother QL-8xx black/red two-color).
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use label_printer_platform::{
    AppState, api,
    config::{Config, PortRange},
    model::Job,
    protocol::{brother_ql, brother_vc500w},
    worker,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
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
    let bytes = to_bytes(resp.into_body(), 64 * 1024 * 1024).await.unwrap();
    let val = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }))
    };
    (status, val)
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

pub fn solid_rgb_png_b64(width: u32, height: u32, rgb: [u8; 3]) -> String {
    let img = RgbImage::from_pixel(width, height, Rgb(rgb));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

/// Generates a rich test RGBA PNG with black, red, white, gray gradient, and pink/orange zones
/// to thoroughly exercise both Threshold and Floyd-Steinberg Dither two-color separation.
pub fn rich_bicolor_test_png_b64(width: u32, height: u32) -> String {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for y in 0..height {
        for x in 0..width {
            let px = if x < width / 4 {
                if y < height / 2 {
                    Rgba([0, 0, 0, 255])
                } else {
                    Rgba([220, 30, 30, 255])
                }
            } else if x < width / 2 {
                let g = ((x * 255) / width) as u8;
                Rgba([g, g, g, 255])
            } else if x < (width * 3) / 4 {
                let r = 210u8;
                let gb = ((y * 180) / height) as u8;
                Rgba([r, gb, gb, 255])
            } else if (x + y) % 7 == 0 {
                Rgba([20, 20, 20, 180])
            } else {
                Rgba([255, 255, 255, 255])
            };
            img.put_pixel(x, y, px);
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

/// Generates a deterministic high-entropy valid RGB8 PNG whose encoded byte size exceeds `min_bytes`
/// without exceeding `MAX_COLOR_PAGE_BYTES`, for testing >20 MiB / <=40 MiB payload budgets.
pub fn high_entropy_png(width: u32, height: u32, seed: u64) -> Vec<u8> {
    let mut raw = vec![0u8; (width as usize) * (height as usize) * 3];
    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
    for chunk in raw.as_chunks_mut::<8>().0 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *chunk = state.to_le_bytes();
    }
    let img = RgbImage::from_raw(width, height, raw).unwrap();
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

// ---------------------------------------------------------------------------
// Brother VC-500W loopback TCP 9100 simulator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct VcRecordedPrint {
    pub xml: String,
    pub rgb: Vec<u8>,
}

pub struct VcSimState {
    pub cassette_type: String,
    pub remain: f64,
    pub drop_on_print_index: Option<usize>,
    pub print_count: usize,
    pub status_queue: VecDeque<(String, String, String)>,
    pub recorded_prints: Vec<VcRecordedPrint>,
}

impl Default for VcSimState {
    fn default() -> Self {
        Self {
            cassette_type: "2".into(), // 50 mm CZ-1005
            remain: 10.5,
            drop_on_print_index: None,
            print_count: 0,
            status_queue: VecDeque::new(),
            recorded_prints: Vec::new(),
        }
    }
}

fn vc_framed_reply(body: &str) -> Vec<u8> {
    let mut out = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    out.push(0x00);
    out.extend_from_slice(body.as_bytes());
    out
}

fn vc_config_xml(cassette: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <config>\
           <model_name>VC-500W</model_name>\
           <serial_number>SIMVC5001</serial_number>\
           <crossweb_dpi>320</crossweb_dpi>\
           <mediaFeature><cassette_type>{cassette}</cassette_type></mediaFeature>\
           <mediaModes>\
             <mediaMode><mode>vivid</mode><speed>0</speed><lpi>317</lpi></mediaMode>\
             <mediaMode><mode>color</mode><speed>1</speed><lpi>264</lpi></mediaMode>\
           </mediaModes>\
         </config>"
    )
}

fn vc_status_xml(state: &str, stage: &str, err: &str, remain: f64) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <status>\
           <print_state>{state}</print_state>\
           <print_job_stage>{stage}</print_job_stage>\
           <print_job_error>{err}</print_job_error>\
           <remain>{remain:.2}</remain>\
         </status>"
    )
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn extract_tag_usize(xml: &str, tag: &str) -> Option<usize> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml.find(&open)? + open.len();
    let e = xml[s..].find(&close)? + s;
    xml[s..e].trim().parse().ok()
}

pub async fn spawn_vc500w_sim(state: Arc<Mutex<VcSimState>>) -> (String, u16, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let endpoint = format!("tcp://{addr}");
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let st = Arc::clone(&state);
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut tmp = [0u8; 8192];
                let req_end = loop {
                    let Ok(n) = stream.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    req.extend_from_slice(&tmp[..n]);
                    if let Some(p) = find_sub(&req, b"</read>") {
                        break p + b"</read>".len();
                    }
                    if let Some(p) = find_sub(&req, b"</print>") {
                        break p + b"</print>".len();
                    }
                };
                let head = &req[..req_end];
                if head == brother_vc500w::REQUEST_CONFIG_XML {
                    let body = {
                        let guard = st.lock().unwrap();
                        vc_config_xml(&guard.cassette_type)
                    };
                    let _ = stream.write_all(&vc_framed_reply(&body)).await;
                    let _ = stream.flush().await;
                    return;
                }
                if head == brother_vc500w::REQUEST_STATUS_XML {
                    let body = {
                        let mut guard = st.lock().unwrap();
                        let (ps, stage, err) =
                            guard.status_queue.pop_front().unwrap_or_else(|| {
                                ("IDLE".into(), "READY FOR PRINT".into(), "NONE".into())
                            });
                        vc_status_xml(&ps, &stage, &err, guard.remain)
                    };
                    let _ = stream.write_all(&vc_framed_reply(&body)).await;
                    let _ = stream.flush().await;
                    return;
                }
                if let Ok(xml) = std::str::from_utf8(head)
                    && xml.contains("<print>")
                {
                    let (drop_now, expected_size, is_half) = {
                        let mut guard = st.lock().unwrap();
                        guard.print_count += 1;
                        let drop = guard.drop_on_print_index == Some(guard.print_count);
                        (
                            drop,
                            extract_tag_usize(xml, "datasize").unwrap_or(0),
                            xml.contains("<cutmode>half</cutmode>"),
                        )
                    };
                    let _ = stream.write_all(b"<status><code>0</code></status>\0").await;
                    let _ = stream.flush().await;
                    let mut rgb = req[req_end..].to_vec();
                    while rgb.len() < expected_size {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        rgb.extend_from_slice(&tmp[..n]);
                    }
                    if drop_now {
                        // Drop connection before second ACK so client enters uncertain needs_review.
                        return;
                    }
                    let _ = stream.write_all(b"<status><code>0</code></status>\0").await;
                    let _ = stream.flush().await;
                    let mut guard = st.lock().unwrap();
                    guard.recorded_prints.push(VcRecordedPrint {
                        xml: xml.to_owned(),
                        rgb,
                    });
                    guard
                        .status_queue
                        .push_back(("BUSY".into(), "PRINTING".into(), "NONE".into()));
                    let done_stage = if is_half { "READY_FOR_CUT" } else { "SUCCESS" };
                    guard
                        .status_queue
                        .push_back(("IDLE".into(), done_stage.into(), "NONE".into()));
                }
            });
        }
    });
    (endpoint, addr.port(), handle)
}

// ---------------------------------------------------------------------------
// Brother QL-8xx loopback TCP simulator (supports monochrome `g` + two-color `w`)
// ---------------------------------------------------------------------------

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
            0x67 | 0x77 => {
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

pub async fn spawn_ql_bicolor_sim(
    model: &'static brother_ql::QlModel,
    media_state: Arc<Mutex<(u8, u8, u8, bool)>>,
) -> (String, Arc<Mutex<Vec<Vec<u8>>>>, JoinHandle<()>) {
    spawn_ql_bicolor_sim_with_drop(model, media_state, Arc::new(Mutex::new(None))).await
}

pub async fn spawn_ql_bicolor_sim_with_drop(
    model: &'static brother_ql::QlModel,
    media_state: Arc<Mutex<(u8, u8, u8, bool)>>,
    drop_on_page_index: Arc<Mutex<Option<usize>>>,
) -> (String, Arc<Mutex<Vec<Vec<u8>>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let pages_out = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let recorded = Arc::clone(&pages_out);
    let page_counter = Arc::new(Mutex::new(0usize));
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (media_state, recorded, drop_on_page_index, page_counter) = (
                Arc::clone(&media_state),
                Arc::clone(&recorded),
                Arc::clone(&drop_on_page_index),
                Arc::clone(&page_counter),
            );
            tokio::spawn(async move {
                let (mut buf, mut tmp) = (Vec::new(), [0u8; 8192]);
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
                            if socket
                                .write_all(&ql_frame(model, media, 0x00, 0x00, 0x00))
                                .await
                                .is_err()
                            {
                                return;
                            }
                            continue;
                        }
                        let Some((consumed, _)) = try_consume_ql_page(&buf) else {
                            break;
                        };
                        let page_bytes: Vec<u8> = buf.drain(..consumed).collect();
                        let should_drop = {
                            let mut count = page_counter.lock().unwrap();
                            *count += 1;
                            *drop_on_page_index.lock().unwrap() == Some(*count)
                        };
                        if should_drop {
                            // Drop before sending print-complete status so worker marks needs_review.
                            return;
                        }
                        recorded.lock().unwrap().push(page_bytes);
                        let media = *media_state.lock().unwrap();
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
    (endpoint, pages_out, handle)
}

fn unpack_packbits(src: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() {
        let header = src[i] as i8;
        i += 1;
        if header >= 0 {
            let count = (header as usize) + 1;
            out.extend_from_slice(&src[i..i + count]);
            i += count;
        } else if header != -128 {
            let count = (1i16 - i16::from(header)) as usize;
            let val = src[i];
            i += 1;
            out.extend(std::iter::repeat_n(val, count));
        }
    }
    assert_eq!(out.len(), expected_len, "unpacked raster line byte length");
    out
}

/// Decodes `w 01 / w 02` raster lines from a captured QL-8xx wire page into row-major
/// `(width, black_plane, red_plane)` over the printable 696-pin band (`right_margin_pins = 12`).
pub fn decode_ql_two_color_wire_page(
    wire: &[u8],
    height: u32,
    right_margin_pins: u32,
    line_bytes: usize,
) -> (u32, Vec<u8>, Vec<u8>, u8) {
    let mut i = 0usize;
    while i < wire.len() && wire[i] == 0x00 {
        i += 1;
    }
    if i + 2 <= wire.len() && wire[i..i + 2] == [0x1B, 0x40] {
        i += 2;
    }
    let mut tiff = false;
    let mut esc_k = 0u8;
    let mut black_cols: Vec<Vec<u8>> = Vec::new();
    let mut red_cols: Vec<Vec<u8>> = Vec::new();
    while i < wire.len() {
        match wire[i] {
            0x1B => {
                if wire[i + 1] == 0x69 {
                    if wire[i + 2] == 0x4B {
                        esc_k = wire[i + 3];
                    }
                    let len = match wire[i + 2] {
                        0x7A => 13,
                        0x64 => 5,
                        0x61 | 0x21 | 0x4D | 0x41 | 0x4B => 4,
                        _ => 3,
                    };
                    i += len;
                } else {
                    i += 2;
                }
            }
            0x4D => {
                tiff = wire[i + 1] == 0x02;
                i += 2;
            }
            0x77 => {
                let plane = wire[i + 1];
                let len = usize::from(wire[i + 2]);
                let raw = &wire[i + 3..i + 3 + len];
                let unpacked = if tiff {
                    unpack_packbits(raw, line_bytes)
                } else {
                    raw.to_vec()
                };
                match plane {
                    0x01 => black_cols.push(unpacked),
                    0x02 => red_cols.push(unpacked),
                    other => panic!("unexpected w plane {other:#x}"),
                }
                i += 3 + len;
            }
            0x0C | 0x1A => break,
            _ => i += 1,
        }
    }
    assert_eq!(black_cols.len(), red_cols.len(), "paired w 01/02 lines");
    let width = black_cols.len() as u32;
    let mut black_plane = vec![0u8; (width as usize) * (height as usize)];
    let mut red_plane = vec![0u8; (width as usize) * (height as usize)];
    for x in 0..width as usize {
        for y in 0..height as usize {
            let pin = right_margin_pins + y as u32;
            let bit = 0x80 >> (pin % 8);
            let byte_idx = (pin / 8) as usize;
            let b = u8::from((black_cols[x][byte_idx] & bit) != 0);
            let r = u8::from((red_cols[x][byte_idx] & bit) != 0);
            assert!(
                !(b == 1 && r == 1),
                "mutually exclusive ink planes at ({x},{y})"
            );
            let px = y * (width as usize) + x;
            black_plane[px] = b;
            red_plane[px] = r;
        }
    }
    (width, black_plane, red_plane, esc_k)
}
