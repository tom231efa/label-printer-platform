//! Tests for Epson half-cut depth test print (`POST /api/printers/{id}/half-cut-test`).
//! Uses in-memory SQLite and local synthetic printer states; never contacts any real device.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use label_printer_platform::{
    AppState, api, config::Config, epson_half_cut_test::build_test_label_png, model::PrinterInput,
    native_payload, print_profiles, protocol::epson,
};
use serde_json::{Value, json};
use tower::ServiceExt;

fn test_app() -> (AppState, Router, String) {
    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    let router = api::router(state.clone());
    (state, router, token)
}

async fn api_call(
    router: &Router,
    token: &str,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8080")
        .header("authorization", format!("Bearer {token}"));
    let req_body = if let Some(v) = body {
        builder = builder.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&v).unwrap())
    } else {
        Body::empty()
    };
    let resp = router
        .clone()
        .oneshot(builder.body(req_body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json)
}

fn epson_status(model: &str, width_mm: u8, width_code: u8, media_type: u8, to: u32) -> Value {
    json!({
        "model": model,
        "media_width_mm": width_mm,
        "media_width_code": width_code,
        "media_type": media_type,
        "media_type_name": if media_type == 0 { "Normal" } else { "Ribbon" },
        "status": 0,
        "error": 0,
        "error_remain": 0,
        "completed_pages": 0,
        "printing_page": 0,
        "job_id": 0,
        "tape_color": 1,
        "ribbon_color": 10,
        "is_big_roll": false,
        "receive_buffer_bytes": 4096,
        "warning_code": 0,
        "raw_fields": {"TO": to, "TS": 0, "T8S": 0, "T8O": 0, "T8T": 0, "T8B": 0, "TWS": 0, "BR": 0},
        "warnings": []
    })
}

#[test]
fn test_label_png_uses_exact_printable_height_and_binary_l8_pixels() {
    let png = build_test_label_png(300, 240).unwrap();
    let decoded = image::load_from_memory(&png).unwrap().to_luma8();
    assert_eq!(decoded.width(), 277);
    assert_eq!(decoded.height(), 240);
    assert!(decoded.pixels().all(|p| p[0] == 0 || p[0] == 255));
    assert!(decoded.pixels().any(|p| p[0] == 0));
    assert!(decoded.pixels().any(|p| p[0] == 255));

    // Narrow 4 mm tape (36 dots tall) still produces a clean binary test mark.
    let narrow = build_test_label_png(300, 36).unwrap();
    let narrow_img = image::load_from_memory(&narrow).unwrap().to_luma8();
    assert_eq!(narrow_img.height(), 36);
    assert!(narrow_img.pixels().any(|p| p[0] == 0));
}

