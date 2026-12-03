//! Reproduction and acceptance tests for r3c-fix-scheduling:
//! - Blocker 5 (VC-500W agent 10 MB budget & portrait target-geometry physical length)
//! - Should-Fix Row 2 (compressed actual-size fallback & pool per-segment 64 MB precheck)
//! - Full 7-protocol-family length & byte-budget audit (`preview_length == actual_feed_length`,
//!   `budget >= actual_bytes`).
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgb, RgbImage};
use label_printer_platform::{
    print_profiles,
    print_settings::PrintSettings,
    protocol::{
        brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w, epson,
    },
};
use r3b_scheduling_helpers::{add_epson, b64_luma};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{
    TestEnv, add_all_family_printers, brother_pt_cap, epson_cap, png_b64_for_resolved_profile,
    png_bytes,
};

fn vc500w_25mm_cap(lpi: u32) -> Value {
    let cfg_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <model_name>VC-500W</model_name>
  <serial_number>SNVC500W25</serial_number>
  <fw_version_number>2025060100</fw_version_number>
  <wlan0_mac_address>02:00:00:00:00:99</wlan0_mac_address>
  <crossweb_dpi>313</crossweb_dpi>
  <maxprintsize>432</maxprintsize>
  <idle_off_timeout>60</idle_off_timeout>
  <user_speed>normal</user_speed>
  <tab_length_mm>10</tab_length_mm>
  <tracking_width_offset>0</tracking_width_offset>
  <fullcut_trim>-1</fullcut_trim>
  <kisscut_trim_lead>2</kisscut_trim_lead>
  <kisscut_trim_trail>-2</kisscut_trim_trail>
  <cutmode>full</cutmode>
  <brightness>0</brightness>
  <color_balance_red>0</color_balance_red>
  <color_balance_green>0</color_balance_green>
  <color_balance_blue>0</color_balance_blue>
  <media_feature>
    <cassette_type>1</cassette_type>
    <cassette_sn>CASS25</cassette_sn>
    <width_inches>1.0</width_inches>
    <media_id>CZ1004001</media_id>
    <media_length_initial>197</media_length_initial>
    <tape_lane_id>LANE1</tape_lane_id>
    <adhesive>standard</adhesive>
    <topcoat>gloss</topcoat>
  </media_feature>
  <media_modes>
    <media_mode><mode>vivid</mode><speed>0</speed><lpi>{lpi}</lpi></media_mode>
    <media_mode><mode>color</mode><speed>1</speed><lpi>313</lpi></media_mode>
  </media_modes>
</config>"#
    );
    let status_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<status>
  <print_state>IDLE</print_state>
  <print_job_stage>READY FOR PRINT</print_job_stage>
  <print_job_error>NONE</print_job_error>
  <remain>120</remain>
  <print_line>0</print_line>
  <print_num>0</print_num>
</status>"#;
    let cfg = brother_vc500w::parse_config_xml(cfg_xml.as_bytes()).unwrap();
    let status = brother_vc500w::parse_status_xml(status_xml.as_bytes()).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["config"] = serde_json::to_value(&cfg).unwrap();
    cap
}

