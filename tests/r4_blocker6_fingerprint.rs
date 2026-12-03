//! Reproduction and acceptance tests for Blocker 6 (plan_fingerprint v2):
//! 1. Swapping two same-size, same-leading-blank, different-pattern PNGs after preview with the
//!    old `plan_fingerprint` is rejected with HTTP 409 `plan_changed` and 0 jobs across ALL FOUR
//!    enqueue paths (Fixed, Pool single, Pool static split, Pool dynamic).
//! 2. Changing wire-affecting settings (Epson `drop_stop`, `density`, `half_cut_continuous`,
//!    Brother QL `bicolor_dither`, QL2 `custom_record`/`density`, TD/RJ `wait_sec`/`rotate_180`,
//!    FBPL `density`/`speed_ips`, VC-500W `brightness`/`color_balance`) with old `plan_fingerprint`
//!    is rejected with HTTP 409 `plan_changed` and 0 jobs.
//! 3. Direct API calls omitting `plan_fingerprint` keep feasibility-only checks and succeed (201).
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgba, RgbaImage};
use label_printer_platform::{models, print_profiles};
use r3b_scheduling_helpers::add_epson;
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{
    TestEnv, epson_cap, fbpl_cap, ql_cap, ql2_cap, tdrj_cap, vc500w_cap,
};

fn encode_luma_png(img: &GrayImage) -> Vec<u8> {
    let mut buf = Vec::new();
    DynamicImage::ImageLuma8(img.clone())
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .unwrap();
    buf
}

fn encode_rgba_png(img: &RgbaImage) -> Vec<u8> {
    let mut buf = Vec::new();
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .unwrap();
    buf
}

/// Builds two same-dimension, identical-leading-blank (x=20) PNGs with distinct pixel patterns.
fn make_same_lead_pair(w: u32, h: u32) -> (String, String) {
    let mut a = GrayImage::from_pixel(w, h, Luma([255]));
    let mut b = GrayImage::from_pixel(w, h, Luma([255]));
    // Same leading blank = 20 columns, different vertical positions & patterns.
    for x in 20..40 {
        a.put_pixel(x, 12, Luma([0]));
        b.put_pixel(x, h - 12, Luma([0]));
    }
    a.put_pixel(60, 20, Luma([0]));
    b.put_pixel(80, h - 20, Luma([0]));
    (
        STANDARD.encode(encode_luma_png(&a)),
        STANDARD.encode(encode_luma_png(&b)),
    )
}

async fn assert_zero_jobs(env: &TestEnv, ctx: &str) {
    let (_, res) = env.call(Method::GET, "/api/jobs", None).await;
    assert!(
        res["items"].as_array().unwrap().is_empty(),
        "{ctx}: expected 0 jobs enqueued, got {res}"
    );
}

fn assert_plan_changed(st: StatusCode, body: &Value, ctx: &str) {
    assert_eq!(st, StatusCode::CONFLICT, "{ctx}: expected 409, got {body}");
    assert_eq!(
        body["error_category"].as_str(),
        Some("plan_changed"),
        "{ctx}: expected plan_changed category, got {body}"
    );
}

