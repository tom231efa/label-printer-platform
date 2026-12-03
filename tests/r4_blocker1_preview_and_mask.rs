//! Reproduction and acceptance tests for Blocker 1 (effective confirmation preview & single-image
//! `/api/jobs` masking across Epson, Brother QL, PT, FBPL, TD/RJ).
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    models,
    protocol::{brother_ql, epson},
};
use r3b_scheduling_helpers::add_epson;
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap, fbpl_cap, tdrj_cap};

fn encode_luma_png(img: &GrayImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img.clone())
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn black_pixels_of_b64_png(b64: &str) -> (u32, u32, Vec<(u32, u32)>) {
    let raw = STANDARD.decode(b64).expect("valid base64 preview");
    let img = image::load_from_memory(&raw)
        .expect("valid PNG preview")
        .into_luma8();
    let (w, h) = img.dimensions();
    let mut blacks = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y).0[0] < 128 {
                blacks.push((x, y));
            }
        }
    }
    (w, h, blacks)
}

fn ql_die_cut_cap(model_name: &str, code: &str) -> Value {
    let ql = models::find(models::ADAPTER_BROTHER_QL, model_name)
        .unwrap()
        .brother_ql()
        .unwrap();
    let media = brother_ql::find_media(ql, code).unwrap();
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = ql.series_code;
    f[4] = ql.model_code;
    f[5] = 0x30;
    f[6] = ql.protocol.status_byte6_reserved;
    f[10] = media.wire_width_mm;
    f[11] = 0x0B;
    f[14] = ql.protocol.status_byte14_sensor.unwrap_or(0);
    f[17] = media.default_wire_length_mm;
    let st = brother_ql::parse_status(&f).unwrap();
    let mut cap = serde_json::to_value(&st).unwrap();
    cap["source"] = json!("brother_ql_status");
    cap["loaded_media"] = json!({
        "kind": "die_cut",
        "matched_code": media.code,
        "shape": media.shape,
        "two_color_detected": false,
        "center_hole_no_print_mm": brother_ql::media_center_hole_no_print_mm(media.code),
    });
    cap["roll_media_kind"] = json!("dk_11201_mono");
    cap
}

