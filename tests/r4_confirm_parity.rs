//! Round-4 Confirm == Sent verification across ALL 7 native protocol families.
//! Uses directional asymmetric PNGs with mirror, rotate_180, reverse, collate, and cut modes to
//! verify that `/api/print/preview` confirmation preview PNG pixels, cuts, and lengths match the
//! re-encoded queued payload's `EncodedPageRecord`s.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{GrayImage, Luma, Rgba, RgbaImage, codecs::png::PngEncoder};
use label_printer_platform::{
    model::Printer,
    models,
    native_page_records::{PageRecordEncodeRequest, encode_adapter_records},
    native_payload, print_profiles,
    print_settings::{PrintMode, PrintSettings, output_order},
    protocol::{
        epson,
        page_record::{EffectivePixelBuffer, EffectivePixelFormat, EncodedPageRecord},
    },
};
use r3b_scheduling_helpers::add_epson;
use serde_json::{Value, json};
use unsupported_options_fixtures::{
    TestEnv, brother_pt_cap, epson_cap, fbpl_cap, ql_cap, ql2_cap, tdrj_cap, vc500w_cap,
};

fn make_asymmetric_luma_png(w: u32, h: u32, variant: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(w, h, Luma([255u8]));
    let x0 = (w / 5 + variant * 7).min(w.saturating_sub(24).max(1));
    let y0 = (h / 5 + variant * 5).min(h.saturating_sub(24).max(1));
    for y in y0..(y0 + 18).min(h) {
        for x in x0..(x0 + 4).min(w) {
            img.put_pixel(x, y, Luma([0u8]));
        }
    }
    for y in (y0 + 14).min(h.saturating_sub(4))..(y0 + 18).min(h) {
        for x in x0..(x0 + 18).min(w) {
            img.put_pixel(x, y, Luma([0u8]));
        }
    }
    if x0 + 14 < w && y0 + 2 < h {
        for dy in 0..3 {
            for dx in 0..3 {
                if x0 + 14 + dx < w && y0 + 2 + dy < h {
                    img.put_pixel(x0 + 14 + dx, y0 + 2 + dy, Luma([0u8]));
                }
            }
        }
    }
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ExtendedColorType::L8)
        .unwrap();
    out
}

fn make_asymmetric_rgba_png(w: u32, h: u32, variant: u32) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
    let x0 = (w / 5 + variant * 11).min(w.saturating_sub(40).max(1));
    let y0 = (h / 5 + variant * 9).min(h.saturating_sub(40).max(1));
    for y in y0..(y0 + 30).min(h) {
        for x in x0..(x0 + 10).min(w) {
            img.put_pixel(x, y, Rgba([20, 40, 210, 255]));
        }
    }
    for y in (y0 + 22).min(h.saturating_sub(8))..(y0 + 30).min(h) {
        for x in x0..(x0 + 34).min(w) {
            img.put_pixel(x, y, Rgba([220, 30, 30, 255]));
        }
    }
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ExtendedColorType::Rgba8)
        .unwrap();
    out
}

