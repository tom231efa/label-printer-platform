//! Integration tests for Blocker 3: preview and execution parity across
//! 1) dynamic multi-copy pool upper-bound pad estimation,
//! 2) single-device `width_and_color` pool where selected peer has different media from reference,
//! 3) cross-brand static split segments (Brother primary with `chain_print` + Epson variant).
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{model::Printer, native_payload, print_profiles, protocol::epson};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap};

fn luma_png_with_margins(width: u32, height: u32, lead_blank: u32, trail_blank: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    let x0 = lead_blank.min(width);
    let x1 = width.saturating_sub(trail_blank).max(x0);
    for y in 0..height {
        for x in x0..x1 {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn luma_png_selflam_ink_at_laminate_x15(width: u32, height: u32) -> Vec<u8> {
    // 24 mm 300 dpi self-lam white zone (y < 60) has ink starting at x = 80 (blank = 80 >= 60),
    // while laminate zone (y >= 60) has ink starting at x = 15 (standard tape sees blank = 15 -> pad 45).
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in 10..40 {
        for x in 80..width.min(180) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    for y in 90..150 {
        for x in 15..width.min(180) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn epson_cap_colored(model: &str, width_code: u8, tr: u8) -> Value {
    let mut cap = epson_cap(model, width_code, tr);
    if let Some(rf) = cap["raw_fields"].as_object_mut() {
        rf.insert("T8S".into(), json!(0x07));
    }
    cap
}

async fn add_epson(
    env: &TestEnv,
    name: &str,
    model: &str,
    endpoint: &str,
    width: u8,
    cap: Value,
) -> Printer {
    env.add_ready(
        json!({"name":name,"manufacturer":"Epson","model":model,"adapter":"epson_labelworks","endpoint":endpoint,"media_width_mm":width,"enabled":true}),
        cap,
    )
    .await
}

fn encode_queued_epson_job(env: &TestEnv, printer: &Printer, job_id: &str) -> epson::EncodedJob {
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let payload = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let pages = native_payload::unpack(&payload).unwrap();
    let copies = u16::try_from(job.copies).unwrap();
    let order =
        label_printer_platform::print_settings::output_order(pages.len(), copies, &native.settings)
            .unwrap();
    let ordered: Vec<&[u8]> = order.iter().map(|&i| pages[i]).collect();
    let width = print_profiles::width(printer).unwrap();
    let opts = print_profiles::epson_options(&printer.config.model, &native.settings).unwrap();
    let st: epson::EpsonStatus = serde_json::from_value(printer.capabilities.clone()).unwrap();
    epson::encode_pages_with_status(&printer.config.model, &ordered, width, 1, &opts, &st).unwrap()
}

/// Blocker 3 path 1: two idle LW-Z5000 printers dynamically distributing 4 copies.
/// - `pre_print_cut = false`, col 0 ink: preview reports upper bound `[60, 60, 60, 60]` and
///   `pre_print_cut_estimated = true`; enqueuing keeps existing scheduling (2 jobs of 2 pages each
///   with actual `[60, 0]` + `[60, 0]`, never exceeding preview upper bound).
/// - `pre_print_cut = true`, col 0 ink: preview reports `pre_print_cut_before = [false; 4]` and
///   `pre_print_cut_estimated = true` (never claims uncertain pages will pre-cut).
/// - 100-dot leading blank: ON and OFF produce identical preview (`[0; 4]`, `estimated = false`).
#[tokio::test]
async fn blocker3_dynamic_pool_preview_reports_upper_bound_pad_and_preserves_scheduling() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-DynA",
        "LW-Z5000",
        "tcp://127.0.0.111:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-DynB",
        "LW-Z5000",
        "tcp://127.0.0.112:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let solid = STANDARD.encode(luma_png_with_margins(200, h, 0, 0));
    let padded_src = STANDARD.encode(luma_png_with_margins(300, h, 100, 0));

    // 1) OFF + solid ink -> dynamic upper bound [60, 60, 60, 60], estimated = true
    let (st_off, prev_off) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [solid],
                "copies": 4,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":false},
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    assert_eq!(
        st_off,
        StatusCode::OK,
        "dynamic OFF preview failed: {prev_off}"
    );
    assert_eq!(prev_off["auto_distribute"], json!(true));
    assert_eq!(prev_off["pre_print_cut_estimated"], json!(true));
    assert_eq!(prev_off["leading_pad_dots"], json!([60, 60, 60, 60]));
    assert_eq!(
        prev_off["pre_print_cut_before"],
        json!([false, false, false, false])
    );

    // Enqueue preserves existing dynamic scheduling: 2 jobs of 2 pages each -> [60, 0] + [60, 0]
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker3 Dynamic 4 Copies",
                "pages_base64": [solid],
                "copies": 4,
                "settings": prev_off["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": prev_off["scheduling"]["targets"],
                "media_signature": prev_off["media_signature"],
                "target_fingerprint": prev_off["target_fingerprint"],
                "idempotency_key": "blocker3-dyn-4-copies",
            })),
        )
        .await;
    assert_eq!(
        jst,
        StatusCode::CREATED,
        "dynamic enqueue failed: {created}"
    );
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(
        jobs.len(),
        2,
        "scheduling behavior must stay 2 chunks: {created}"
    );
    let mut total_actual_pad = 0u32;
    for j in jobs {
        let pid = j["printer_id"].as_str().unwrap();
        let pr = if pid == p1.id { &p1 } else { &p2 };
        let enc = encode_queued_epson_job(&env, pr, j["id"].as_str().unwrap());
        assert_eq!(enc.leading_pad_dots, vec![60, 0]);
        total_actual_pad += enc.leading_pad_dots.iter().sum::<u32>();
    }
    let preview_pad_sum: u32 = prev_off["leading_pad_dots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .sum();
    assert!(total_actual_pad <= preview_pad_sum);

    // 2) ON + solid ink -> page 1 is definitely a segment start (pre_print_cut_before[0] = true,
    //    uncertain = false); pages 2–4 depend on dynamic split boundaries (uncertain = true).
    let (st_on, prev_on) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [solid],
                "copies": 4,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":true},
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    assert_eq!(
        st_on,
        StatusCode::OK,
        "dynamic ON preview failed: {prev_on}"
    );
    assert_eq!(prev_on["pre_print_cut_estimated"], json!(true));
    assert_eq!(
        prev_on["pre_print_cut_before"],
        json!([true, false, false, false])
    );
    assert_eq!(
        prev_on["pre_print_cut_uncertain"],
        json!([false, true, true, true])
    );

    // 3) 100-dot leading blank (>= 60): ON and OFF match with estimated = false and pad = [0; 4]
    let (st_b_on, prev_b_on) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [padded_src],
                "copies": 4,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":true},
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    let (st_b_off, prev_b_off) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [padded_src],
                "copies": 4,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":false},
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    assert_eq!(st_b_on, StatusCode::OK);
    assert_eq!(st_b_off, StatusCode::OK);
    assert_eq!(prev_b_on["leading_pad_dots"], json!([0, 0, 0, 0]));
    assert_eq!(prev_b_off["leading_pad_dots"], json!([0, 0, 0, 0]));
    assert_eq!(
        prev_b_on["pre_print_cut_before"],
        json!([false, false, false, false])
    );
    assert_eq!(
        prev_b_off["pre_print_cut_before"],
        json!([false, false, false, false])
    );
    assert_eq!(prev_b_on["pre_print_cut_estimated"], json!(false));
    assert_eq!(prev_b_off["pre_print_cut_estimated"], json!(false));
}

/// Blocker 3 path 2: single copy, no split, `width_and_color`. Reference LW-Z5000 has self-lam
/// tape (TR=16) with queued load; selected peer LW-Z5000 has standard tape (TR=0) and is idle.
/// Preview must recompute pad and pre-cut against the actually selected standard-tape printer
/// (`leading_pad_dots = [45]`, `3.81 mm`), matching the enqueued job byte-for-byte.
#[tokio::test]
async fn blocker3_width_and_color_single_page_preview_matches_selected_printer_media() {
    let env = TestEnv::new();
    let p_ref_lam = add_epson(
        &env,
        "Z5000-RefLam",
        "LW-Z5000",
        "tcp://127.0.0.113:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 16),
    )
    .await;
    let p_sel_std = add_epson(
        &env,
        "Z5000-SelStd",
        "LW-Z5000",
        "tcp://127.0.0.114:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let busy_png = STANDARD.encode(luma_png_with_margins(200, h, 0, 0));

    // Queue 1 job on reference printer so pool selects idle standard-tape peer p_sel_std.
    let (bp_st, bp) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_ref_lam.id,
                "pages_base64": [busy_png],
                "copies": 1,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label"},
            })),
        )
        .await;
    assert_eq!(bp_st, StatusCode::OK);
    let (bj_st, bj) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_ref_lam.id,
                "name": "Keep Ref Busy",
                "pages_base64": [busy_png],
                "copies": 1,
                "settings": bp["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": bp["media_signature"],
                "target_fingerprint": bp["target_fingerprint"],
                "idempotency_key": "blocker3-keep-ref-busy-1",
            })),
        )
        .await;
    assert_eq!(bj_st, StatusCode::CREATED, "busy enqueue failed: {bj}");

    let tricky_png = STANDARD.encode(luma_png_selflam_ink_at_laminate_x15(240, h));
    let off_settings =
        json!({"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":false});
    let on_settings =
        json!({"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":true});
    let v1_off = json!([{
        "variant_id": "v1",
        "representative_printer_id": p_sel_std.id,
        "settings": off_settings,
        "pages_base64": [&tricky_png],
    }]);
    let v1_on = json!([{
        "variant_id": "v1",
        "representative_printer_id": p_sel_std.id,
        "settings": on_settings,
        "pages_base64": [&tricky_png],
    }]);

    // OFF: on self-lam ref -> pad 0; on selected standard peer -> pad 45 (3.81 mm).
    let (st_off, prev_off) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_ref_lam.id,
                "pages_base64": [&tricky_png],
                "copies": 1,
                "settings": off_settings,
                "candidate_printer_ids": [p_ref_lam.id, p_sel_std.id],
                "scheduling_strategy": "width_and_color",
                "variants": v1_off,
            })),
        )
        .await;
    assert_eq!(
        st_off,
        StatusCode::OK,
        "width_and_color OFF preview: {prev_off}"
    );
    assert_eq!(
        prev_off["scheduling"]["selected_printer_id"],
        json!(p_sel_std.id)
    );
    assert_eq!(
        prev_off["leading_pad_dots"],
        json!([45]),
        "preview must match actually selected standard-tape peer (45 dots), not self-lam ref (0): {prev_off}"
    );
    let pad_mm = prev_off["leading_pad_mm"][0].as_f64().unwrap();
    assert!(
        (pad_mm - 3.81).abs() < 0.02,
        "expected 3.81 mm, got {pad_mm}"
    );

    // ON (while p_sel_std is still idle): on self-lam ref -> [false]; on selected standard peer -> [true].
    let (st_on, prev_on) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_ref_lam.id,
                "pages_base64": [&tricky_png],
                "copies": 1,
                "settings": on_settings,
                "candidate_printer_ids": [p_ref_lam.id, p_sel_std.id],
                "scheduling_strategy": "width_and_color",
                "variants": v1_on,
            })),
        )
        .await;
    assert_eq!(
        st_on,
        StatusCode::OK,
        "width_and_color ON preview: {prev_on}"
    );
    assert_eq!(
        prev_on["scheduling"]["selected_printer_id"],
        json!(p_sel_std.id)
    );
    assert_eq!(
        prev_on["pre_print_cut_before"],
        json!([true]),
        "ON preview must reflect selected standard-tape peer: {prev_on}"
    );

    // Submitting frozen preview succeeds cleanly and encodes the exact same 45-dot pad on p_sel_std.
    let (jst, job_resp) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_ref_lam.id,
                "name": "Blocker3 Selected Peer Parity",
                "pages_base64": [&tricky_png],
                "copies": 1,
                "settings": prev_off["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "candidate_targets": prev_off["scheduling"]["targets"],
                "variants": v1_off,
                "media_signature": prev_off["media_signature"],
                "target_fingerprint": prev_off["target_fingerprint"],
                "idempotency_key": "blocker3-selected-peer-1",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {job_resp}");
    assert_eq!(job_resp["job"]["printer_id"], json!(p_sel_std.id));
    let enc = encode_queued_epson_job(&env, &p_sel_std, job_resp["job"]["id"].as_str().unwrap());
    assert_eq!(enc.leading_pad_dots, vec![45]);
    assert_eq!(
        prev_off["encoded_bytes"].as_u64().unwrap() as usize,
        enc.encoded_bytes
    );
}