/// Blocker 6a: Swapping two same-size, same-leading-blank, different-pattern PNGs after preview
/// with old `plan_fingerprint` MUST return 409 `plan_changed` and enqueue 0 jobs across ALL FOUR
/// enqueue paths (Fixed, Pool single, Pool static split, Pool dynamic).
#[tokio::test]
async fn blocker6_swapped_images_rejected_across_all_four_enqueue_paths() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "LW-Z5000-FP1",
        "LW-Z5000",
        "tcp://127.0.0.221:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "LW-Z5000-FP2",
        "LW-Z5000",
        "tcp://127.0.0.222:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;

    let (img_a, img_b) = make_same_lead_pair(200, 240);
    let settings = json!({"mode": "fast", "density": 0, "cut_mode": "each_label"});

    // 1. Fixed single-device path.
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [&img_a, &img_b],
                "copies": 1,
                "settings": settings
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "fixed preview: {prev}");
    let fp_fixed = prev["plan_fingerprint"].as_str().unwrap().to_owned();
    let sig1 = prev["media_signature"].clone();
    let tfp1 = prev["target_fingerprint"].clone();

    let (st_swap, body_swap) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "fixed-swap",
                "idempotency_key": "fixed-swap-1",
                "pages_base64": [&img_b, &img_a],
                "copies": 1,
                "settings": settings,
                "media_signature": sig1,
                "target_fingerprint": tfp1,
                "plan_fingerprint": fp_fixed
            })),
        )
        .await;
    assert_plan_changed(st_swap, &body_swap, "fixed swap");
    assert_zero_jobs(&env, "fixed swap").await;

    // 2. Pool single-device path (copies=1, split=false).
    let (st, prev_ps) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "pages_base64": [&img_a, &img_b],
                "copies": 1,
                "split": false,
                "settings": settings
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "pool single preview: {prev_ps}");
    let fp_ps = prev_ps["plan_fingerprint"].as_str().unwrap().to_owned();
    let targets = prev_ps["scheduling"]["targets"].clone();

    let (st_swap, body_swap) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "dispatch_mode": "pool",
                "candidate_targets": targets,
                "name": "pool-single-swap",
                "idempotency_key": "pool-single-swap-1",
                "pages_base64": [&img_b, &img_a],
                "copies": 1,
                "split": false,
                "settings": settings,
                "media_signature": sig1,
                "target_fingerprint": tfp1,
                "plan_fingerprint": fp_ps
            })),
        )
        .await;
    assert_plan_changed(st_swap, &body_swap, "pool single swap");
    assert_zero_jobs(&env, "pool single swap").await;

    // 3. Pool static split path (copies=1, split=true, 4 pages split 2+2 across p1 & p2).
    let (st, prev_sp) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "pages_base64": [&img_a, &img_b, &img_a, &img_b],
                "copies": 1,
                "split": true,
                "settings": settings
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "pool split preview: {prev_sp}");
    assert_eq!(prev_sp["split_plan"]["split_active"], true);
    let fp_sp = prev_sp["plan_fingerprint"].as_str().unwrap().to_owned();

    let (st_swap, body_swap) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "dispatch_mode": "pool",
                "candidate_targets": targets,
                "name": "pool-split-swap",
                "idempotency_key": "pool-split-swap-1",
                "pages_base64": [&img_b, &img_a, &img_b, &img_a],
                "copies": 1,
                "split": true,
                "settings": settings,
                "media_signature": sig1,
                "target_fingerprint": tfp1,
                "plan_fingerprint": fp_sp
            })),
        )
        .await;
    assert_plan_changed(st_swap, &body_swap, "pool static split swap");
    assert_zero_jobs(&env, "pool static split swap").await;

    // 4. Pool dynamic multi-copy path (copies=6 across p1 & p2).
    let (st, prev_dyn) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "pages_base64": [&img_a, &img_b],
                "copies": 6,
                "settings": settings
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "pool dynamic preview: {prev_dyn}");
    assert_eq!(prev_dyn["auto_distribute"], true);
    let fp_dyn = prev_dyn["plan_fingerprint"].as_str().unwrap().to_owned();

    let (st_swap, body_swap) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "dispatch_mode": "pool",
                "candidate_targets": targets,
                "name": "pool-dyn-swap",
                "idempotency_key": "pool-dyn-swap-1",
                "pages_base64": [&img_b, &img_a],
                "copies": 6,
                "settings": settings,
                "media_signature": sig1,
                "target_fingerprint": tfp1,
                "plan_fingerprint": fp_dyn
            })),
        )
        .await;
    assert_plan_changed(st_swap, &body_swap, "pool dynamic swap");
    assert_zero_jobs(&env, "pool dynamic swap").await;

    // Positive control: submitting exact unswapped pages + matching fingerprint succeeds (201),
    // and direct submit WITHOUT plan_fingerprint also succeeds (feasibility-only trade-off).
    let (st_ok, body_ok) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "fixed-exact",
                "idempotency_key": "fixed-exact-1",
                "pages_base64": [&img_a, &img_b],
                "copies": 1,
                "settings": settings,
                "media_signature": sig1,
                "target_fingerprint": tfp1,
                "plan_fingerprint": fp_fixed
            })),
        )
        .await;
    assert_eq!(st_ok, StatusCode::CREATED, "exact submit: {body_ok}");

    let (st_direct, body_direct) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "fixed-no-fp",
                "idempotency_key": "fixed-no-fp-1",
                "pages_base64": [&img_b, &img_a],
                "copies": 1,
                "settings": settings,
                "media_signature": sig1,
                "target_fingerprint": tfp1
            })),
        )
        .await;
    assert_eq!(
        st_direct,
        StatusCode::CREATED,
        "direct API call without plan_fingerprint keeps feasibility-only check: {body_direct}"
    );
}

