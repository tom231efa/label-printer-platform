//! Round-4 tests for:
//! - Blocker 1 supplement: VC-500W `#FEFEFE` bar vanishing under bilinear scaling + rounding
//!   (x=4.048125 mm and x=12.144375 mm rejected; +1 px accepted with 50 non-white wire RGB pixels)
//! - Blocker 1 supplement: QL bicolor & mono encoders rejecting ink that dithers/thresholds to all white
//! - Should-Fix 1: Gap label total tape length uses physical feed pitch (TD-4420TN & TD-4550DNWB)
//! - Should-Fix 2: VC-500W direct LAN multi-copy bytes (`1,952,724`) vs agent deduplicated (`976,749`)
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgba, RgbaImage};
use label_printer_platform::{models, native_payload, print_profiles, protocol::brother_vc500w};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{
    TestEnv, brother_pt_cap, epson_cap, fbpl_cap, ql_cap, tdrj_cap, vc500w_cap,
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

fn vc500w_config_cap(
    cassette_type: &str,
    width_in: f64,
    crossweb_dpi: u32,
    vivid_lpi: u32,
) -> Value {
    let mut cap = vc500w_cap();
    cap["config"]["crossweb_dpi"] = json!(crossweb_dpi);
    cap["config"]["media_feature"]["cassette_type"] = json!(cassette_type);
    cap["config"]["media_feature"]["width_inches"] = json!(width_in);
    cap["config"]["media_modes"] = json!([
        {"mode": "vivid", "speed": 0, "lpi": vivid_lpi},
        {"mode": "standard", "speed": 1, "lpi": 264}
    ]);
    cap
}

/// Blocker 1 supplement: VC-500W 50 mm roll, 65 mm length (819 × 640 at 320 dpi, vivid lpi=317).
/// A 1 px × 50 px `#FEFEFE` vertical bar at x=4.048125 mm (px 51) or x=12.144375 mm (px 153)
/// vanishes to 100% white after bilinear resize to 640 × 811 and MUST be rejected by both
/// `/api/print/preview` and `/api/jobs/native`. Shifting right by 1 source pixel (px 52 / px 154)
/// MUST pass and emit 50 non-white RGB pixels in the wire buffer.
#[tokio::test]
async fn blocker1_vc500w_fefefe_line_vanishing_rejected_and_shifted_accepted() {
    let env = TestEnv::new();
    let vc = env
        .add_ready(
            json!({
                "name": "VC-500W-50mm-320",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_VC500W,
                "model": "VC-500W",
                "endpoint": "tcp://127.0.0.211:9100",
                "media_width_mm": 50,
                "enabled": true
            }),
            vc500w_config_cap("2", 1.968_504, 320, 317),
        )
        .await;

    let make_bar_png = |x_px: u32| -> Vec<u8> {
        // 65 mm @ 320 dpi = 819 px feed; 50 mm roll wire width @ 320 dpi = 640 px cross-web.
        let mut img = RgbaImage::from_pixel(819, 640, Rgba([255, 255, 255, 255]));
        for y in 100..150 {
            img.put_pixel(x_px, y, Rgba([0xFE, 0xFE, 0xFE, 255]));
        }
        encode_rgba_png(&img)
    };

    // Exact positions from unified editor review:
    // 4.048125 mm * 320 / 25.4 = 51.0 px; 12.144375 mm * 320 / 25.4 = 153.0 px.
    let x1 = (4.048_125_f64 * 320.0 / 25.4).round() as u32;
    let x2 = (12.144_375_f64 * 320.0 / 25.4).round() as u32;
    assert_eq!((x1, x2), (51, 153));

    for (idx, vanish_x) in [x1, x2].into_iter().enumerate() {
        let png = make_bar_png(vanish_x);
        let b64 = STANDARD.encode(&png);
        let settings = json!({"mode": "vivid", "cut_mode": "each_label"});

        // Preview must reject.
        let (st_prev, body_prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": vc.id,
                    "pages_base64": [&b64],
                    "copies": 1,
                    "settings": settings
                })),
            )
            .await;
        assert_eq!(
            st_prev,
            StatusCode::BAD_REQUEST,
            "VC-500W vanishing #FEFEFE at x={vanish_x} must be rejected by preview: {body_prev}"
        );
        assert!(
            body_prev["error"]
                .as_str()
                .unwrap_or("")
                .contains("输出为空白"),
            "unexpected error for x={vanish_x}: {body_prev}"
        );

        // Submit must refuse and enqueue 0 jobs.
        let vc_sig = print_profiles::media_signature(&vc).unwrap();
        let (st_sub, body_sub) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": vc.id,
                    "name": format!("vc-vanish-{idx}"),
                    "idempotency_key": format!("vc-vanish-{idx}"),
                    "pages_base64": [&b64],
                    "copies": 1,
                    "settings": settings,
                    "target_fingerprint": vc.config.target_fingerprint(),
                    "media_signature": vc_sig
                })),
            )
            .await;
        assert_eq!(
            st_sub,
            StatusCode::BAD_REQUEST,
            "VC-500W vanishing #FEFEFE at x={vanish_x} must be rejected by /api/jobs/native: {body_sub}"
        );
        assert!(
            body_sub["error"]
                .as_str()
                .unwrap_or("")
                .contains("输出为空白"),
            "unexpected submit error for x={vanish_x}: {body_sub}"
        );
    }
    let (_, jobs_res) = env.call(Method::GET, "/api/jobs", None).await;
    assert!(
        jobs_res["items"].as_array().unwrap().is_empty(),
        "rejected VC-500W vanishing jobs must not enqueue"
    );

    // Shift right by +1 source pixel: x=52 and x=154 must both succeed and emit 50 non-white RGB px.
    let cfg: brother_vc500w::Vc500wConfig =
        serde_json::from_value(vc.capabilities["config"].clone()).unwrap();
    for (idx, ok_x) in [x1 + 1, x2 + 1].into_iter().enumerate() {
        let png = make_bar_png(ok_x);
        let b64 = STANDARD.encode(&png);
        let settings = json!({"mode": "vivid", "cut_mode": "each_label"});

        let (st_prev, body_prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": vc.id,
                    "pages_base64": [&b64],
                    "copies": 1,
                    "settings": settings
                })),
            )
            .await;
        assert_eq!(
            st_prev,
            StatusCode::OK,
            "shifted +1 px (x={ok_x}) must pass preview: {body_prev}"
        );
        let fp = body_prev["plan_fingerprint"].as_str().unwrap();

        let vc_sig = print_profiles::media_signature(&vc).unwrap();
        let (st_sub, body_sub) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": vc.id,
                    "name": format!("vc-shifted-{idx}"),
                    "idempotency_key": format!("vc-shifted-{idx}"),
                    "pages_base64": [&b64],
                    "copies": 1,
                    "settings": settings,
                    "target_fingerprint": vc.config.target_fingerprint(),
                    "media_signature": vc_sig,
                    "plan_fingerprint": fp
                })),
            )
            .await;
        assert_eq!(
            st_sub,
            StatusCode::CREATED,
            "shifted +1 px (x={ok_x}) must enqueue: {body_sub}"
        );
        let job_id = body_sub["job"]["id"].as_str().unwrap();
        let stored_payload = env.state.store.job_payload(job_id).unwrap();
        let pages = native_payload::unpack(&stored_payload).unwrap();
        let enc = brother_vc500w::encode_job(
            &cfg,
            &[brother_vc500w::Vc500wPageInput {
                image: brother_vc500w::Vc500wImageInput::Encoded(pages[0]),
                orientation: brother_vc500w::Vc500wOrientation::Landscape,
                design_roll: None,
                includes_overprint_bleed: true,
            }],
            &brother_vc500w::Vc500wPrintOptions::default(),
        )
        .unwrap();
        assert_eq!(
            (
                enc.pages[0].geometry.dst_width,
                enc.pages[0].geometry.dst_height
            ),
            (640, 811)
        );
        let non_white = enc.pages[0]
            .raw_rgb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|px| px[0] < 255 || px[1] < 255 || px[2] < 255)
            .count();
        assert_eq!(
            non_white, 50,
            "shifted +1 px (x={ok_x}) wire RGB must contain exactly 50 non-white pixels"
        );
    }

    // Intentionally pure-white page remains allowed.
    let blank_b64 = STANDARD.encode(encode_rgba_png(&RgbaImage::from_pixel(
        819,
        640,
        Rgba([255, 255, 255, 255]),
    )));
    let (st_blank, body_blank) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": vc.id,
                "pages_base64": [&blank_b64],
                "copies": 1,
                "settings": {"mode": "vivid", "cut_mode": "each_label"}
            })),
        )
        .await;
    assert_eq!(
        st_blank,
        StatusCode::OK,
        "intentionally blank VC-500W page must remain allowed: {body_blank}"
    );
}

