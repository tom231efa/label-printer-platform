//! Brother next-generation QL2 (`brother_ql2`, `ql2-bson`) 62 mm black/red two-color integration
//! tests: catalog, dynamic media-driven `color_capability`, pixel-exact preview-to-wire parity,
//! TIFF PackBits enforcement, restrictions, mono-on-bicolor preservation, 40 MiB budget, and
//! mid-print fault -> `needs_review`.
#[path = "ql2_bicolor_sim.rs"]
mod sim;

use self::sim::{Ql2BicolorSimState, decode_ql2_two_color_wire_page, spawn_ql2_bicolor_sim};
use crate::color_models_sim::{
    add_printer, call, high_entropy_png, rich_bicolor_test_png_b64, run_one_job, solid_rgb_png_b64,
    test_app,
};
use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{models, protocol::brother_ql2};
use serde_json::json;
use std::sync::{Arc, Mutex};

#[tokio::test]
async fn ql2_bicolor_dynamic_capability_pixel_parity_restrictions_mono_and_fault_recovery() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    // 1. Catalog verification: QL-2110/2140NW/2150NWB are bicolor_black_red; QL-2010/4110/4150NWB are monochrome_1bit.
    let (st, models_val) = call(&router, tok, Method::GET, "/api/models", None).await;
    assert_eq!(st, StatusCode::OK);
    let rows = models_val.as_array().unwrap();
    let find_m = |name: &str| rows.iter().find(|m| m["model"] == name).unwrap();
    for cap_bi in ["QL-2110", "QL-2140NW", "QL-2150NWB"] {
        assert_eq!(
            find_m(cap_bi)["color_capability"],
            "bicolor_black_red",
            "{cap_bi}"
        );
    }
    for cap_mono in ["QL-2010", "QL-4110", "QL-4150NWB"] {
        assert_eq!(
            find_m(cap_mono)["color_capability"],
            "monochrome_1bit",
            "{cap_mono}"
        );
    }
    assert_eq!(find_m("QL-2110")["requires_local_agent"], true);
    assert_eq!(find_m("QL-2140NW")["requires_local_agent"], false);
    assert_eq!(find_m("QL-2150NWB")["requires_local_agent"], false);

    // 2. QL-2150NWB starts with 62 mm monochrome roll (byte 25 = 0x01, Mode 9 enabled).
    let sim2150_state = Arc::new(Mutex::new(Ql2BicolorSimState {
        media_type: 0x4A,
        width_code: 62,
        length_code: 0,
        color_mode_code: 0x01,
        supports_mode9: true,
        fail_on_page: None,
    }));
    let (ep2150, pages2150, _task2150) =
        spawn_ql2_bicolor_sim(&brother_ql2::QL_2150NWB, Arc::clone(&sim2150_state)).await;
    let (st, created) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL2,
        "QL-2150NWB",
        &ep2150,
        json!(62),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let pid = created["id"].as_str().unwrap().to_owned();

    let probe = |id: String| {
        let router = router.clone();
        let tok = tok.to_owned();
        async move {
            call(
                &router,
                &tok,
                Method::POST,
                &format!("/api/printers/{id}/probe"),
                None,
            )
            .await
        }
    };
    let printer_row = |id: String| {
        let router = router.clone();
        let tok = tok.to_owned();
        async move {
            let (st, list) = call(&router, &tok, Method::GET, "/api/printers", None).await;
            assert_eq!(st, StatusCode::OK);
            list.as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == id)
                .unwrap()
                .clone()
        }
    };

    assert_eq!(probe(pid.clone()).await.0, StatusCode::OK);
    let row_mono = printer_row(pid.clone()).await;
    assert_eq!(row_mono["color_capability"], "monochrome_1bit");
    assert!(row_mono["roll_media_confirmable"].is_null());

    // QL2 does NOT support classic QL's manual roll-kind confirmation route.
    let (st, _) = call(
        &router,
        tok,
        Method::PUT,
        &format!("/api/printers/{pid}/roll-kind"),
        Some(json!({"roll_media_kind": "dk_2251_bicolor"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    let img_697 = rich_bicolor_test_png_b64(200, 697);
    let (st, err) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_697],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "mono roll must reject two_color: {err}"
    );

    // Undetermined byte 25 = 0x00 without SNMP chip -> conservatively monochrome_1bit.
    sim2150_state.lock().unwrap().color_mode_code = 0x00;
    assert_eq!(probe(pid.clone()).await.0, StatusCode::OK);
    assert_eq!(
        printer_row(pid.clone()).await["color_capability"],
        "monochrome_1bit"
    );

    // 3. Load 62 mm black/red roll (byte 25 = 0x81) -> automatically becomes bicolor_black_red.
    sim2150_state.lock().unwrap().color_mode_code = 0x81;
    assert_eq!(probe(pid.clone()).await.0, StatusCode::OK);
    let row_bi = printer_row(pid.clone()).await;
    assert_eq!(row_bi["color_capability"], "bicolor_black_red");
    assert!(row_bi["roll_media_confirmable"].is_null());

    let (st, caps) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(caps["color_capability"], "bicolor_black_red");
    assert_eq!(caps["modes"][0]["printable_height_points"], 697);
    assert_eq!(caps["modes"][0]["color_capability"], "bicolor_black_red");
    assert_eq!(caps["fields"]["two_color"]["supported"], true);
    assert_eq!(caps["fields"]["bicolor_dither"]["supported"], true);
    assert_eq!(
        caps["fields"]["two_color_modes"]["values"],
        json!(["standard"])
    );
    assert_eq!(caps["limits"]["max_source_bytes"], 40 * 1024 * 1024);
    assert_eq!(caps["limits"]["max_png_bytes"], 16 * 1024 * 1024);

    // Reject HighResolution, HighQuality, and classic QL height 696 in two-color mode.
    for bad_mode in ["high_resolution", "high_quality"] {
        let (st, _) = call(
            &router,
            tok,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pid,
                "pages_base64": [&img_697],
                "copies": 1,
                "settings": {"mode": bad_mode, "cut_mode":"each_label","media_code":"62","two_color":true},
            })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad_mode} must fail");
    }
    let img_696 = rich_bicolor_test_png_b64(200, 696);
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_696],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "legacy 696 height must fail on QL2"
    );

    // 4. Pixel-exact 1:1 preview-to-wire parity across (threshold, dither) x (mirror false, true).
    for (idx, (dither, mirror)) in [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        pages2150.lock().unwrap().clear();
        let (st, prev) = call(
            &router,
            tok,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pid,
                "pages_base64": [&img_697],
                "copies": 1,
                "settings": {
                    "mode": "standard",
                    "cut_mode": "each_label",
                    "media_code": "62",
                    "two_color": true,
                    "bicolor_dither": dither,
                    "mirror": mirror,
                }
            })),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::OK,
            "preview dither={dither} mirror={mirror}: {prev}"
        );
        let preview_png = STANDARD
            .decode(prev["source_pages"][0]["png_base64"].as_str().unwrap())
            .unwrap();
        let preview_rgb = image::load_from_memory(&preview_png).unwrap().into_rgb8();
        assert_eq!(preview_rgb.dimensions(), (200, 697));

        let (st, enq) = call(
            &router,
            tok,
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": pid,
                "name": format!("QL2 双色一致性-{idx}"),
                "pages_base64": [&img_697],
                "copies": 1,
                "settings": prev["effective_settings"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": format!("ql2-bicolor-parity-{idx:03}"),
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{enq}");
        let jid = enq["job"]["id"].as_str().unwrap().to_owned();
        run_one_job(&state).await;
        let done = state.store.job(&jid).unwrap().unwrap();
        assert_eq!(done.status, "completed", "detail: {:?}", done.detail);

        let wire_pages = pages2150.lock().unwrap();
        assert_eq!(wire_pages.len(), 1);
        let (w, black_wire, red_wire, esc_k, compression) =
            decode_ql2_two_color_wire_page(&wire_pages[0], 697, 11, 90);
        assert_eq!(w, 200);
        assert_ne!(esc_k & 0x01, 0, "ESC i K bit 0 must enable two-color");
        assert_eq!(
            compression, 0x02,
            "two-color must force M 02 TIFF even when Mode 9 advertised"
        );

        let (mut black_count, mut red_count) = (0usize, 0usize);
        for y in 0..697u32 {
            for x in 0..200u32 {
                let px = (y as usize) * 200 + (x as usize);
                let rgb = preview_rgb.get_pixel(x, y).0;
                let (exp_b, exp_r) = match rgb {
                    [255, 255, 255] => (0u8, 0u8),
                    [0, 0, 0] => (1u8, 0u8),
                    [214, 40, 40] => (0u8, 1u8),
                    other => panic!("unexpected preview pixel at ({x},{y}): {other:?}"),
                };
                assert_eq!(
                    (black_wire[px], red_wire[px]),
                    (exp_b, exp_r),
                    "preview/wire mismatch at ({x},{y}) dither={dither} mirror={mirror}"
                );
                black_count += usize::from(exp_b);
                red_count += usize::from(exp_r);
            }
        }
        assert!(black_count > 1000 && red_count > 1000);
    }

    // 5. Monochrome print on black/red roll stays monochrome (uses Mode 9, ESC i K bit 0 = 0, emits mono warning).
    pages2150.lock().unwrap().clear();
    let mono_img = solid_rgb_png_b64(200, 697, [0, 0, 0]);
    let (st, prev_mono) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&mono_img],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62"},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev_mono}");
    assert!(
        prev_mono["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("按黑白打印"))
    );
    let (st, enq_mono) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "QL2 黑红卷单色打印",
            "pages_base64": [&mono_img],
            "copies": 1,
            "settings": prev_mono["effective_settings"],
            "media_signature": prev_mono["media_signature"],
            "target_fingerprint": prev_mono["target_fingerprint"],
            "idempotency_key": "ql2-mono-on-bicolor-001",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    run_one_job(&state).await;
    let done_mono = state
        .store
        .job(enq_mono["job"]["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(done_mono.status, "completed");
    {
        let wire = &pages2150.lock().unwrap()[0];
        assert!(
            wire.windows(2).any(|w| w == [0x4D, 0x06]),
            "mono on bicolor uses Mode 9"
        );
        assert!(wire.windows(4).any(|w| w == [0x1B, 0x69, 0x4B, 0x08]));
    }

    // 6. 40 MiB payload budget on QL2 bicolor (>20 MiB accepted) vs 20 MiB on QL2 monochrome (rejected).
    let ql2_big_page = STANDARD.encode(high_entropy_png(4100, 697, 77));
    let ql2_three: Vec<String> = std::iter::repeat_n(ql2_big_page, 3).collect();
    let (st, prev_big_bi) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": ql2_three,
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "QL2 bicolor >20 MiB failed: {prev_big_bi}"
    );
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": ql2_three,
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62"},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "QL2 mono >20 MiB must be rejected"
    );

    // 7. Mid-print fault on page 2 of 2 during bicolor print -> needs_review, confirmed_pages = 1, candidates = [].
    pages2150.lock().unwrap().clear();
    let (st, prev_2p) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_697],
            "copies": 2,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    sim2150_state.lock().unwrap().fail_on_page = Some(2);
    let (st, enq_fault) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "QL2 双色中途故障",
            "pages_base64": [&img_697],
            "copies": 2,
            "settings": prev_2p["effective_settings"],
            "media_signature": prev_2p["media_signature"],
            "target_fingerprint": prev_2p["target_fingerprint"],
            "idempotency_key": "ql2-bicolor-fault-001",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let fault_id = enq_fault["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;
    let faulted = state.store.job(&fault_id).unwrap().unwrap();
    assert_eq!(faulted.status, "needs_review");
    let confirmed = faulted.native.as_ref().and_then(|n| {
        n.recovery
            .as_ref()
            .and_then(|r| r.confirmed_completed_pages)
            .or(n.confirmed_pages)
    });
    assert_eq!(confirmed, Some(1));
    let (st, rec) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{fault_id}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert_eq!(rec["candidates"], json!([]));
    sim2150_state.lock().unwrap().fail_on_page = None;

    // 8. Non-62mm continuous (38 mm) and die-cut (29x90) on QL-2150NWB revert to monochrome_1bit and reject two_color.
    for (mtype, w, l, code) in [
        (0x4A_u8, 38_u8, 0_u8, "38"),
        (0x4B_u8, 29_u8, 90_u8, "29x90"),
    ] {
        {
            let mut st_guard = sim2150_state.lock().unwrap();
            st_guard.media_type = mtype;
            st_guard.width_code = w;
            st_guard.length_code = l;
            st_guard.color_mode_code = 0x81;
        }
        assert_eq!(probe(pid.clone()).await.0, StatusCode::OK);
        assert_eq!(
            printer_row(pid.clone()).await["color_capability"],
            "monochrome_1bit"
        );
        let (st, _) = call(
            &router,
            tok,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pid,
                "pages_base64": [&img_697],
                "copies": 1,
                "settings": {"mode":"standard","cut_mode":"each_label","media_code": code,"two_color":true},
            })),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "media {code} must reject two_color"
        );
    }

    // 9. Unsupported model QL-4150NWB stays monochrome_1bit even with 62 mm + byte 25 = 0x81.
    let sim4150_state = Arc::new(Mutex::new(Ql2BicolorSimState {
        media_type: 0x4A,
        width_code: 62,
        length_code: 0,
        color_mode_code: 0x81,
        supports_mode9: true,
        fail_on_page: None,
    }));
    let (ep4150, _, _task4150) =
        spawn_ql2_bicolor_sim(&brother_ql2::QL_4150NWB, Arc::clone(&sim4150_state)).await;
    let (st, p4150) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL2,
        "QL-4150NWB",
        &ep4150,
        json!(62),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let pid4150 = p4150["id"].as_str().unwrap().to_owned();
    assert_eq!(probe(pid4150.clone()).await.0, StatusCode::OK);
    assert_eq!(
        printer_row(pid4150.clone()).await["color_capability"],
        "monochrome_1bit"
    );
    let (_, cap4150) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid4150}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(cap4150["color_capability"], "monochrome_1bit");
    assert_eq!(cap4150["fields"]["two_color"]["supported"], false);
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid4150,
            "pages_base64": [&img_696],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "QL-4150NWB must reject two_color"
    );
}