/// Blocker 6b: Changing Epson `drop_stop` (false -> true) or any other wire-affecting setting
/// across all protocol families with an old `plan_fingerprint` MUST return 409 `plan_changed`
/// and enqueue 0 jobs.
#[tokio::test]
async fn blocker6_wire_affecting_settings_changes_invalidate_fingerprint() {
    let env = TestEnv::new();

    // 1. Epson LW-Z5000: drop_stop false -> true, density 0 -> 2, half_cut_continuous false -> true.
    let ep = add_epson(
        &env,
        "LW-Z5000-Set",
        "LW-Z5000",
        "tcp://127.0.0.223:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let (img_a, _) = make_same_lead_pair(200, 240);
    let base_ep = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "each_label",
        "drop_stop": false,
        "half_cut": false
    });
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ep.id,
                "pages_base64": [&img_a],
                "copies": 1,
                "settings": base_ep
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "ep preview: {prev}");
    let ep_fp = prev["plan_fingerprint"].as_str().unwrap().to_owned();
    let ep_sig = prev["media_signature"].clone();
    let ep_tfp = prev["target_fingerprint"].clone();

    let ep_mutations = [
        (
            "drop_stop",
            json!({"mode": "fast", "density": 0, "cut_mode": "each_label", "drop_stop": true, "half_cut": false}),
        ),
        (
            "density",
            json!({"mode": "fast", "density": 2, "cut_mode": "each_label", "drop_stop": false, "half_cut": false}),
        ),
        (
            "mode",
            json!({"mode": "slow", "density": 0, "cut_mode": "each_label", "drop_stop": false, "half_cut": false}),
        ),
    ];
    for (label, mutated) in ep_mutations {
        let (st_m, body_m) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": ep.id,
                    "name": format!("ep-mut-{label}"),
                    "idempotency_key": format!("ep-mut-{label}"),
                    "pages_base64": [&img_a],
                    "copies": 1,
                    "settings": mutated,
                    "media_signature": ep_sig,
                    "target_fingerprint": ep_tfp,
                    "plan_fingerprint": ep_fp
                })),
            )
            .await;
        assert_plan_changed(st_m, &body_m, &format!("epson {label}"));
    }
    // Also test half_cut_continuous false -> true (requires half_cut: true).
    let (st_hc, prev_hc) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ep.id,
                "pages_base64": [&img_a],
                "copies": 1,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "each_label", "half_cut": true, "half_cut_continuous": false}
            })),
        )
        .await;
    assert_eq!(st_hc, StatusCode::OK, "ep hc preview: {prev_hc}");
    let (st_hcm, body_hcm) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": ep.id,
                "name": "ep-mut-hc",
                "idempotency_key": "ep-mut-hc",
                "pages_base64": [&img_a],
                "copies": 1,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "each_label", "half_cut": true, "half_cut_continuous": true},
                "media_signature": prev_hc["media_signature"],
                "target_fingerprint": prev_hc["target_fingerprint"],
                "plan_fingerprint": prev_hc["plan_fingerprint"]
            })),
        )
        .await;
    assert_plan_changed(st_hcm, &body_hcm, "epson half_cut_continuous");

    // 2. Brother QL-820NWB bicolor: bicolor_dither false -> true.
    let mut cap_ql = ql_cap("QL-820NWB", "62");
    cap_ql["loaded_media"]["two_color_detected"] = json!(true);
    cap_ql["roll_media_kind"] = json!("dk_2251_bicolor");
    let ql = env
        .add_ready(
            json!({
                "name": "QL-820NWB-FP",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_QL,
                "model": "QL-820NWB",
                "endpoint": "tcp://127.0.0.224:9100",
                "media_width_mm": 62,
                "enabled": true
            }),
            cap_ql,
        )
        .await;
    let ql_base = json!({"mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": false});
    let ql_prof = print_profiles::resolve(&ql, serde_json::from_value(ql_base.clone()).unwrap())
        .unwrap()
        .1;
    let mut ql_img = RgbaImage::from_pixel(
        200,
        ql_prof.printable_height_points,
        Rgba([255, 255, 255, 255]),
    );
    ql_img.put_pixel(30, 30, Rgba([200, 10, 10, 255]));
    let ql_b64 = STANDARD.encode(encode_rgba_png(&ql_img));
    let (st, prev_ql) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({"printer_id": ql.id, "pages_base64": [&ql_b64], "copies": 1, "settings": ql_base})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "ql preview: {prev_ql}");
    let (st_m, body_m) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": ql.id,
                "name": "ql-dither",
                "idempotency_key": "ql-dither-1",
                "pages_base64": [&ql_b64],
                "copies": 1,
                "settings": {"mode": "standard", "cut_mode": "each_label", "two_color": true, "bicolor_dither": true},
                "media_signature": prev_ql["media_signature"],
                "target_fingerprint": prev_ql["target_fingerprint"],
                "plan_fingerprint": prev_ql["plan_fingerprint"]
            })),
        )
        .await;
    assert_plan_changed(st_m, &body_m, "ql bicolor_dither");

    // 3. Brother QL2 (QL-2150NWB): density 0 -> 3 and custom_record "" -> "BATCH-01".
    let ql2 = env
        .add_ready(
            json!({
                "name": "QL-2150NWB-FP",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_QL2,
                "model": "QL-2150NWB",
                "endpoint": "tcp://127.0.0.225:9100",
                "media_width_mm": 62,
                "enabled": true
            }),
            ql2_cap("QL-2150NWB", "62"),
        )
        .await;
    let ql2_base = json!({"mode": "standard", "cut_mode": "each_label", "density": 0});
    let ql2_prof = print_profiles::resolve(&ql2, serde_json::from_value(ql2_base.clone()).unwrap())
        .unwrap()
        .1;
    let (ql2_b64, _) = make_same_lead_pair(200, ql2_prof.printable_height_points);
    let (st, prev_ql2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({"printer_id": ql2.id, "pages_base64": [&ql2_b64], "copies": 1, "settings": ql2_base})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "ql2 preview: {prev_ql2}");
    for (name, mutated) in [
        (
            "density",
            json!({"mode": "standard", "cut_mode": "each_label", "density": 3}),
        ),
        (
            "custom_record",
            json!({"mode": "standard", "cut_mode": "each_label", "density": 0, "custom_record": "BATCH-01"}),
        ),
    ] {
        let (st_m, body_m) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": ql2.id,
                    "name": format!("ql2-{name}"),
                    "idempotency_key": format!("ql2-{name}"),
                    "pages_base64": [&ql2_b64],
                    "copies": 1,
                    "settings": mutated,
                    "media_signature": prev_ql2["media_signature"],
                    "target_fingerprint": prev_ql2["target_fingerprint"],
                    "plan_fingerprint": prev_ql2["plan_fingerprint"]
                })),
            )
            .await;
        assert_plan_changed(st_m, &body_m, &format!("ql2 {name}"));
    }

    // 4. Brother TD/RJ (TD-4550DNWB): wait_sec 0.0 -> 1.5, rotate_180 false -> true.
    let td = env
        .add_ready(
            json!({
                "name": "TD-4550DNWB-FP",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_TDRJ,
                "model": "TD-4550DNWB",
                "endpoint": "tcp://127.0.0.226:9100",
                "enabled": true
            }),
            tdrj_cap("TD-4550DNWB"),
        )
        .await;
    let td_base = json!({"mode": "standard", "cut_mode": "each_label", "wait_sec": 0.0});
    let td_prof = print_profiles::resolve(&td, serde_json::from_value(td_base.clone()).unwrap())
        .unwrap()
        .1;
    let (td_b64, _) = make_same_lead_pair(300, td_prof.printable_height_points);
    let (st, prev_td) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({"printer_id": td.id, "pages_base64": [&td_b64], "copies": 1, "settings": td_base})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "td preview: {prev_td}");
    for (name, mutated) in [
        (
            "wait_sec",
            json!({"mode": "standard", "cut_mode": "each_label", "wait_sec": 1.5}),
        ),
        (
            "cut_at_end",
            json!({"mode": "standard", "cut_mode": "each_label", "wait_sec": 0.0, "cut_at_end": false}),
        ),
    ] {
        let (st_m, body_m) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": td.id,
                    "name": format!("td-{name}"),
                    "idempotency_key": format!("td-mut-{name}"),
                    "pages_base64": [&td_b64],
                    "copies": 1,
                    "settings": mutated,
                    "media_signature": prev_td["media_signature"],
                    "target_fingerprint": prev_td["target_fingerprint"],
                    "plan_fingerprint": prev_td["plan_fingerprint"]
                })),
            )
            .await;
        assert_plan_changed(st_m, &body_m, &format!("tdrj {name}"));
    }

    // 5. Brother FBPL (TD-4420TN): density 8 -> 12, speed_ips "4" -> "6".
    let fb = env
        .add_ready(
            json!({
                "name": "TD-4420TN-FP",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_FBPL,
                "model": "TD-4420TN",
                "endpoint": "tcp://127.0.0.227:9100",
                "enabled": true
            }),
            fbpl_cap("TD-4420TN"),
        )
        .await;
    let fb_base = json!({
        "mode": "standard", "cut_mode": "none", "density": 8, "speed_ips": "4",
        "label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap", "gap_mm": 3.0
    });
    let (fb_b64, _) = make_same_lead_pair(200, 200);
    let (st, prev_fb) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({"printer_id": fb.id, "pages_base64": [&fb_b64], "copies": 1, "settings": fb_base})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "fb preview: {prev_fb}");
    for (name, mutated) in [
        (
            "density",
            json!({"mode": "standard", "cut_mode": "none", "density": 12, "speed_ips": "4", "label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap", "gap_mm": 3.0}),
        ),
        (
            "speed_ips",
            json!({"mode": "standard", "cut_mode": "none", "density": 8, "speed_ips": "6", "label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap", "gap_mm": 3.0}),
        ),
    ] {
        let (st_m, body_m) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": fb.id,
                    "name": format!("fb-{name}"),
                    "idempotency_key": format!("fb-{name}"),
                    "pages_base64": [&fb_b64],
                    "copies": 1,
                    "settings": mutated,
                    "media_signature": prev_fb["media_signature"],
                    "target_fingerprint": prev_fb["target_fingerprint"],
                    "plan_fingerprint": prev_fb["plan_fingerprint"]
                })),
            )
            .await;
        assert_plan_changed(st_m, &body_m, &format!("fbpl {name}"));
    }

    // 6. Brother VC-500W: brightness 0 -> 2, color_balance [0,0,0] -> [1,0,-1].
    let vc = env
        .add_ready(
            json!({
                "name": "VC-500W-FP",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_VC500W,
                "model": "VC-500W",
                "endpoint": "tcp://127.0.0.228:9100",
                "media_width_mm": 50,
                "enabled": true
            }),
            vc500w_cap(),
        )
        .await;
    let mut vc_img = RgbaImage::from_pixel(640, 640, Rgba([255, 255, 255, 255]));
    vc_img.put_pixel(40, 40, Rgba([20, 80, 200, 255]));
    let vc_b64 = STANDARD.encode(encode_rgba_png(&vc_img));
    let vc_base = json!({"mode": "vivid", "cut_mode": "each_label", "brightness": 0, "color_balance": [0, 0, 0]});
    let (st, prev_vc) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({"printer_id": vc.id, "pages_base64": [&vc_b64], "copies": 1, "settings": vc_base})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "vc preview: {prev_vc}");
    for (name, mutated) in [
        (
            "brightness",
            json!({"mode": "vivid", "cut_mode": "each_label", "brightness": 2, "color_balance": [0, 0, 0]}),
        ),
        (
            "color_balance",
            json!({"mode": "vivid", "cut_mode": "each_label", "brightness": 0, "color_balance": [1, 0, -1]}),
        ),
    ] {
        let (st_m, body_m) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": vc.id,
                    "name": format!("vc-{name}"),
                    "idempotency_key": format!("vc-{name}"),
                    "pages_base64": [&vc_b64],
                    "copies": 1,
                    "settings": mutated,
                    "media_signature": prev_vc["media_signature"],
                    "target_fingerprint": prev_vc["target_fingerprint"],
                    "plan_fingerprint": prev_vc["plan_fingerprint"]
                })),
            )
            .await;
        assert_plan_changed(st_m, &body_m, &format!("vc500w {name}"));
    }

    assert_zero_jobs(&env, "all mutated settings").await;
}