/// Blocker 1 supplement: QL bicolor & mono thresholding encoders reject pages whose non-white
/// source ink separates/thresholds to 100% white, while keeping pure-white pages allowed.
#[tokio::test]
async fn blocker1_bicolor_and_mono_threshold_to_white_rejected_while_blank_allowed() {
    let env = TestEnv::new();

    // 1. Brother QL-820NWB two-color with light gray (#F5F5F5) that dithers/separates to all-white.
    let mut cap_ql_rb = ql_cap("QL-820NWB", "62");
    cap_ql_rb["loaded_media"]["two_color_detected"] = json!(true);
    cap_ql_rb["roll_media_kind"] = json!("dk_2251_bicolor");
    let ql = env
        .add_ready(
            json!({
                "name": "QL-820NWB-RB",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_QL,
                "model": "QL-820NWB",
                "endpoint": "tcp://127.0.0.212:9100",
                "media_width_mm": 62,
                "enabled": true
            }),
            cap_ql_rb,
        )
        .await;
    let ql_settings = json!({
        "mode": "standard",
        "cut_mode": "each_label",
        "two_color": true,
        "bicolor_dither": false
    });
    let ql_prof = label_printer_platform::print_profiles::resolve(
        &ql,
        serde_json::from_value(ql_settings.clone()).unwrap(),
    )
    .unwrap()
    .1;
    let mut ql_light = RgbaImage::from_pixel(
        200,
        ql_prof.printable_height_points,
        Rgba([255, 255, 255, 255]),
    );
    for x in 40..60 {
        ql_light.put_pixel(x, 40, Rgba([245, 245, 245, 255]));
    }
    let ql_light_b64 = STANDARD.encode(encode_rgba_png(&ql_light));
    let (st_ql, body_ql) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ql.id,
                "pages_base64": [&ql_light_b64],
                "copies": 1,
                "settings": ql_settings
            })),
        )
        .await;
    assert_eq!(
        st_ql,
        StatusCode::BAD_REQUEST,
        "QL bicolor ink separating to 100% white must be rejected: {body_ql}"
    );
    let ql_sig = print_profiles::media_signature(&ql).unwrap();
    let (st_ql_sub, body_ql_sub) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": ql.id,
                "name": "ql-light-sub",
                "idempotency_key": "ql-light-sub",
                "pages_base64": [&ql_light_b64],
                "copies": 1,
                "settings": ql_settings,
                "target_fingerprint": ql.config.target_fingerprint(),
                "media_signature": ql_sig
            })),
        )
        .await;
    assert_eq!(
        st_ql_sub,
        StatusCode::BAD_REQUEST,
        "QL bicolor submit must reject: {body_ql_sub}"
    );
    assert!(
        body_ql_sub["error"]
            .as_str()
            .unwrap_or("")
            .contains("输出为空白"),
        "unexpected QL submit error: {body_ql_sub}"
    );

    // 2. Epson LW-Z5000 & Brother PT-P950NW with light-gray luma=200 (thresholds to white).
    let ep = env
        .add_ready(
            json!({
                "name": "LW-Z5000-Thresh",
                "manufacturer": "Epson",
                "adapter": models::ADAPTER_EPSON_LABELWORKS,
                "model": "LW-Z5000",
                "endpoint": "tcp://127.0.0.213:9100",
                "media_width_mm": 24,
                "enabled": true
            }),
            epson_cap("LW-Z5000", 24, 0),
        )
        .await;
    let pt = env
        .add_ready(
            json!({
                "name": "PT-P950NW-Thresh",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_RASTER,
                "model": "PT-P950NW",
                "endpoint": "tcp://127.0.0.214:9100",
                "media_width_mm": 24,
                "enabled": true
            }),
            brother_pt_cap(0x72, 24, 0x01),
        )
        .await;

    let mut ep_light = GrayImage::from_pixel(215, 240, Luma([255]));
    ep_light.put_pixel(20, 20, Luma([200]));
    let ep_light_b64 = STANDARD.encode(encode_luma_png(&ep_light));
    let (st_ep, _) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ep.id,
                "pages_base64": [&ep_light_b64],
                "copies": 1,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "after_job"}
            })),
        )
        .await;
    assert_eq!(st_ep, StatusCode::BAD_REQUEST);
    let (st_ep_legacy, _) = env
        .call(
            Method::POST,
            "/api/jobs",
            Some(json!({
                "printer_id": ep.id,
                "name": "ep-legacy-light",
                "document_format": "image/png",
                "copies": 1,
                "idempotency_key": "ep-legacy-light",
                "payload_base64": &ep_light_b64
            })),
        )
        .await;
    assert_eq!(st_ep_legacy, StatusCode::BAD_REQUEST);

    let pt_prof = label_printer_platform::print_profiles::resolve(
        &pt,
        serde_json::from_value(json!({"mode": "standard", "cut_mode": "each_label"})).unwrap(),
    )
    .unwrap()
    .1;
    let mut pt_light = GrayImage::from_pixel(200, pt_prof.printable_height_points, Luma([255]));
    pt_light.put_pixel(20, 20, Luma([200]));
    let pt_light_b64 = STANDARD.encode(encode_luma_png(&pt_light));
    let (st_pt_legacy, _) = env
        .call(
            Method::POST,
            "/api/jobs",
            Some(json!({
                "printer_id": pt.id,
                "name": "pt-legacy-light",
                "document_format": "image/png",
                "copies": 1,
                "idempotency_key": "pt-legacy-light",
                "payload_base64": &pt_light_b64
            })),
        )
        .await;
    assert_eq!(st_pt_legacy, StatusCode::BAD_REQUEST);

    let (_, jobs_after) = env.call(Method::GET, "/api/jobs", None).await;
    assert!(jobs_after["items"].as_array().unwrap().is_empty());
}