fn digest_from_preview_png(png_bytes: &[u8], format: EffectivePixelFormat) -> (u32, u32, String) {
    let dyn_img = image::load_from_memory(png_bytes).unwrap();
    let w = dyn_img.width();
    let h = dyn_img.height();
    let buf = match format {
        EffectivePixelFormat::Mono1Bit => {
            let mut b = EffectivePixelBuffer::new_mono(w, h);
            let rgb = dyn_img.to_rgb8();
            for y in 0..h {
                for x in 0..w {
                    let [r, g, bl] = rgb.get_pixel(x, y).0;
                    if r < 128 && g < 128 && bl < 128 {
                        b.set_mono_black(x, y);
                    }
                }
            }
            b
        }
        EffectivePixelFormat::BiColorBlackRed => {
            let mut b = EffectivePixelBuffer::new_bicolor(w, h);
            let rgb = dyn_img.to_rgb8();
            for y in 0..h {
                for x in 0..w {
                    let [r, g, bl] = rgb.get_pixel(x, y).0;
                    if r > 150 && g < 100 && bl < 100 {
                        b.set_bicolor_red(x, y);
                    } else if r < 128 && g < 128 && bl < 128 {
                        b.set_bicolor_black(x, y);
                    }
                }
            }
            b
        }
        EffectivePixelFormat::FullColorRgb24 => {
            // VC-500W confirmation previews are rotated 90° CCW back to landscape; rotate 90° CW
            // to match the cross-web-first wire RGB buffer hashed in `EncodedPageRecord`.
            let wire_img = dyn_img.rotate90();
            let raw = wire_img.to_rgb8().into_raw();
            let has_ink = raw.iter().any(|&v| v < 255);
            return (
                wire_img.width(),
                wire_img.height(),
                EffectivePixelBuffer::from_rgb24(wire_img.width(), wire_img.height(), raw, has_ink)
                    .unwrap()
                    .pixel_digest(),
            );
        }
    };
    (w, h, buf.pixel_digest())
}

fn reencode_stored_job(env: &TestEnv, printer: &Printer, job_id: &str) -> Vec<EncodedPageRecord> {
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let raw = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let cap = label_printer_platform::imaging::job_color_capability(printer, &native.settings);
    let source_pages: Vec<Vec<u8>> = native_payload::unpack_for_capability(&raw, cap)
        .unwrap()
        .into_iter()
        .map(|s| s.to_vec())
        .collect();
    let order = output_order(source_pages.len(), job.copies as u16, &native.settings).unwrap();
    encode_adapter_records(&PageRecordEncodeRequest {
        printer,
        source_pages: &source_pages,
        order: &order,
        copies: job.copies as u16,
        settings: &native.settings,
        with_preview_pngs: false,
    })
    .unwrap()
    .page_records
}

async fn assert_confirm_matches_sent(
    env: &TestEnv,
    printer: &Printer,
    label: &str,
    pages_png: &[Vec<u8>],
    copies: u16,
    settings: Value,
    idem: &str,
) {
    let pages_b64: Vec<String> = pages_png.iter().map(|p| STANDARD.encode(p)).collect();
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer.id,
                "pages_base64": pages_b64,
                "copies": copies,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "{label} preview failed: {prev}");

    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer.id,
                "name": label,
                "pages_base64": pages_b64,
                "copies": copies,
                "settings": prev["effective_settings"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": idem,
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "{label} submit failed: {created}");
    let job_id = created["job"]["id"].as_str().unwrap();

    let sent_records = reencode_stored_job(env, printer, job_id);
    let saved_records = env.state.store.job_page_records(job_id).unwrap().unwrap();
    assert_eq!(saved_records.len(), sent_records.len(), "{label} saved len");

    let prev_cuts: Vec<bool> = prev["cut_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_bool().unwrap())
        .collect();
    let sent_cuts: Vec<bool> = sent_records.iter().map(|r| r.cut_after).collect();
    assert_eq!(prev_cuts, sent_cuts, "{label} cut_after mismatch");

    let prev_total_mm = prev["total_length_mm"].as_f64().unwrap();
    let sent_total_mm: f64 = sent_records.iter().map(|r| r.feed_length_mm).sum();
    assert!(
        (prev_total_mm - sent_total_mm).abs() < 0.2,
        "{label} total_length_mm preview={prev_total_mm} sent={sent_total_mm}"
    );

    let prev_sources = prev["source_pages"].as_array().unwrap();
    assert_eq!(
        prev_sources.len(),
        pages_png.len(),
        "{label} source_pages len"
    );
    for (src_idx, sp) in prev_sources.iter().enumerate() {
        let png_bytes = STANDARD.decode(sp["png_base64"].as_str().unwrap()).unwrap();
        let sent_for_src = sent_records
            .iter()
            .find(|r| r.source_page_index == src_idx)
            .expect("source page present in sent records");
        let (pw, ph, pdigest) = digest_from_preview_png(&png_bytes, sent_for_src.pixel_format);
        assert_eq!(
            (pw, ph),
            (sent_for_src.width_dots, sent_for_src.height_dots),
            "{label} src {src_idx} preview dims vs sent dims"
        );
        assert_eq!(
            pdigest, sent_for_src.pixel_digest,
            "{label} src {src_idx} confirmation PNG pixels != sent encoded pixels"
        );
    }
}