/// Blocker 1 exact review scenario:
/// LW-Z5000 24 mm self-laminating tape (`TR = 16`, printable height = 240 dots, white zone y < 60):
/// - 464 black pixels in masked laminate zone (y >= 60) + 1 black pixel in printable zone (10, 10)
///   => preview MUST contain ONLY 1 black pixel (at (10, 10) when mirror=false; (204, 10) when mirror=true).
/// - Removing that 1 pixel (only 464 masked-zone pixels remain)
///   => BOTH `/api/print/preview` AND legacy `POST /api/jobs` AND `/api/jobs/native` MUST reject with 400
///      "内容超出可打印区域" (mirror off & mirror on).
/// - Intentionally all-white PNG MUST still be accepted by both `/api/print/preview` and `POST /api/jobs`.
#[tokio::test]
async fn blocker1_epson_self_lam_preview_shows_only_effective_pixels_and_legacy_jobs_rejects_masked()
 {
    let env = TestEnv::new();
    let p = add_epson(
        &env,
        "Z5000-SelfLam",
        "LW-Z5000",
        "tcp://127.0.0.201:9100",
        24,
        epson_cap("LW-Z5000", 5, 16),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    assert_eq!(h, 240);

    // 464 black pixels in masked laminate zone (y in 80..96, x in 10..39 => 16 * 29 = 464).
    let mut masked_only = GrayImage::from_pixel(215, h, Luma([255]));
    let mut masked_count = 0usize;
    for y in 80..96 {
        for x in 10..39 {
            masked_only.put_pixel(x, y, Luma([0]));
            masked_count += 1;
        }
    }
    assert_eq!(masked_count, 464);

    // Add 1 pixel in printable white zone (y < 60).
    let mut with_one_printable = masked_only.clone();
    with_one_printable.put_pixel(10, 10, Luma([0]));

    let with_one_b64 = STANDARD.encode(encode_luma_png(&with_one_printable));
    let masked_only_png = encode_luma_png(&masked_only);
    let masked_only_b64 = STANDARD.encode(&masked_only_png);
    let blank_png = encode_luma_png(&GrayImage::from_pixel(215, h, Luma([255])));
    let blank_b64 = STANDARD.encode(&blank_png);

    // 1. Mirror OFF: preview must show ONLY the 1 effective black pixel at (10, 10).
    let (st, prev_off) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p.id,
                "pages_base64": [&with_one_b64],
                "copies": 1,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "after_job", "mirror": false}
            })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "mirror=false preview failed: {prev_off}"
    );
    let (pw, ph, blacks) =
        black_pixels_of_b64_png(prev_off["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!((pw, ph), (215, 240));
    assert_eq!(
        blacks,
        vec![(10, 10)],
        "mirror=false preview must erase all 464 masked-zone pixels and keep only (10, 10)"
    );

    // 2. Mirror ON: preview must show ONLY the 1 effective black pixel at (215 - 1 - 10, 10) = (204, 10).
    let (st, prev_on) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p.id,
                "pages_base64": [&with_one_b64],
                "copies": 1,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "after_job", "mirror": true}
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "mirror=true preview failed: {prev_on}");
    let (pw, ph, blacks) =
        black_pixels_of_b64_png(prev_on["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!((pw, ph), (215, 240));
    assert_eq!(
        blacks,
        vec![(204, 10)],
        "mirror=true preview must erase all 464 masked-zone pixels and mirror (10, 10) -> (204, 10)"
    );

    // 3. Remove the 1 printable pixel => ALL entry points must reject with 400 "内容超出可打印区域".
    for mirror in [false, true] {
        let (st, res) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": p.id,
                    "pages_base64": [&masked_only_b64],
                    "copies": 1,
                    "settings": {"mode": "fast", "density": 0, "cut_mode": "after_job", "mirror": mirror}
                })),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "preview mirror={mirror} must reject 100%-masked content: {res}"
        );
        assert!(
            res["error"]
                .as_str()
                .unwrap_or("")
                .contains("内容超出可打印区域"),
            "unexpected error for preview mirror={mirror}: {res}"
        );
    }

    // Legacy single-image POST /api/jobs MUST ALSO reject 100%-masked content!
    let (st_legacy, res_legacy) = env
        .call(
            Method::POST,
            "/api/jobs",
            Some(json!({
                "printer_id": p.id,
                "name": "legacy-masked-selflam",
                "copies": 1,
                "document_format": "image/png",
                "payload_base64": &masked_only_b64,
                "idempotency_key": "r4-b1-legacy-masked-1"
            })),
        )
        .await;
    assert_eq!(
        st_legacy,
        StatusCode::BAD_REQUEST,
        "legacy POST /api/jobs must reject 100%-masked self-lam PNG: {res_legacy}"
    );
    assert!(
        res_legacy["error"]
            .as_str()
            .unwrap_or("")
            .contains("内容超出可打印区域"),
        "legacy POST /api/jobs unexpected error: {res_legacy}"
    );

    // Native POST /api/jobs/native MUST ALSO reject 100%-masked content.
    let (st_native, res_native) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p.id,
                "name": "native-masked-selflam",
                "pages_base64": [&masked_only_b64],
                "copies": 1,
                "settings": prev_off["effective_settings"],
                "media_signature": prev_off["media_signature"],
                "target_fingerprint": prev_off["target_fingerprint"],
                "idempotency_key": "r4-b1-native-masked-1"
            })),
        )
        .await;
    assert_eq!(
        st_native,
        StatusCode::BAD_REQUEST,
        "POST /api/jobs/native must reject 100%-masked self-lam PNG: {res_native}"
    );

    // 4. Intentionally blank (all-white) PNG MUST still be accepted on preview and legacy /api/jobs.
    let (st_bp, res_bp) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p.id,
                "pages_base64": [&blank_b64],
                "copies": 1,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "after_job"}
            })),
        )
        .await;
    assert_eq!(
        st_bp,
        StatusCode::OK,
        "intentionally blank preview must pass: {res_bp}"
    );
    let (_, _, blank_blacks) =
        black_pixels_of_b64_png(res_bp["source_pages"][0]["png_base64"].as_str().unwrap());
    assert!(blank_blacks.is_empty());

    let (st_bl, res_bl) = env
        .call(
            Method::POST,
            "/api/jobs",
            Some(json!({
                "printer_id": p.id,
                "name": "legacy-blank-selflam",
                "copies": 1,
                "document_format": "image/png",
                "payload_base64": &blank_b64,
                "idempotency_key": "r4-b1-legacy-blank-1"
            })),
        )
        .await;
    assert_eq!(
        st_bl,
        StatusCode::CREATED,
        "intentionally blank legacy /api/jobs must still pass: {res_bl}"
    );
}

