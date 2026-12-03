//! Route-level 40 MiB payload limit tests (D4):
//! color/bicolor accept >20 MiB and <=40 MiB (>30 MiB base64 JSON) while monochrome keeps 20 MiB
//! and unrelated `/api/*` routes (such as `/api/data/import`) keep the 30 MiB body limit.
use crate::color_models_sim::{
    VcSimState, add_printer, call, high_entropy_png, spawn_ql_bicolor_sim, spawn_vc500w_sim,
    test_app,
};
use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::models;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

#[tokio::test]
async fn payload_limits_40mib_color_vs_20mib_mono_and_30mib_import() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    let vc_sim_state = Arc::new(Mutex::new(VcSimState::default()));
    let (vc_ep, _, _vc_task) = spawn_vc500w_sim(Arc::clone(&vc_sim_state)).await;
    let (_, vc_p) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_VC500W,
        "VC-500W",
        &vc_ep,
        json!(50),
    )
    .await;
    let vc_id = vc_p["id"].as_str().unwrap().to_owned();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{vc_id}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let ql_media = Arc::new(Mutex::new((0x0Au8, 62u8, 0u8, true)));
    let ql820 = models::find(models::ADAPTER_BROTHER_QL, "QL-820NWB")
        .unwrap()
        .brother_ql()
        .unwrap();
    let (ql_ep, _, _ql_task) = spawn_ql_bicolor_sim(ql820, Arc::clone(&ql_media)).await;
    let (_, ql_p) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL,
        "QL-820NWB",
        &ql_ep,
        json!(62),
    )
    .await;
    let ql_id = ql_p["id"].as_str().unwrap().to_owned();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{ql_id}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    // 3 high-entropy valid PNG pages, each ~8.5 MiB => ~25.5 MiB raw (>20 MiB, <=40 MiB)
    // and ~34 MiB base64 JSON body (>30 MiB old global limit, <56 MiB color route limit).
    let vc_pages: Vec<String> = (1..=3)
        .map(|s| STANDARD.encode(high_entropy_png(4400, 640, s)))
        .collect();
    let vc_raw_total: usize = vc_pages.iter().map(|s| s.len() * 3 / 4).sum();
    assert!(
        vc_raw_total > 21 * 1024 * 1024 && vc_raw_total < 38 * 1024 * 1024,
        "vc_raw_total = {vc_raw_total}"
    );

    // 1. VC-500W /api/print/preview and /api/jobs/native accept ~25 MiB (>30 MiB JSON).
    let (st, prev_vc) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": vc_id,
            "pages_base64": vc_pages,
            "copies": 1,
            "settings": {"mode":"vivid","cut_mode":"each_label"},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "VC-500W >20 MiB preview failed: {prev_vc}"
    );

    let (st, enq_vc) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": vc_id,
            "name": "40MiB 边界全彩任务",
            "pages_base64": vc_pages,
            "copies": 1,
            "settings": prev_vc["effective_settings"],
            "media_signature": prev_vc["media_signature"],
            "target_fingerprint": prev_vc["target_fingerprint"],
            "idempotency_key": "payload-40mib-vc-001",
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "VC-500W >20 MiB enqueue failed: {enq_vc}"
    );

    // 2. /api/export/pdf accepts ~25 MiB (>30 MiB JSON body) in color mode.
    let pdf_pages: Vec<Value> = vc_pages
        .iter()
        .map(|p| json!({"png_base64": p, "width_mm": 350.0, "height_mm": 50.0}))
        .collect();
    let (st, pdf_res) = call(
        &router,
        tok,
        Method::POST,
        "/api/export/pdf",
        Some(json!({"pages": pdf_pages, "title": "large-color", "color_mode": "color"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "color PDF >20 MiB failed: {pdf_res}");
    assert_eq!(pdf_res["pages"], 3);

    // 3. >40 MiB total (5 copies of the ~8.5 MiB page = ~42.5 MiB) is rejected on VC-500W.
    let over_40: Vec<String> = std::iter::repeat_n(vc_pages[0].clone(), 5).collect();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": vc_id,
            "pages_base64": over_40,
            "copies": 1,
            "settings": {"mode":"vivid","cut_mode":"each_label"},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, ">40 MiB must be rejected");

    // 4. Monochrome QL print rejects >20 MiB even though QL-820NWB bicolor accepts >20 MiB.
    let ql_page = STANDARD.encode(high_entropy_png(4100, 696, 99));
    let ql_three: Vec<String> = std::iter::repeat_n(ql_page, 3).collect();
    let (st, prev_ql_bi) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": ql_id,
            "pages_base64": ql_three,
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "QL bicolor >20 MiB failed: {prev_ql_bi}"
    );

    let (st, err_ql_mono) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": ql_id,
            "pages_base64": ql_three,
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62"},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "QL mono >20 MiB must be rejected: {err_ql_mono}"
    );

    // 5. /api/data/import STILL enforces the global 30 MiB body limit with 413.
    let oversized_import = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/data/import")
                .header("authorization", format!("Bearer {tok}"))
                .header("content-type", "application/json")
                .body(Body::from(vec![b' '; 30 * 1024 * 1024 + 1]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oversized_import.status(), StatusCode::PAYLOAD_TOO_LARGE);
}