#[tokio::test]
async fn confirm_preview_matches_sent_records_across_all_seven_families() {
    let env = TestEnv::new();

    // 1. Epson LW-Z5000 (plain mirror=false/true, reverse, collate, EachLabel/EveryN/AfterJob, half_cut)
    let ep_plain = add_epson(
        &env,
        "Z5000-Plain",
        "LW-Z5000",
        "tcp://127.0.0.101:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let ep_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let ep_pages = vec![
        make_asymmetric_luma_png(200, ep_h, 0),
        make_asymmetric_luma_png(220, ep_h, 1),
    ];
    for (idx, (mirror, rev, collate, cut_mode, cut_n, half_cut)) in [
        (false, false, true, "each_label", None, false),
        (true, true, false, "every_n", Some(3), false),
        (false, false, true, "after_job", None, true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut s = json!({
            "mode": "fast", "density": 0, "cut_mode": cut_mode,
            "mirror": mirror, "reverse_order": rev, "collate": collate,
            "half_cut": half_cut, "pre_print_cut": true,
        });
        if let Some(n) = cut_n {
            s["cut_every_n"] = json!(n);
        }
        assert_confirm_matches_sent(
            &env,
            &ep_plain,
            &format!("epson-plain-{idx}"),
            &ep_pages,
            2,
            s,
            &format!("r4-cs-ep-{idx}"),
        )
        .await;
    }

    // 2. Brother PT-P950NW (hardware mirror=true, chain_print=true, EveryN=2, half_cut=true)
    let pt = env
        .add_ready(
            json!({
                "name": "PT-P950NW-CS", "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_RASTER, "model": "PT-P950NW",
                "endpoint": "tcp://127.0.0.102:9100", "media_width_mm": 24, "enabled": true,
            }),
            brother_pt_cap(0x70, 24, 0x01),
        )
        .await;
    let std_settings = PrintSettings {
        mode: PrintMode::Standard,
        ..Default::default()
    };
    let pt_h = print_profiles::profile(&pt, &std_settings)
        .unwrap()
        .printable_height_points;
    let pt_pages = vec![
        make_asymmetric_luma_png(200, pt_h, 0),
        make_asymmetric_luma_png(210, pt_h, 1),
    ];
    for (idx, (mirror, chain, half_cut)) in [(false, false, false), (true, true, true)]
        .into_iter()
        .enumerate()
    {
        assert_confirm_matches_sent(
            &env,
            &pt,
            &format!("pt-{idx}"),
            &pt_pages,
            2,
            json!({
                "mode": "standard", "cut_mode": "every_n", "cut_every_n": 2,
                "mirror": mirror, "chain_print": chain, "half_cut": half_cut,
                "margin_mm": 2.0, "expected_media_type": 1,
            }),
            &format!("r4-cs-pt-{idx}"),
        )
        .await;
    }

    // 3. Brother QL-820NWB (mirror=true, EveryN=2)
    let ql = env
        .add_ready(
            json!({
                "name": "QL-820NWB-CS", "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_QL, "model": "QL-820NWB",
                "endpoint": "tcp://127.0.0.103:9100", "media_width_mm": 62, "enabled": true,
            }),
            ql_cap("QL-820NWB", "62"),
        )
        .await;
    let ql_h = print_profiles::profile(&ql, &std_settings)
        .unwrap()
        .printable_height_points;
    let ql_pages = vec![
        make_asymmetric_luma_png(360, ql_h, 0),
        make_asymmetric_luma_png(380, ql_h, 1),
    ];
    assert_confirm_matches_sent(
        &env,
        &ql,
        "ql-mirror-everyn",
        &ql_pages,
        2,
        json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 2, "mirror": true, "cut_at_end": true}),
        "r4-cs-ql-0",
    )
    .await;

    // 4. Brother QL-2150NWB (QL2 mirror=true, AfterJob)
    let ql2 = env
        .add_ready(
            json!({
                "name": "QL-2150NWB-CS", "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_QL2, "model": "QL-2150NWB",
                "endpoint": "tcp://127.0.0.104:9100", "media_width_mm": 62, "enabled": true,
            }),
            ql2_cap("QL-2150NWB", "62"),
        )
        .await;
    let ql2_h = print_profiles::profile(&ql2, &std_settings)
        .unwrap()
        .printable_height_points;
    let ql2_pages = vec![make_asymmetric_luma_png(360, ql2_h, 2)];
    assert_confirm_matches_sent(
        &env,
        &ql2,
        "ql2-mirror-afterjob",
        &ql2_pages,
        2,
        json!({"mode": "standard", "cut_mode": "after_job", "mirror": true, "cut_at_end": true}),
        "r4-cs-ql2-0",
    )
    .await;

    // 5. Brother TD-4550DNWB (TD/RJ hardware rotate_180=true, EveryN=2)
    let td = env
        .add_ready(
            json!({
                "name": "TD-4550DNWB-CS", "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_TDRJ, "model": "TD-4550DNWB",
                "endpoint": "tcp://127.0.0.105:9100", "enabled": true,
            }),
            tdrj_cap("TD-4550DNWB"),
        )
        .await;
    let td_h = print_profiles::profile(&td, &std_settings)
        .unwrap()
        .printable_height_points;
    let td_pages = vec![make_asymmetric_luma_png(360, td_h, 0)];
    assert_confirm_matches_sent(
        &env,
        &td,
        "tdrj-everyn2",
        &td_pages,
        2,
        json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 2, "cut_at_end": true}),
        "r4-cs-tdrj-0",
    )
    .await;

    // 6. Brother TD-4420TN (FBPL gap 50×30mm, rotate_180=true)
    let fb = env
        .add_ready(
            json!({
                "name": "TD-4420TN-CS", "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_FBPL, "model": "TD-4420TN",
                "endpoint": "tcp://127.0.0.106:9100", "enabled": true,
            }),
            fbpl_cap("TD-4420TN"),
        )
        .await;
    let fb_pages = vec![make_asymmetric_luma_png(200, 200, 1)];
    assert_confirm_matches_sent(
        &env,
        &fb,
        "fbpl-rotate180",
        &fb_pages,
        2,
        json!({
            "mode": "standard", "cut_mode": "none", "rotate_180": true,
            "label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap", "gap_mm": 3.0,
        }),
        "r4-cs-fbpl-0",
    )
    .await;

    // 7. Brother VC-500W (full-color RGBA directional graphic, 2 copies)
    let vc = env
        .add_ready(
            json!({
                "name": "VC-500W-CS", "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_VC500W, "model": "VC-500W",
                "endpoint": "tcp://127.0.0.107:9100", "media_width_mm": 50, "enabled": true,
            }),
            vc500w_cap(),
        )
        .await;
    let vc_prof = print_profiles::profile(
        &vc,
        &serde_json::from_value(json!({"mode": "vivid", "cut_mode": "each_label"})).unwrap(),
    )
    .unwrap();
    let vc_pages = vec![make_asymmetric_rgba_png(
        vc_prof.min_length_dots.max(600),
        vc_prof.printable_height_points,
        0,
    )];
    assert_confirm_matches_sent(
        &env,
        &vc,
        "vc500w-color",
        &vc_pages,
        2,
        json!({"mode": "vivid", "cut_mode": "each_label"}),
        "r4-cs-vc-0",
    )
    .await;
}
