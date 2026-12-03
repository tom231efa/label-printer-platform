//! Brother QL-8xx 62 mm black/red two-color integration tests:
//! catalog, roll confirmation lifecycle, pixel-exact preview-to-wire parity, and restrictions.
use crate::color_models_sim::{
    add_printer, call, decode_ql_two_color_wire_page, rich_bicolor_test_png_b64, run_one_job,
    solid_rgb_png_b64, spawn_ql_bicolor_sim, test_app,
};
use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::models;
use serde_json::json;
use std::sync::{Arc, Mutex};

#[tokio::test]
async fn ql_bicolor_roll_confirmation_pixel_exact_preview_parity_and_restrictions() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    // 1. Catalog verification: QL-800 USB-only, QL-810W/820NWB networked, all 3 bicolor_black_red.
    let (st, models_val) = call(&router, tok, Method::GET, "/api/models", None).await;
    assert_eq!(st, StatusCode::OK);
    let rows = models_val.as_array().unwrap();
    let find_m = |name: &str| rows.iter().find(|m| m["model"] == name).unwrap();
    assert_eq!(find_m("QL-800")["requires_local_agent"], true);
    assert_eq!(find_m("QL-800")["color_capability"], "bicolor_black_red");
    assert_eq!(find_m("QL-810W")["requires_local_agent"], false);
    assert_eq!(find_m("QL-810W")["color_capability"], "bicolor_black_red");
    assert_eq!(find_m("QL-820NWB")["requires_local_agent"], false);
    assert_eq!(find_m("QL-820NWB")["color_capability"], "bicolor_black_red");
    assert_eq!(find_m("QL-600")["color_capability"], "monochrome_1bit");
    assert_eq!(find_m("QL-1110NWB")["color_capability"], "monochrome_1bit");

    // 2. QL-820NWB sim starts with 62 mm continuous roll, hardware two_color_detected = false.
    let media_state = Arc::new(Mutex::new((0x0Au8, 62u8, 0u8, false)));
    let ql820 = models::find(models::ADAPTER_BROTHER_QL, "QL-820NWB")
        .unwrap()
        .brother_ql()
        .unwrap();
    let (endpoint, captured_pages, _sim_task) =
        spawn_ql_bicolor_sim(ql820, Arc::clone(&media_state)).await;
    let (st, created) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_QL,
        "QL-820NWB",
        &endpoint,
        json!(62),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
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

    // Before confirmation: monochrome_1bit, roll_media_kind = unknown, roll_media_confirmable = true.
    let (_, printers) = call(&router, tok, Method::GET, "/api/printers", None).await;
    let row = printers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pid)
        .unwrap();
    assert_eq!(row["color_capability"], "monochrome_1bit");
    assert_eq!(row["roll_media_kind"], "unknown");
    assert_eq!(row["roll_media_confirmable"], true);

    let img_b64 = rich_bicolor_test_png_b64(200, 696);
    // Unconfirmed two_color = true is rejected.
    let (st, err) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_b64],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "unconfirmed must reject: {err}"
    );

    // Confirming DK-2205 mono keeps monochrome_1bit and rejects two_color.
    let (st, updated_mono) = call(
        &router,
        tok,
        Method::PUT,
        &format!("/api/printers/{pid}/roll-kind"),
        Some(json!({"roll_media_kind": "dk_2205_mono"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{updated_mono}");
    assert_eq!(updated_mono["color_capability"], "monochrome_1bit");
    assert_eq!(updated_mono["roll_media_kind"], "dk_2205_mono");
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_b64],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"62","two_color":true},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Confirming DK-2251 bicolor activates bicolor_black_red and persists across re-probe.
    let (st, updated_bi) = call(
        &router,
        tok,
        Method::PUT,
        &format!("/api/printers/{pid}/roll-kind"),
        Some(json!({"roll_media_kind": "dk_2251_bicolor"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{updated_bi}");
    assert_eq!(updated_bi["color_capability"], "bicolor_black_red");
    assert_eq!(updated_bi["roll_media_kind"], "dk_2251_bicolor");

    // Re-probe same 62 mm roll (still two_color_detected = false): confirmation MUST persist.
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, caps) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(caps["color_capability"], "bicolor_black_red");
    assert_eq!(caps["roll_media_kind"], "dk_2251_bicolor");
    assert_eq!(caps["fields"]["two_color"]["supported"], true);
    assert_eq!(caps["fields"]["bicolor_dither"]["supported"], true);
    assert_eq!(
        caps["fields"]["two_color_modes"]["values"],
        json!(["standard"])
    );
    assert_eq!(caps["limits"]["max_source_bytes"], 40 * 1024 * 1024);

    // 3. Reject HighResolution & HighQuality with two_color = true.
    for bad_mode in ["high_resolution", "high_quality"] {
        let (st, err) = call(
            &router,
            tok,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pid,
                "pages_base64": [&img_b64],
                "copies": 1,
                "settings": {"mode": bad_mode, "cut_mode":"each_label","media_code":"62","two_color":true},
            })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad_mode} should fail: {err}");
    }

    // 4. Pixel-exact parity across ALL 4 combinations: (threshold, dither) x (mirror false, true).
    for (idx, (dither, mirror)) in [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        captured_pages.lock().unwrap().clear();
        let (st, prev) = call(
            &router,
            tok,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pid,
                "pages_base64": [&img_b64],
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
        assert_eq!(preview_rgb.dimensions(), (200, 696));

        let (st, enq) = call(
            &router,
            tok,
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": pid,
                "name": format!("QL 双色一致性-{idx}"),
                "pages_base64": [&img_b64],
                "copies": 1,
                "settings": prev["effective_settings"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": format!("ql-bicolor-parity-{idx:03}"),
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{enq}");
        let jid = enq["job"]["id"].as_str().unwrap().to_owned();
        run_one_job(&state).await;
        let done = state.store.job(&jid).unwrap().unwrap();
        assert_eq!(done.status, "completed", "detail: {:?}", done.detail);

        let wire_pages = captured_pages.lock().unwrap();
        assert_eq!(wire_pages.len(), 1);
        let (w, black_wire, red_wire, esc_k) =
            decode_ql_two_color_wire_page(&wire_pages[0], 696, 12, 90);
        assert_eq!(w, 200);
        assert_ne!(esc_k & 0x01, 0, "ESC i K bit 0 must enable two-color");

        let mut black_count = 0usize;
        let mut red_count = 0usize;
        for y in 0..696u32 {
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
        assert!(
            black_count > 1000 && red_count > 1000,
            "both inks must fire"
        );
    }

    // 5. Monochrome print on DK-2251 roll still works cleanly when two_color is omitted.
    let mono_img = solid_rgb_png_b64(200, 696, [0, 0, 0]);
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
            .any(|w| w.as_str().unwrap_or("").contains("黑红卷")),
        "mono on bicolor roll warning missing: {prev_mono}"
    );

    // 6. Changing roll to 29x90 die-cut auto-resets roll_media_kind and closes two-color.
    *media_state.lock().unwrap() = (0x0B, 29, 90, false);
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (_, printers2) = call(&router, tok, Method::GET, "/api/printers", None).await;
    let row2 = printers2
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pid)
        .unwrap();
    assert_eq!(row2["color_capability"], "monochrome_1bit");
    assert_eq!(row2["roll_media_kind"], "unknown");
    assert_eq!(row2["roll_media_confirmable"], false);
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_b64],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","media_code":"29x90","two_color":true},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}