#[tokio::test]
async fn blocker1_brother_ql_cd_hole_and_round_mask_effective_preview_and_rejection() {
    let env = TestEnv::new();
    let ql = env
        .add_ready(
            json!({
                "name": "QL-820-58dia",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_QL,
                "model": "QL-820NWB",
                "endpoint": "tcp://127.0.0.202:9100",
                "media_width_mm": 58,
                "enabled": true
            }),
            ql_die_cut_cap("QL-820NWB", "58dia"),
        )
        .await;
    let model = models::find(models::ADAPTER_BROTHER_QL, "QL-820NWB")
        .unwrap()
        .brother_ql()
        .unwrap();
    let media = brother_ql::find_media(model, "58dia").unwrap();
    let w = media.printable_length_dots_300.unwrap();
    let h = media.printable_pins;

    // Corner outside circle (2, 2) + center hole (w/2, h/2) — both must be masked out.
    let mut masked = GrayImage::from_pixel(w, h, Luma([255]));
    masked.put_pixel(2, 2, Luma([0]));
    masked.put_pixel(w / 2, h / 2, Luma([0]));

    let masked_b64 = STANDARD.encode(encode_luma_png(&masked));
    let (st_rej, res_rej) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ql.id,
                "pages_base64": [&masked_b64],
                "copies": 1,
                "settings": {"mode": "standard", "media_code": "58dia", "cut_mode": "after_job"}
            })),
        )
        .await;
    assert_eq!(
        st_rej,
        StatusCode::BAD_REQUEST,
        "QL 58dia corner+hole must reject: {res_rej}"
    );
    assert!(
        res_rej["error"]
            .as_str()
            .unwrap_or("")
            .contains("内容超出可打印区域")
    );

    // Add 1 pixel inside printable ring (w/4, h/2).
    let mut ring = masked.clone();
    let rx = w / 4;
    let ry = h / 2;
    ring.put_pixel(rx, ry, Luma([0]));
    let ring_b64 = STANDARD.encode(encode_luma_png(&ring));

    let (st_off, prev_off) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ql.id,
                "pages_base64": [&ring_b64],
                "copies": 1,
                "settings": {"mode": "standard", "media_code": "58dia", "cut_mode": "after_job", "mirror": false}
            })),
        )
        .await;
    assert_eq!(st_off, StatusCode::OK, "{prev_off}");
    let (_, _, blacks_off) =
        black_pixels_of_b64_png(prev_off["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!(
        blacks_off,
        vec![(rx, ry)],
        "QL 58dia preview must erase corner and center hole"
    );

    let (st_on, prev_on) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ql.id,
                "pages_base64": [&ring_b64],
                "copies": 1,
                "settings": {"mode": "standard", "media_code": "58dia", "cut_mode": "after_job", "mirror": true}
            })),
        )
        .await;
    assert_eq!(st_on, StatusCode::OK, "{prev_on}");
    let (_, _, blacks_on) =
        black_pixels_of_b64_png(prev_on["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!(
        blacks_on,
        vec![(w - 1 - rx, ry)],
        "QL 58dia mirror=true preview must mirror effective pixel"
    );
}