/// Should-Fix 1: Gap label total tape length sums `feed_length_mm` (pitch including gap) while
/// `page_lengths_mm` retains nominal `label_length_mm`.
#[tokio::test]
async fn should_fix1_gap_label_total_length_uses_feed_pitch_for_fbpl_and_tdrj() {
    let env = TestEnv::new();

    // 1. TD-4420TN (FBPL): SIZE 50 mm,30 mm + GAP 3 mm,0 mm × 10 labels => page=30.0, total=330.0
    let fbpl = env
        .add_ready(
            json!({
                "name": "TD-4420TN-Gap",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_FBPL,
                "model": "TD-4420TN",
                "endpoint": "tcp://127.0.0.206:9100",
                "enabled": true
            }),
            fbpl_cap("TD-4420TN"),
        )
        .await;
    let fbpl_img = GrayImage::from_pixel(200, 200, Luma([255]));
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": fbpl.id,
                "pages_base64": [STANDARD.encode(encode_luma_png(&fbpl_img))],
                "copies": 10,
                "settings": {
                    "mode": "standard",
                    "cut_mode": "none",
                    "label_width_mm": 50.0,
                    "label_length_mm": 30.0,
                    "media_sense": "gap",
                    "gap_mm": 3.0,
                    "gap_offset_mm": 0.0
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "TD-4420TN preview failed: {prev}");
    let lengths: Vec<f64> = prev["page_lengths_mm"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(lengths.len(), 10);
    for l in &lengths {
        assert!((*l - 30.0).abs() < 1e-6, "nominal length must stay 30 mm");
    }
    let total = prev["total_length_mm"].as_f64().unwrap();
    assert!(
        (total - 330.0).abs() < 1e-6,
        "TD-4420TN 10×(30mm+3mm gap) total_length_mm must be 330.0, got {total}"
    );

    // 2. TD-4550DNWB (TD/RJ): 50×30 mm + 3 mm gap, 300 dpi, label_pitch_dots = 389 =>
    //    feed_length_mm = 389 * 25.4 / 300 ≈ 32.935333 mm, 10 labels ≈ 329.3533 mm
    let td4550 = env
        .add_ready(
            json!({
                "name": "TD-4550DNWB-Gap",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_TDRJ,
                "model": "TD-4550DNWB",
                "endpoint": "tcp://127.0.0.207:9100",
                "enabled": true
            }),
            tdrj_cap("TD-4550DNWB"),
        )
        .await;
    let td_settings = json!({
        "mode": "standard",
        "cut_mode": "none",
        "label_width_mm": 50.0,
        "label_length_mm": 30.0,
        "media_sense": "gap",
        "gap_mm": 3.0
    });
    let resolved_prof = label_printer_platform::print_profiles::resolve(
        &td4550,
        serde_json::from_value(td_settings.clone()).unwrap(),
    )
    .unwrap()
    .1;
    let td_img = GrayImage::from_pixel(
        resolved_prof.max_length_dots.min(300),
        resolved_prof.printable_height_points,
        Luma([255]),
    );
    let (st, prev_td) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": td4550.id,
                "pages_base64": [STANDARD.encode(encode_luma_png(&td_img))],
                "copies": 10,
                "settings": td_settings
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "TD-4550DNWB preview failed: {prev_td}");
    let td_lengths: Vec<f64> = prev_td["page_lengths_mm"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(td_lengths.len(), 10);
    for l in &td_lengths {
        assert!(
            (*l - 30.0).abs() < 1e-6,
            "TD-4550DNWB nominal length must stay 30 mm"
        );
    }
    let expected_total = 10.0 * 389.0 * 25.4 / 300.0;
    let actual_total = prev_td["total_length_mm"].as_f64().unwrap();
    assert!(
        (actual_total - expected_total).abs() < 0.02,
        "TD-4550DNWB 10×389 dots @ 300dpi total_length_mm must be ~{expected_total:.4}, got {actual_total:.4}"
    );
}

/// Should-Fix 2: VC-500W direct LAN multi-copy `encoded_bytes` reports total wire transmitted bytes
/// (`1,952,724` for 325×1500 × 2 on 25 mm roll at 313 crossweb / 209 lpi), while `agent://` keeps
/// deduplicated bundle size (`976,749`).
#[tokio::test]
async fn should_fix2_vc500w_direct_lan_vs_agent_encoded_bytes() {
    let env = TestEnv::new();
    let cap_25 = vc500w_config_cap("1", 1.0, 313, 209);
    let vc_lan_25 = env
        .add_ready(
            json!({
                "name": "VC-500W-LAN-25",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_VC500W,
                "model": "VC-500W",
                "endpoint": "tcp://127.0.0.209:9100",
                "media_width_mm": 25,
                "enabled": true
            }),
            cap_25.clone(),
        )
        .await;
    let vc_agent_25 = env
        .add_ready(
            json!({
                "name": "VC-500W-Agent-25",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_VC500W,
                "model": "VC-500W",
                "endpoint": "agent://agent-vc/usb/vc-500w-25",
                "media_width_mm": 25,
                "enabled": true
            }),
            cap_25,
        )
        .await;

    let mut img = RgbaImage::from_pixel(325, 1500, Rgba([255, 255, 255, 255]));
    img.put_pixel(10, 10, Rgba([200, 40, 40, 255]));
    let b64 = STANDARD.encode(encode_rgba_png(&img));

    let (st_lan, prev_lan) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": vc_lan_25.id,
                "pages_base64": [&b64],
                "copies": 2,
                "settings": {"mode": "vivid", "cut_mode": "each_label"}
            })),
        )
        .await;
    assert_eq!(
        st_lan,
        StatusCode::OK,
        "VC-500W LAN preview failed: {prev_lan}"
    );
    let lan_bytes = prev_lan["encoded_bytes"].as_u64().unwrap() as usize;

    let (st_ag, prev_ag) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": vc_agent_25.id,
                "pages_base64": [&b64],
                "copies": 2,
                "settings": {"mode": "vivid", "cut_mode": "each_label"}
            })),
        )
        .await;
    assert_eq!(
        st_ag,
        StatusCode::OK,
        "VC-500W agent preview failed: {prev_ag}"
    );
    let agent_bytes = prev_ag["encoded_bytes"].as_u64().unwrap() as usize;

    let cfg: brother_vc500w::Vc500wConfig =
        serde_json::from_value(vc_lan_25.capabilities["config"].clone()).unwrap();
    let opts = brother_vc500w::Vc500wPrintOptions {
        copies: 2,
        ..Default::default()
    };
    let spec = brother_vc500w::Vc500wPageSpec {
        width: 325,
        height: 1500,
        orientation: brother_vc500w::Vc500wOrientation::Portrait,
        design_roll: None,
        includes_overprint_bleed: true,
    };
    let plan = brother_vc500w::plan_job(&cfg, &[spec], &opts).unwrap();
    let xml_bytes: usize = plan.dispatches.iter().map(|d| d.xml_command.len()).sum();
    assert_eq!(lan_bytes, plan.total_wire_rgb_bytes as usize + xml_bytes);
    assert_eq!(agent_bytes, plan.unique_rgb_bytes + xml_bytes);
    assert_eq!(agent_bytes, 976_749);
    assert_eq!(lan_bytes, 1_952_724);
}