#[tokio::test]
async fn half_cut_test_enqueues_valid_half_cut_job_for_supported_epson_model() {
    let (state, router, token) = test_app();
    let p = state
        .store
        .add_printer(PrinterInput {
            name: "Epson Z5000 Sim".into(),
            manufacturer: "Epson".into(),
            model: "LW-Z5000".into(),
            location: "Lab".into(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(24),
            enabled: true,
        })
        .unwrap();
    state
        .store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(epson_status("LW-Z5000", 24, 5, 0, 0)),
            None,
        )
        .unwrap();

    // Model table exposes half_cut_test_print only on models supporting both half-cut & depth setting.
    let (m_status, models_json) = api_call(&router, &token, Method::GET, "/api/models", None).await;
    assert_eq!(m_status, StatusCode::OK);
    let list = models_json.as_array().unwrap();
    let z5000 = list.iter().find(|m| m["model"] == "LW-Z5000").unwrap();
    assert_eq!(z5000["device_settings"]["half_cut_test_print"], true);
    let lw1000p = list.iter().find(|m| m["model"] == "LW-1000P").unwrap();
    assert!(lw1000p["device_settings"].is_null());

    // Enqueue half-cut test job.
    let (status, body) = api_call(
        &router,
        &token,
        Method::POST,
        &format!("/api/printers/{}/half-cut-test", p.id),
        Some(json!({"idempotency_key": "half-cut-test-0001"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["created"], true);
    let job_id = body["job"]["id"].as_str().unwrap();
    let job = state.store.job(job_id).unwrap().unwrap();
    assert_eq!(job.name, "半切试印");
    let native = job.native.as_ref().unwrap();
    assert!(native.settings.half_cut);
    assert_eq!(
        native
            .source_ref
            .as_ref()
            .and_then(|r| r.source_kind.as_deref()),
        Some("half_cut_test")
    );

    // Unpack queued payload and verify the Epson encoder generates cut command C = [2, 2, 1, 1] (EachLabel + HalfCut).
    let payload = state.store.job_payload(job_id).unwrap();
    let pages = native_payload::unpack(&payload).unwrap();
    assert_eq!(pages.len(), 1);
    let opts = print_profiles::epson_options("LW-Z5000", &native.settings).unwrap();
    let encoded = epson::encode_pages("LW-Z5000", &pages, 24, 1, &opts).unwrap();
    assert_eq!(encoded.total_pages, 1);
    assert!(encoded.half_cut_requested);
    let wire = &encoded.groups[0].data;
    // Frame for C=[2,2,1,1]: ESC { 07 'C' 02 02 01 01 checksum '}'
    let c_frame = [0x1b, b'{', 7, b'C', 2, 2, 1, 1, b'C'.wrapping_add(6), b'}'];
    assert!(
        wire.windows(c_frame.len()).any(|w| w == c_frame),
        "encoded wire stream must contain Epson EachLabel+HalfCut C command"
    );

    // Replaying the same idempotency_key returns existing job without creating a duplicate.
    let (dup_status, dup_body) = api_call(
        &router,
        &token,
        Method::POST,
        &format!("/api/printers/{}/half-cut-test", p.id),
        Some(json!({"idempotency_key": "half-cut-test-0001"})),
    )
    .await;
    assert_eq!(dup_status, StatusCode::OK);
    assert_eq!(dup_body["created"], false);
    assert_eq!(dup_body["job"]["id"], job_id);
}

#[tokio::test]
async fn half_cut_test_rejects_unsupported_models_and_cut_prohibited_media() {
    let (state, router, token) = test_app();

    // 1. Epson LW-1000P lacks device_setting_half_cut_depth -> rejected.
    let lw1000 = state
        .store
        .add_printer(PrinterInput {
            name: "LW-1000P Sim".into(),
            manufacturer: "Epson".into(),
            model: "LW-1000P".into(),
            location: "Lab".into(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.2:9100".into(),
            web_url: None,
            media_width_mm: Some(24),
            enabled: true,
        })
        .unwrap();
    state
        .store
        .probe_result(
            &lw1000.id,
            &lw1000.config.target_fingerprint(),
            "ready",
            Some(epson_status("LW-1000P", 24, 5, 0, 0)),
            None,
        )
        .unwrap();
    let (s1, e1) = api_call(
        &router,
        &token,
        Method::POST,
        &format!("/api/printers/{}/half-cut-test", lw1000.id),
        None,
    )
    .await;
    assert_eq!(s1, StatusCode::BAD_REQUEST, "{e1}");

    // 2. Brother PT-P950NW -> rejected.
    let pt = state
        .store
        .add_printer(PrinterInput {
            name: "PT-P950NW Sim".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: "Lab".into(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.3:9100".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    let (s2, e2) = api_call(
        &router,
        &token,
        Method::POST,
        &format!("/api/printers/{}/half-cut-test", pt.id),
        None,
    )
    .await;
    assert_eq!(s2, StatusCode::BAD_REQUEST, "{e2}");

    // 3. LW-Z5000 with Ribbon (146, manual cut only) -> rejected.
    let z_ribbon = state
        .store
        .add_printer(PrinterInput {
            name: "LW-Z5000 Ribbon".into(),
            manufacturer: "Epson".into(),
            model: "LW-Z5000".into(),
            location: "Lab".into(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.4:9100".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    state
        .store
        .probe_result(
            &z_ribbon.id,
            &z_ribbon.config.target_fingerprint(),
            "ready",
            Some(epson_status("LW-Z5000", 12, 3, 146, 0)),
            None,
        )
        .unwrap();
    let (s3, e3) = api_call(
        &router,
        &token,
        Method::POST,
        &format!("/api/printers/{}/half-cut-test", z_ribbon.id),
        None,
    )
    .await;
    assert_eq!(s3, StatusCode::BAD_REQUEST, "{e3}");

    // 4. LW-Z5000 with 36 mm tape & TO bit 0x80 (no half-cut) -> rejected.
    let z36 = state
        .store
        .add_printer(PrinterInput {
            name: "LW-Z5000 36mm TO".into(),
            manufacturer: "Epson".into(),
            model: "LW-Z5000".into(),
            location: "Lab".into(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.5:9100".into(),
            web_url: None,
            media_width_mm: Some(36),
            enabled: true,
        })
        .unwrap();
    state
        .store
        .probe_result(
            &z36.id,
            &z36.config.target_fingerprint(),
            "ready",
            Some(epson_status("LW-Z5000", 36, 6, 0, 0x80)),
            None,
        )
        .unwrap();
    let (s4, e4) = api_call(
        &router,
        &token,
        Method::POST,
        &format!("/api/printers/{}/half-cut-test", z36.id),
        None,
    )
    .await;
    assert_eq!(s4, StatusCode::BAD_REQUEST, "{e4}");
}