fn solid_rgb_png_b64(width: u32, height: u32) -> String {
    let img = RgbImage::from_pixel(width, height, Rgb([20, 120, 220]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

fn compressible_mono_png_b64(width: u32, height: u32) -> String {
    // Clean label with a narrow text-like stripe: compresses well under TIFF PackBits.
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in (height / 3)..(height * 2 / 3) {
        for x in 20..80.min(width) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

fn incompressible_mono_png_b64(width: u32, height: u32) -> String {
    // Pseudo-random per-pixel pattern so adjacent bytes in each raster line differ and TIFF
    // PackBits cannot compress the 16-byte line below ~16 bytes (~23.7 MB across 3 × 99 pages).
    let img = GrayImage::from_fn(width, height, |x, y| {
        let mut v = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA6B);
        v ^= v >> 13;
        v = v.wrapping_mul(0xC2B2_AE35);
        v ^= v >> 16;
        Luma([if (v & 1) == 0 { 0 } else { 255 }])
    });
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

/// Blocker 5 (exact review-report scenario):
/// 1) Loopback USB agent VC-500W, 5 labels 325 × 2448..=2452: unique RGB = 11,943,750 B > 10 MB.
///    Both preview and enqueue MUST reject with 400 "打印数据超过 10 MB".
/// 2) Portrait 325 × 2448 × 2 copies on 25 mm CZ-1004 (`crossweb_dpi=313, lpi=313`):
///    Preview `total_length_mm` MUST be ~397.31 mm (matching `dst_height * 25.4 / lpi * 2`),
///    NOT 52.75 mm!
#[tokio::test]
async fn blocker5_vc500w_agent_budget_and_portrait_geometry_length() {
    let env = TestEnv::new();
    let vc_agent = env
        .add_ready(
            json!({
                "name": "VC-500W-USB",
                "manufacturer": "Brother",
                "model": "VC-500W",
                "adapter": "brother_vc500w",
                "endpoint": "agent://ag1/usb/vc500w-1",
                "media_width_mm": 25,
                "enabled": true,
            }),
            vc500w_25mm_cap(313),
        )
        .await;
    let settings = json!({
        "mode": "vivid",
        "cut_mode": "each_label",
        "half_cut": false,
        "brightness": 0,
        "color_balance": [0, 0, 0]
    });

    // 1) 5 portrait labels 325 x 2448..=2452 -> 11,943,750 RGB bytes + XML > 10,485,760 B.
    let five_pages: Vec<String> = (2448..=2452).map(|h| solid_rgb_png_b64(325, h)).collect();
    let (pst, prev_over) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": vc_agent.id,
                "pages_base64": five_pages,
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(
        pst,
        StatusCode::BAD_REQUEST,
        "VC-500W agent over 10 MB must be rejected in preview: {prev_over}"
    );
    assert!(
        prev_over["error"].as_str().unwrap_or("").contains("10 MB"),
        "expected 10 MB error, got: {prev_over}"
    );

    let sig = print_profiles::media_signature(&vc_agent).unwrap().unwrap();
    let (jst, enq_over) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": vc_agent.id,
                "name": "VC500W Over 10MB",
                "pages_base64": five_pages,
                "copies": 1,
                "settings": settings,
                "dispatch_mode": "fixed",
                "candidate_targets": [],
                "media_signature": sig,
                "target_fingerprint": vc_agent.config.target_fingerprint(),
                "idempotency_key": "r3c-b5-vc-over-10mb",
            })),
        )
        .await;
    assert_eq!(
        jst,
        StatusCode::BAD_REQUEST,
        "VC-500W agent over 10 MB must be rejected in enqueue: {enq_over}"
    );
    assert!(
        enq_over["error"].as_str().unwrap_or("").contains("10 MB"),
        "expected 10 MB error, got: {enq_over}"
    );

    // 2) Single 325 x 2448 portrait image x 2 copies: fits in 10 MB (unique RGB = 2,386,800 B + 2 XML)
    //    and preview physical length MUST equal actual feed length ~397.31 mm (198.6556 mm each).
    let one_portrait = solid_rgb_png_b64(325, 2448);
    let (p2st, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": vc_agent.id,
                "pages_base64": [&one_portrait],
                "copies": 2,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(
        p2st,
        StatusCode::OK,
        "VC-500W 2-copy portrait failed: {prev2}"
    );
    let total_mm = prev2["total_length_mm"].as_f64().unwrap();
    let expected_each_mm = 2448.0 * 25.4 / 313.0;
    let expected_total_mm = expected_each_mm * 2.0;
    assert!(
        (total_mm - expected_total_mm).abs() < 0.05,
        "expected ~{expected_total_mm:.2} mm (397.31 mm), got {total_mm:.2} mm"
    );
    let encoded_bytes = prev2["encoded_bytes"].as_u64().unwrap() as usize;
    let unique_rgb = 325 * 2448 * 3;
    assert!(
        encoded_bytes > unique_rgb,
        "VC-500W budget must include XML commands beyond unique RGB ({encoded_bytes} <= {unique_rgb})"
    );
}

/// Should-Fix Row 2 (exact review-report examples):
/// 1) PT-E550W (compressed TIFF PackBits) via single agent AND dual agent, 3 pages × 99 copies:
///    worst-case upper bound is ~23.76 MB (> 10 MB), actual compressed is ~1.3 MB (<= 10 MB).
///    MUST be accepted on both single agent and dual agent!
///    Non-compressible checkerboard that genuinely exceeds 10 MB MUST still be rejected.
/// 2) Two direct LAN LW-Z5000, 1 page (2300 × 240) × 1,000 copies:
///    whole batch = 87.4 MB (> 64 MB), per-segment (500 each) = 43.7 MB (<= 64 MB).
///    Pool preview & enqueue MUST succeed (2 segments), while fixed/single-device MUST reject 400!
#[tokio::test]
async fn row2_compressed_actual_size_fallback_and_pool_per_segment_budget() {
    let env = TestEnv::new();

    // Part A: PT-E550W single & dual agent, 3 pages x 99 copies.
    let e550_a = env
        .add_ready(
            json!({
                "name": "PT-E550W-A",
                "manufacturer": "Brother",
                "model": "PT-E550W",
                "adapter": "brother_raster",
                "endpoint": "agent://ag-e550/usb/dev-1",
                "media_width_mm": 24,
                "enabled": true,
            }),
            brother_pt_cap(0x66, 24, 1),
        )
        .await;
    let e550_b = env
        .add_ready(
            json!({
                "name": "PT-E550W-B",
                "manufacturer": "Brother",
                "model": "PT-E550W",
                "adapter": "brother_raster",
                "endpoint": "agent://ag-e550/usb/dev-2",
                "media_width_mm": 24,
                "enabled": true,
            }),
            brother_pt_cap(0x66, 24, 1),
        )
        .await;
    let pt_pages = vec![
        compressible_mono_png_b64(4000, 128),
        compressible_mono_png_b64(4000, 128),
        compressible_mono_png_b64(4000, 128),
    ];
    let pt_settings = json!({
        "mode": "standard",
        "cut_mode": "each_label",
        "collate": true
    });

    // Single agent preview + enqueue MUST accept!
    let (spst, sprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": e550_a.id,
                "pages_base64": pt_pages,
                "copies": 99,
                "settings": pt_settings,
            })),
        )
        .await;
    assert_eq!(
        spst,
        StatusCode::OK,
        "single PT-E550W agent compressed 3x99 must succeed: {sprev}"
    );
    assert!(
        sprev["encoded_bytes"].as_u64().unwrap() < 10 * 1024 * 1024,
        "expected actual compressed size < 10 MB: {sprev}"
    );
    let (sjst, sjob) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": e550_a.id,
                "name": "E550W Compressed Single",
                "pages_base64": pt_pages,
                "copies": 99,
                "settings": sprev["effective_settings"],
                "dispatch_mode": "fixed",
                "candidate_targets": [],
                "media_signature": sprev["media_signature"],
                "target_fingerprint": sprev["target_fingerprint"],
                "idempotency_key": "r3c-row2-e550-single",
            })),
        )
        .await;
    assert_eq!(
        sjst,
        StatusCode::CREATED,
        "single PT-E550W enqueue failed: {sjob}"
    );

    // Dual agent pool preview + enqueue MUST accept!
    let (dpst, dprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": e550_a.id,
                "candidate_printer_ids": [e550_a.id, e550_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": pt_pages,
                "copies": 99,
                "settings": pt_settings,
            })),
        )
        .await;
    assert_eq!(
        dpst,
        StatusCode::OK,
        "dual PT-E550W agent compressed 3x99 must succeed: {dprev}"
    );
    assert_eq!(dprev["auto_distribute"], json!(true));
    let (djst, djob) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": e550_a.id,
                "name": "E550W Compressed Dual",
                "pages_base64": pt_pages,
                "copies": 99,
                "settings": dprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": dprev["scheduling"]["targets"],
                "media_signature": dprev["media_signature"],
                "target_fingerprint": dprev["target_fingerprint"],
                "idempotency_key": "r3c-row2-e550-dual",
            })),
        )
        .await;
    assert_eq!(
        djst,
        StatusCode::CREATED,
        "dual PT-E550W enqueue failed: {djob}"
    );

    // Genuinely incompressible job exceeding 10 MB MUST still be rejected!
    let noisy = vec![
        incompressible_mono_png_b64(4000, 128),
        incompressible_mono_png_b64(4000, 128),
        incompressible_mono_png_b64(4000, 128),
    ];
    let (nst, nprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": e550_a.id,
                "pages_base64": noisy,
                "copies": 99,
                "settings": pt_settings,
            })),
        )
        .await;
    assert_eq!(
        nst,
        StatusCode::BAD_REQUEST,
        "truly incompressible >10 MB job must still be rejected: {nprev}"
    );

    // Part B: Two direct LAN Epsons, 1 page (2300 x 240) x 1,000 copies (total 87.4 MB > 64 MB,
    //         500 copies per segment = 43.7 MB <= 64 MB).
    let eps_a = add_epson(
        &env,
        "Z5000-LAN-A",
        "LW-Z5000",
        "tcp://127.0.0.151:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let eps_b = add_epson(
        &env,
        "Z5000-LAN-B",
        "LW-Z5000",
        "tcp://127.0.0.152:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let big_page = b64_luma(2300, h, 0, 0);
    let eps_settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "each_label"
    });

    // Fixed single-device 1,000 copies (87.4 MB > 64 MB) MUST be rejected.
    let (fst, fprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_a.id,
                "pages_base64": [&big_page],
                "copies": 1000,
                "settings": eps_settings,
            })),
        )
        .await;
    assert_eq!(
        fst,
        StatusCode::BAD_REQUEST,
        "single LAN Epson 1000 copies (87.4 MB) must reject: {fprev}"
    );

    // Dual LAN Epson pool 1,000 copies (43.7 MB per device) MUST succeed in preview & enqueue!
    let (ppst, pprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_a.id,
                "candidate_printer_ids": [eps_a.id, eps_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&big_page],
                "copies": 1000,
                "settings": eps_settings,
            })),
        )
        .await;
    assert_eq!(
        ppst,
        StatusCode::OK,
        "dual LAN Epson 1000 copies (43.7 MB each) must succeed in preview: {pprev}"
    );
    assert_eq!(pprev["auto_distribute"], json!(true));
    let (pjst, pjob) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": eps_a.id,
                "name": "Dual LAN Epson 1000",
                "pages_base64": [&big_page],
                "copies": 1000,
                "settings": pprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": pprev["scheduling"]["targets"],
                "media_signature": pprev["media_signature"],
                "target_fingerprint": pprev["target_fingerprint"],
                "idempotency_key": "r3c-row2-epson-1000",
            })),
        )
        .await;
    assert_eq!(
        pjst,
        StatusCode::CREATED,
        "dual LAN Epson 1000 copies must succeed in enqueue: {pjob}"
    );
    let created_jobs = pjob["jobs"].as_array().unwrap();
    assert_eq!(created_jobs.len(), 2, "must split into 2 segments: {pjob}");
}