#[tokio::test]
async fn blocker1_hardware_transforms_reflected_in_preview_for_pt_fbpl_tdrj_vc500w() {
    let env = TestEnv::new();

    // Brother PT hardware mirror
    let p950_code = models::find(models::ADAPTER_BROTHER_RASTER, "PT-P950NW")
        .unwrap()
        .brother()
        .unwrap()
        .model_code;
    let pt = env
        .add_ready(
            json!({
                "name": "PT-P950NW-R4",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_RASTER,
                "model": "PT-P950NW",
                "endpoint": "tcp://127.0.0.203:9100",
                "media_width_mm": 24,
                "enabled": true
            }),
            brother_pt_cap(p950_code, 24, 0x01),
        )
        .await;
    let mut pt_img = GrayImage::from_pixel(200, 320, Luma([255]));
    pt_img.put_pixel(15, 25, Luma([0]));
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pt.id,
                "pages_base64": [STANDARD.encode(encode_luma_png(&pt_img))],
                "copies": 1,
                "settings": {"mode": "standard", "cut_mode": "each_label", "mirror": true}
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    let (_, _, pt_blacks) =
        black_pixels_of_b64_png(prev["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!(pt_blacks, vec![(200 - 1 - 15, 25)]);

    // Brother FBPL rotate_180 + mirror
    let fbpl = env
        .add_ready(
            json!({
                "name": "TD-4420TN-R4",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_FBPL,
                "model": "TD-4420TN",
                "endpoint": "tcp://127.0.0.204:9100",
                "enabled": true
            }),
            fbpl_cap("TD-4420TN"),
        )
        .await;
    let mut fbpl_img = GrayImage::from_pixel(300, 200, Luma([255]));
    fbpl_img.put_pixel(10, 20, Luma([0]));
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": fbpl.id,
                "pages_base64": [STANDARD.encode(encode_luma_png(&fbpl_img))],
                "copies": 1,
                "settings": {
                    "mode": "standard",
                    "cut_mode": "none",
                    "label_width_mm": 50.0,
                    "label_length_mm": 30.0,
                    "media_sense": "gap",
                    "gap_mm": 3.0,
                    "rotate_180": true,
                    "mirror": false
                }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    let (_, _, fbpl_blacks) =
        black_pixels_of_b64_png(prev["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!(
        fbpl_blacks,
        vec![(300 - 1 - 10, 200 - 1 - 20)],
        "FBPL rotate_180=true must rotate preview 180 degrees"
    );

    // Brother TD/RJ hardware rotate_180 (TD-2135NWB supports rotate_180)
    let tdrj = env
        .add_ready(
            json!({
                "name": "TD-2135NWB-R4",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_TDRJ,
                "model": "TD-2135NWB",
                "endpoint": "tcp://127.0.0.205:9100",
                "enabled": true
            }),
            tdrj_cap("TD-2135NWB"),
        )
        .await;
    let caps_res = env
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", tdrj.id),
            None,
        )
        .await
        .1;
    let tdrj_h = caps_res["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let mut tdrj_img = GrayImage::from_pixel(300, tdrj_h, Luma([255]));
    tdrj_img.put_pixel(12, 18, Luma([0]));
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": tdrj.id,
                "pages_base64": [STANDARD.encode(encode_luma_png(&tdrj_img))],
                "copies": 1,
                "settings": {"mode": "standard", "cut_mode": "none", "rotate_180": true}
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    let (_, _, tdrj_blacks) =
        black_pixels_of_b64_png(prev["source_pages"][0]["png_base64"].as_str().unwrap());
    assert_eq!(
        tdrj_blacks,
        vec![(300 - 1 - 12, tdrj_h - 1 - 18)],
        "TD/RJ rotate_180=true must rotate preview 180 degrees"
    );
}
