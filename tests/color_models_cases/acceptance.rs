//! P9 full-chain acceptance gap tests:
//! 1. VC-500W multi-page × multi-copy collated output & mid-job disconnect resume with source_ref.
//! 2. QL-820NWB bicolor multi-page × multi-copy & mid-job disconnect -> needs_review -> resume.
//! 3. Strict cross-schema & cross-editor isolation between mono (v1) and color (v2) documents.
use crate::color_models_sim::{
    VcSimState, add_printer, call, confirmed_pages, decode_ql_two_color_wire_page, run_one_job,
    solid_rgb_png_b64, spawn_ql_bicolor_sim_with_drop, spawn_vc500w_sim, test_app,
};
use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::models;
use serde_json::{Value, json};
use std::{
    io::Cursor,
    sync::{Arc, Mutex},
};

fn half_ink_png_b64(width: u32, height: u32, ink_rgba: [u8; 4]) -> String {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for y in 0..height {
        for x in 0..(width / 2) {
            img.put_pixel(x, y, Rgba(ink_rgba));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

fn color_v2_doc() -> Value {
    json!({
        "schema_version": 2,
        "color_mode": "full_color",
        "canvas": {
            "width_mm": 50.0, "length_mm": 85.0, "auto_length": false,
            "orientation": "horizontal", "margin_preset": "small",
            "margin_mm": {"top": 2.0, "right": 2.0, "bottom": 2.0, "left": 2.0},
            "bleed_mm": 0.0, "reference_dpi": 313
        },
        "background": {"kind": "color", "color": "#FFFFFF"},
        "frame": null,
        "objects": [],
        "print_prefs": {"mode": "vivid", "brightness": 0, "color_balance": [0, 0, 0], "cut_mode": "full"}
    })
}

fn mono_v1_doc() -> Value {
    json!({
        "schema_version": 1, "width_mm": 60.0, "height_mm": 24.0,
        "dpi": 360, "type_id": "general", "objects": []
    })
}

#[tokio::test]
async fn vc500w_multipage_multicopy_and_disconnect_resume_with_source_ref() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    let sim_state = Arc::new(Mutex::new(VcSimState::default()));
    let (endpoint, _port, _sim_task) = spawn_vc500w_sim(Arc::clone(&sim_state)).await;
    let (st, created) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_VC500W,
        "VC-500W",
        &endpoint,
        json!(50),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let pid = created["id"].as_str().unwrap().to_owned();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let page_red = solid_rgb_png_b64(1060, 640, [215, 45, 45]);
    let page_blue = solid_rgb_png_b64(1060, 640, [35, 95, 220]);
    let draft_id = uuid::Uuid::new_v4().to_string();

    // 1. Multi-page (2) × multi-copy (2) collated job = 4 distinct prints with auto half-cut on 1..3.
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&page_red, &page_blue],
            "copies": 2,
            "settings": {"mode":"vivid","cut_mode":"each_label","half_cut":false,"collate":true},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["output_order"], json!([0, 1, 0, 1]));
    assert_eq!(prev["half_cut_after"], json!([true, true, true, false]));
    assert_eq!(prev["cut_after"], json!([false, false, false, true]));

    let (st, enq) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "VC-500W 多页多份",
            "pages_base64": [&page_red, &page_blue],
            "copies": 2,
            "settings": prev["effective_settings"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": "vc500w-p9-multi-001",
            "source_ref": {"source_kind": "color_editor", "draft_id": draft_id},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq}");
    let jid = enq["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;
    let done = state.store.job(&jid).unwrap().unwrap();
    assert_eq!(done.status, "completed", "detail: {:?}", done.detail);

    {
        let guard = sim_state.lock().unwrap();
        assert_eq!(guard.recorded_prints.len(), 4);
        assert_eq!(&guard.recorded_prints[0].rgb[..3], &[215, 45, 45]);
        assert_eq!(&guard.recorded_prints[1].rgb[..3], &[35, 95, 220]);
        assert_eq!(&guard.recorded_prints[2].rgb[..3], &[215, 45, 45]);
        assert_eq!(&guard.recorded_prints[3].rgb[..3], &[35, 95, 220]);
        for (idx, item) in guard.recorded_prints.iter().enumerate().take(3) {
            assert!(
                item.xml.contains("<cutmode>half</cutmode>"),
                "page {idx} should half-cut"
            );
        }
        assert!(
            guard.recorded_prints[3]
                .xml
                .contains("<cutmode>full</cutmode>"),
            "last page must full-cut"
        );
    }

    // 2. Disconnect on output page 3 of 4 -> needs_review (confirmed=2) -> recovery carries source_ref -> resume sends pages 3 & 4 only.
    {
        let mut guard = sim_state.lock().unwrap();
        guard.print_count = 0;
        guard.drop_on_print_index = Some(3);
        guard.recorded_prints.clear();
    }
    let (st, enq_drop) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "VC-500W 多页断连恢复",
            "pages_base64": [&page_red, &page_blue],
            "copies": 2,
            "settings": prev["effective_settings"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": "vc500w-p9-multi-drop-001",
            "source_ref": {"source_kind": "color_editor", "draft_id": draft_id},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq_drop}");
    let drop_id = enq_drop["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;

    let uncertain = state.store.job(&drop_id).unwrap().unwrap();
    assert_eq!(uncertain.status, "needs_review");
    assert_eq!(confirmed_pages(&uncertain), Some(2));

    let (st, rec_opts) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{drop_id}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec_opts}");
    assert_eq!(rec_opts["can_recover"], true);
    assert_eq!(rec_opts["default_resume_page"], 3);
    assert_eq!(rec_opts["total_pages"], 4);
    assert_eq!(rec_opts["source_ref"]["source_kind"], "color_editor");
    assert_eq!(rec_opts["source_ref"]["draft_id"], draft_id);

    {
        let mut guard = sim_state.lock().unwrap();
        guard.drop_on_print_index = None;
        guard.recorded_prints.clear();
    }
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, recovered) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/jobs/{drop_id}/recover"),
        Some(json!({
            "action": "retry",
            "resume_from_page": 3,
            "confirmed_pages": 2,
            "idempotency_key": "vc500w-p9-multi-retry-001",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{recovered}");
    let cont_id = recovered["continuation_job"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    run_one_job(&state).await;
    let cont_done = state.store.job(&cont_id).unwrap().unwrap();
    assert_eq!(
        cont_done.status, "completed",
        "detail: {:?}",
        cont_done.detail
    );

    let guard = sim_state.lock().unwrap();
    assert_eq!(
        guard.recorded_prints.len(),
        2,
        "must send only remaining 2 pages"
    );
    assert_eq!(&guard.recorded_prints[0].rgb[..3], &[215, 45, 45]);
    assert_eq!(&guard.recorded_prints[1].rgb[..3], &[35, 95, 220]);
}

#[tokio::test]
async fn ql_bicolor_multipage_multicopy_and_disconnect_resume() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let model = models::find(models::ADAPTER_BROTHER_QL, "QL-820NWB")
        .unwrap()
        .brother_ql()
        .unwrap();
    let media_state = Arc::new(Mutex::new((0x0A_u8, 62_u8, 0_u8, false)));
    let drop_on = Arc::new(Mutex::new(None::<usize>));
    let (endpoint, captured_pages, _sim_task) =
        spawn_ql_bicolor_sim_with_drop(model, Arc::clone(&media_state), Arc::clone(&drop_on)).await;

    let (st, created) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL,
        "QL-820NWB",
        &endpoint,
        json!(62),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let pid = created["id"].as_str().unwrap().to_owned();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = call(
        &router,
        tok,
        Method::PUT,
        &format!("/api/printers/{pid}/roll-kind"),
        Some(json!({"roll_media_kind": "dk_2251_bicolor"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let page_black = half_ink_png_b64(200, 696, [0, 0, 0, 255]);
    let page_red = half_ink_png_b64(200, 696, [220, 30, 30, 255]);

    // 1. Multi-page (2) × multi-copy (2) = 4 two-color pages in collated order.
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&page_black, &page_red],
            "copies": 2,
            "settings": {
                "mode": "standard", "cut_mode": "each_label",
                "media_code": "62", "two_color": true, "collate": true
            },
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["output_order"], json!([0, 1, 0, 1]));

    let (st, enq) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "QL-820NWB 双色多页多份",
            "pages_base64": [&page_black, &page_red],
            "copies": 2,
            "settings": prev["effective_settings"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": "ql-bicolor-p9-multi-001",
            "source_ref": {"source_kind": "color_editor", "template_id": "tpl-ql-bicolor"},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq}");
    let jid = enq["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;
    let done = state.store.job(&jid).unwrap().unwrap();
    assert_eq!(done.status, "completed", "detail: {:?}", done.detail);

    let ink_kind = |wire: &[u8]| -> (usize, usize) {
        let (w, black, red, esc_k) = decode_ql_two_color_wire_page(wire, 696, 12, 90);
        assert_eq!(w, 200);
        assert_ne!(esc_k & 0x01, 0, "two-color flag must be set");
        (
            black.iter().filter(|&&b| b == 1).count(),
            red.iter().filter(|&&r| r == 1).count(),
        )
    };
    {
        let pages = captured_pages.lock().unwrap();
        assert_eq!(pages.len(), 4);
        let kinds: Vec<(bool, bool)> = pages
            .iter()
            .map(|p| {
                let (b, r) = ink_kind(p);
                (b > 1000, r > 1000)
            })
            .collect();
        assert_eq!(
            kinds,
            vec![(true, false), (false, true), (true, false), (false, true)]
        );
    }

    // 2. Disconnect on page 6 overall (2nd page of next 4-page job) -> needs_review (confirmed=1) -> manual resume sends remaining 3 pages [red, black, red].
    captured_pages.lock().unwrap().clear();
    *drop_on.lock().unwrap() = Some(6);
    let (st, enq_drop) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "QL-820NWB 双色断连恢复",
            "pages_base64": [&page_black, &page_red],
            "copies": 2,
            "settings": prev["effective_settings"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": "ql-bicolor-p9-drop-001",
            "source_ref": {"source_kind": "color_editor", "template_id": "tpl-ql-bicolor"},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq_drop}");
    let drop_id = enq_drop["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;

    let unc = state.store.job(&drop_id).unwrap().unwrap();
    assert_eq!(unc.status, "needs_review", "expected needs_review: {unc:?}");
    assert_eq!(confirmed_pages(&unc), Some(1));

    let (st, rec_opts) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{drop_id}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec_opts}");
    assert_eq!(rec_opts["can_recover"], true);
    assert_eq!(rec_opts["default_resume_page"], 2);
    assert_eq!(rec_opts["total_pages"], 4);
    assert_eq!(rec_opts["source_ref"]["source_kind"], "color_editor");
    assert_eq!(rec_opts["source_ref"]["template_id"], "tpl-ql-bicolor");

    *drop_on.lock().unwrap() = None;
    captured_pages.lock().unwrap().clear();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, resumed) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/jobs/{drop_id}/recover"),
        Some(json!({
            "action": "retry",
            "resume_from_page": 2,
            "confirmed_pages": 1,
            "idempotency_key": "ql-bicolor-p9-retry-001",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{resumed}");
    let cont_id = resumed["continuation_job"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    run_one_job(&state).await;
    let cont_done = state.store.job(&cont_id).unwrap().unwrap();
    assert_eq!(
        cont_done.status, "completed",
        "detail: {:?}",
        cont_done.detail
    );

    let pages = captured_pages.lock().unwrap();
    assert_eq!(pages.len(), 3, "resume must transmit only pages 2, 3, 4");
    let kinds: Vec<(bool, bool)> = pages
        .iter()
        .map(|p| {
            let (b, r) = ink_kind(p);
            (b > 1000, r > 1000)
        })
        .collect();
    assert_eq!(kinds, vec![(false, true), (true, false), (false, true)]);
}

#[tokio::test]
async fn mono_and_color_documents_and_print_paths_do_not_intermix() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    // 1. Cross-schema template rejection (v2 in mono endpoint, v1 in color endpoint).
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/templates",
        Some(json!({"name": "错放的彩色模板", "document": color_v2_doc()})),
    )
    .await;
    assert!(
        matches!(st, StatusCode::BAD_REQUEST | StatusCode::CONFLICT),
        "mono template endpoint must reject schema v2 color doc, got {st}"
    );
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/templates?editor_kind=color",
        Some(json!({"name": "错放的单色模板", "document": mono_v1_doc()})),
    )
    .await;
    assert!(
        matches!(st, StatusCode::BAD_REQUEST | StatusCode::CONFLICT),
        "color template endpoint must reject schema v1 mono doc, got {st}"
    );

    // 2. Cross-schema draft rejection (v2 in mono endpoint, v1 in color endpoint).
    let draft_a = uuid::Uuid::new_v4().to_string();
    let (st, _) = call(
        &router,
        tok,
        Method::PUT,
        &format!("/api/drafts/{draft_a}"),
        Some(json!({"name": "错放的彩色草稿", "revision": 0, "snapshot": {"document": color_v2_doc()}})),
    )
    .await;
    assert!(
        matches!(st, StatusCode::BAD_REQUEST | StatusCode::CONFLICT),
        "mono draft endpoint must reject schema v2 snapshot, got {st}"
    );
    let draft_b = uuid::Uuid::new_v4().to_string();
    let (st, _) = call(
        &router,
        tok,
        Method::PUT,
        &format!("/api/drafts/{draft_b}?editor_kind=color"),
        Some(json!({"name": "错放的单色草稿", "revision": 0, "snapshot": {"document": mono_v1_doc()}})),
    )
    .await;
    assert!(
        matches!(st, StatusCode::BAD_REQUEST | StatusCode::CONFLICT),
        "color draft endpoint must reject schema v1 snapshot, got {st}"
    );

    // 3. Cross-editor print path isolation: monochrome printer rejects full-color RGB PNG; VC-500W rejects mono bw mode.
    let model = models::find(models::ADAPTER_BROTHER_QL, "QL-820NWB")
        .unwrap()
        .brother_ql()
        .unwrap();
    let media_state = Arc::new(Mutex::new((0x0A_u8, 62_u8, 0_u8, false)));
    let (ql_ep, _pages, _ql_task) =
        spawn_ql_bicolor_sim_with_drop(model, media_state, Arc::new(Mutex::new(None))).await;
    let (st, ql) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL,
        "QL-820NWB",
        &ql_ep,
        json!(62),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let ql_id = ql["id"].as_str().unwrap().to_owned();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{ql_id}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let color_png = solid_rgb_png_b64(200, 696, [40, 120, 220]);
    let (st, body) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": ql_id,
            "pages_base64": [&color_png],
            "copies": 1,
            "settings": {"mode": "standard", "cut_mode": "each_label", "media_code": "62"},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "mono printer must reject RGB color PNG: {body}"
    );

    let vc_sim = Arc::new(Mutex::new(VcSimState::default()));
    let (vc_ep, _port, _vc_task) = spawn_vc500w_sim(vc_sim).await;
    let (st, vc) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_VC500W,
        "VC-500W",
        &vc_ep,
        json!(50),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let vc_id = vc["id"].as_str().unwrap().to_owned();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{vc_id}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let vc_png = solid_rgb_png_b64(1060, 640, [40, 120, 220]);
    let (st, body) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": vc_id,
            "pages_base64": [&vc_png],
            "copies": 1,
            "settings": {"mode": "fast", "cut_mode": "each_label"},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "VC-500W must reject mono fast mode: {body}"
    );
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": vc_id,
            "pages_base64": [&vc_png],
            "copies": 1,
            "settings": {"mode": "bw", "cut_mode": "each_label"},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
}