/// Full 7-protocol-family length & byte-budget audit:
/// For every native adapter family (`brother_raster`, `epson_labelworks`, `brother_ql`,
/// `brother_ql2`, `brother_fbpl`, `brother_tdrj`, `brother_vc500w`), assert:
///   1) `preview_page_length_mm == actual_encoder_feed_length_mm`
///   2) `preview_encoded_bytes >= actual_encoded_wire_or_agent_bytes`
#[tokio::test]
async fn all_seven_protocol_families_preview_length_and_budget_match_encoder() {
    let env = TestEnv::new();
    let printers = add_all_family_printers(&env).await;
    let by_key = |k: &str| {
        printers
            .iter()
            .find(|(key, _)| *key == k)
            .unwrap()
            .1
            .clone()
    };

    // 1. brother_raster (PT-P950NW uncompressed)
    {
        let p = by_key("pt");
        let settings = print_profiles::defaults(&p).unwrap();
        let (resolved, prof) = print_profiles::resolve(&p, settings).unwrap();
        let b64 = png_b64_for_resolved_profile(&prof);
        let raw = STANDARD.decode(&b64).unwrap();
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id, "pages_base64": [&b64], "copies": 2, "settings": resolved
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "pt: {prev}");
        let opts = print_profiles::brother_options(&resolved, &p).unwrap();
        let enc = brother::encode_job(&[raw.as_slice(), raw.as_slice()], 24, &opts).unwrap();
        let w = prev["source_pages"][0]["width"].as_u64().unwrap() as f64;
        let expected_mm = (w + 2.0 * f64::from(opts.margin_dots)) * 25.4 / f64::from(prof.feed_dpi);
        let got_mm = prev["page_lengths_mm"][0].as_f64().unwrap();
        assert!(
            (got_mm - expected_mm).abs() < 1e-3,
            "pt len: {got_mm} vs {expected_mm}"
        );
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= enc.encoded_bytes);
    }

    // 2. epson_labelworks (LW-Z5000 with pre_print_cut = false)
    {
        let p = by_key("epson");
        let mut settings = print_profiles::defaults(&p).unwrap();
        settings.pre_print_cut = Some(false);
        let (resolved, prof) = print_profiles::resolve(&p, settings).unwrap();
        let b64 = b64_luma(300, prof.printable_height_points, 0, 0);
        let raw = STANDARD.decode(&b64).unwrap();
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id, "pages_base64": [&b64], "copies": 2, "settings": resolved
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "epson: {prev}");
        let opts = print_profiles::epson_options(&p.config.model, &resolved).unwrap();
        let st_eps: epson::EpsonStatus = serde_json::from_value(p.capabilities.clone()).unwrap();
        let enc = epson::encode_pages_with_status(
            &p.config.model,
            &[raw.as_slice(), raw.as_slice()],
            24,
            1,
            &opts,
            &st_eps,
        )
        .unwrap();
        for (i, &pad) in enc.leading_pad_dots.iter().enumerate() {
            let expected_mm = f64::from(300 + pad) * 25.4 / f64::from(prof.feed_dpi);
            let got_mm = prev["page_lengths_mm"][i].as_f64().unwrap();
            assert!(
                (got_mm - expected_mm).abs() < 1e-3,
                "epson len[{i}]: {got_mm} vs {expected_mm}"
            );
        }
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= enc.encoded_bytes);
    }

    // 3. brother_ql (QL-820NWB continuous)
    {
        let p = by_key("ql");
        let settings = print_profiles::defaults(&p).unwrap();
        let (resolved, prof) = print_profiles::resolve(&p, settings).unwrap();
        let b64 = png_b64_for_resolved_profile(&prof);
        let raw = STANDARD.decode(&b64).unwrap();
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id, "pages_base64": [&b64], "copies": 2, "settings": resolved
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "ql: {prev}");
        let ql = label_printer_platform::models::find(&p.config.adapter, &p.config.model)
            .unwrap()
            .brother_ql()
            .unwrap();
        let (media, opts) = print_profiles::ql_options(&resolved, &p).unwrap();
        let enc =
            brother_ql::encode_job(ql, &[raw.as_slice(), raw.as_slice()], media, &opts).unwrap();
        let w = prev["source_pages"][0]["width"].as_u64().unwrap() as f64;
        let margin = opts.resolved_margin_dots(ql, media).unwrap();
        let expected_mm = (w + 2.0 * f64::from(margin)) * 25.4 / f64::from(prof.feed_dpi);
        let got_mm = prev["page_lengths_mm"][0].as_f64().unwrap();
        assert!(
            (got_mm - expected_mm).abs() < 1e-3,
            "ql len: {got_mm} vs {expected_mm}"
        );
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= enc.encoded_bytes);
    }

    // 4. brother_ql2 (QL-2150NWB continuous)
    {
        let p = by_key("ql2");
        let settings = print_profiles::defaults(&p).unwrap();
        let (resolved, prof) = print_profiles::resolve(&p, settings).unwrap();
        let b64 = png_b64_for_resolved_profile(&prof);
        let raw = STANDARD.decode(&b64).unwrap();
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id, "pages_base64": [&b64], "copies": 2, "settings": resolved
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "ql2: {prev}");
        let ql2 = label_printer_platform::models::find(&p.config.adapter, &p.config.model)
            .unwrap()
            .brother_ql2()
            .unwrap();
        let (media, opts) = print_profiles::ql2_options(&resolved, &p).unwrap();
        let enc =
            brother_ql2::encode_job(ql2, &[raw.as_slice(), raw.as_slice()], &media, &opts).unwrap();
        let w = prev["source_pages"][0]["width"].as_u64().unwrap() as f64;
        let margin = opts.resolved_margin_dots(ql2, &media).unwrap();
        let expected_mm = (w + 2.0 * f64::from(margin)) * 25.4 / f64::from(prof.feed_dpi);
        let got_mm = prev["page_lengths_mm"][0].as_f64().unwrap();
        assert!(
            (got_mm - expected_mm).abs() < 1e-3,
            "ql2 len: {got_mm} vs {expected_mm}"
        );
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= enc.encoded_bytes);
    }

    // 5. brother_fbpl (TD-4420TN)
    {
        let p = by_key("fbpl");
        let settings = print_profiles::defaults(&p).unwrap();
        let (resolved, prof) = print_profiles::resolve(&p, settings).unwrap();
        let b64 = png_b64_for_resolved_profile(&prof);
        let raw = STANDARD.decode(&b64).unwrap();
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id, "pages_base64": [&b64], "copies": 2, "settings": resolved
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "fbpl: {prev}");
        let mut opts = print_profiles::fbpl_options(&resolved, &p).unwrap();
        opts.copies = 2;
        let enc = brother_fbpl::encode_job(&p.config.model, &[raw.as_slice()], &opts).unwrap();
        let expected_mm = opts.label_size.length.to_mm_hundredths() as f64 / 100.0;
        let got_mm = prev["page_lengths_mm"][0].as_f64().unwrap();
        assert!(
            (got_mm - expected_mm).abs() < 1e-3,
            "fbpl len: {got_mm} vs {expected_mm}"
        );
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= enc.encoded_bytes);
    }

    // 6. brother_tdrj (TD-4550DNWB)
    {
        let p = by_key("tdrj");
        let settings = print_profiles::defaults(&p).unwrap();
        let (resolved, prof) = print_profiles::resolve(&p, settings).unwrap();
        let b64 = png_b64_for_resolved_profile(&prof);
        let raw = STANDARD.decode(&b64).unwrap();
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id, "pages_base64": [&b64], "copies": 2, "settings": resolved
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "tdrj: {prev}");
        let model = label_printer_platform::models::find(&p.config.adapter, &p.config.model)
            .unwrap()
            .brother_tdrj()
            .unwrap();
        let (_rm, opts) = print_profiles::tdrj_options(&resolved, &p).unwrap();
        let enc =
            brother_tdrj::encode_job(model, &[raw.as_slice(), raw.as_slice()], &opts).unwrap();
        let w = prev["source_pages"][0]["width"].as_u64().unwrap() as f64;
        let expected_mm = (w + 2.0 * f64::from(opts.margin_dots)) * 25.4 / f64::from(prof.feed_dpi);
        let got_mm = prev["page_lengths_mm"][0].as_f64().unwrap();
        assert!(
            (got_mm - expected_mm).abs() < 1e-3,
            "tdrj len: {got_mm} vs {expected_mm}"
        );
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= enc.encoded_bytes);
    }

    // 7. brother_vc500w (portrait + anisotropic lpi != crossweb_dpi)
    {
        let p_vc = env
            .add_ready(
                json!({
                    "name": "VC-500W-Aniso",
                    "manufacturer": "Brother",
                    "model": "VC-500W",
                    "adapter": "brother_vc500w",
                    "endpoint": "tcp://127.0.0.1:19299",
                    "media_width_mm": 25,
                    "enabled": true,
                }),
                vc500w_25mm_cap(209),
            )
            .await;
        let settings = PrintSettings {
            mode: label_printer_platform::print_settings::PrintMode::Vivid,
            cut_mode: label_printer_platform::print_settings::CutMode::EachLabel,
            brightness: Some(0),
            color_balance: Some([0, 0, 0]),
            ..Default::default()
        };
        let raw = png_bytes(325, 1500);
        let b64 = STANDARD.encode(&raw);
        let (st, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p_vc.id, "pages_base64": [&b64], "copies": 2, "settings": settings
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "vc500w: {prev}");
        let cfg = print_profiles::vc500w_live_config(&p_vc).unwrap();
        let mut opts = print_profiles::vc500w_options(&settings).unwrap();
        opts.copies = 2;
        let roll = cfg.loaded_roll().unwrap();
        let rm = cfg.resolve_mode(opts.mode).unwrap();
        let (ori, bleed) = print_profiles::vc500w_infer_page_geometry_hint(
            325,
            1500,
            roll,
            cfg.crossweb_dpi,
            rm.lpi,
        );
        let enc = brother_vc500w::encode_job(
            &cfg,
            &[brother_vc500w::Vc500wPageInput {
                image: brother_vc500w::Vc500wImageInput::Encoded(&raw),
                orientation: ori,
                design_roll: None,
                includes_overprint_bleed: bleed,
            }],
            &opts,
        )
        .unwrap();
        let actual_mm = f64::from(enc.pages[0].geometry.dst_height) * 25.4 / f64::from(rm.lpi);
        let got_mm = prev["page_lengths_mm"][0].as_f64().unwrap();
        assert!(
            (got_mm - actual_mm).abs() < 1e-3,
            "vc500w len: {got_mm} vs {actual_mm}"
        );
        let actual_agent_blob = enc.plan.unique_rgb_bytes
            + enc
                .plan
                .dispatches
                .iter()
                .map(|d| d.xml_command.len())
                .sum::<usize>();
        assert!(prev["encoded_bytes"].as_u64().unwrap() as usize >= actual_agent_blob);
    }
}