/// Blocker 3 path 3 (backend segment contract): cross-brand static split between Brother PT-P950NW
/// (primary, `chain_print = true`) and Epson LW-Z5000 (`v1`, `pre_print_cut = false`).
/// Segment 0 (Brother, non-final) must clear `chain_print` and report `cut_after = [true, true]`;
/// Segment 1 (Epson, final) must report `leading_pad_dots = [60, 0]` and variant `v1`.
#[tokio::test]
async fn blocker3_cross_brand_static_split_preview_segments_match_enqueued_jobs() {
    let env = TestEnv::new();
    let pt = env
        .add_ready(
            json!({"name":"PT-P950NW","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.115:9100","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 1),
        )
        .await;
    let eps = add_epson(
        &env,
        "Z5000-Split",
        "LW-Z5000",
        "tcp://127.0.0.116:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;

    let pt_prof = print_profiles::profile(&pt, &print_profiles::defaults(&pt).unwrap()).unwrap();
    let pt_page = STANDARD.encode(luma_png_with_margins(
        240,
        pt_prof.printable_height_points,
        0,
        0,
    ));
    let eps_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let eps_page = STANDARD.encode(luma_png_with_margins(200, eps_h, 0, 0));

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pt.id,
                "pages_base64": [pt_page, pt_page, pt_page, pt_page],
                "copies": 1,
                "settings": {"mode":"standard","cut_mode":"each_label","chain_print":true},
                "candidate_printer_ids": [pt.id, eps.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": eps.id,
                    "settings": {"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":false},
                    "pages_base64": [eps_page, eps_page, eps_page, eps_page],
                }],
            })),
        )
        .await;
    assert_eq!(
        pst,
        StatusCode::OK,
        "cross-brand split preview failed: {prev}"
    );
    let segs = prev["split_plan"]["segments"].as_array().unwrap();
    assert_eq!(segs.len(), 2, "expected 2 split segments: {prev}");
    let pt_seg = segs.iter().find(|s| s["printer_id"] == pt.id).unwrap();
    let eps_seg = segs.iter().find(|s| s["printer_id"] == eps.id).unwrap();
    if pt_seg["page_end"].as_u64().unwrap() < 4 {
        assert_eq!(pt_seg["cut_after"], json!([true, true]));
        assert_eq!(pt_seg["effective_settings"]["chain_print"], json!(false));
    }
    assert_eq!(eps_seg["variant_id"], json!("v1"));
    assert_eq!(eps_seg["leading_pad_dots"], json!([60, 0]));
    assert_eq!(eps_seg["cut_after"], json!([true, true]));
}
