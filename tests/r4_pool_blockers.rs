//! Reproduction and acceptance tests for round-4 pool fixes:
//! - Blocker 4a: Dynamic cross-vendor pool (Epson EachLabel + Brother PT-P950NW EveryN=3,
//!   Brother pre-queued 1 job, 8 labels) definite cuts must match actual wire-decoded cuts.
//! - Blocker 4b: Dynamic cross-vendor pool (Brother half_cut + after_job, segment ends at page 5
//!   with full cut) variant preview entry must reflect feasible segment outcomes instead of
//!   single-device whole-job cuts.
//! - Blocker 5: Three independent LW-Z5000 agents (69 & 72 copies, after_job, pre_print_cut ON
//!   and OFF with 11,750-dot labels): when first-segment agent goes offline, runtime reassignment
//!   must not add unconfirmed full cuts, pre-print cuts, or exceed confirmed tape length upper bound.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod r4_pool_wire_decode;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{model::Printer, print_profiles, protocol::epson};
use r3b_scheduling_helpers::{add_epson, epson_cap_colored};
use r4_pool_wire_decode::{WireSheet, wire_decode_stored_job};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Cursor};
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap};

/// Directional asymmetric monochrome PNG: dense black block strictly on the left side (`x < w/4`)
/// so mirroring or wrong-page ordering immediately flips `left_heavy`.
fn asymmetric_left_png_b64(width: u32, height: u32, lead_blank: u32) -> String {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    let x0 = lead_blank.min(width.saturating_sub(4));
    let x1 = (x0 + (width / 5).max(8)).min(width);
    for y in (height / 5)..(height * 4 / 5).max(1) {
        for x in x0..x1 {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

fn collect_effective_batch_wire_sheets(
    env: &TestEnv,
    printers: &[&Printer],
    batch_id: &str,
) -> Vec<(usize, String, WireSheet)> {
    let pmap: HashMap<String, Printer> = printers
        .iter()
        .map(|p| (p.id.clone(), (*p).clone()))
        .collect();
    let (_, jobs) = env.state.store.batch_detail(batch_id).unwrap().unwrap();
    let mut active: Vec<_> = jobs
        .into_iter()
        .filter(|j| j.status != "canceled")
        .collect();
    active.sort_by_key(|j| {
        j.native
            .as_ref()
            .and_then(|n| n.batch.as_ref())
            .map_or(0, |b| b.page_start)
    });
    let mut out = Vec::new();
    for job in active {
        assert_ne!(
            job.status, "failed",
            "unexpected failed job {} ({:?})",
            job.id, job.detail
        );
        let page_start = job
            .native
            .as_ref()
            .and_then(|n| n.batch.as_ref())
            .map_or(1, |b| b.page_start);
        let decoded = wire_decode_stored_job(&env.state.store, &pmap, &job.id);
        for (i, sheet) in decoded.into_iter().enumerate() {
            out.push((page_start + i, job.printer_id.clone(), sheet));
        }
    }
    out
}

async fn add_p950nw(env: &TestEnv, name: &str, endpoint: &str) -> Printer {
    env.add_ready(
        json!({
            "name": name, "manufacturer": "Brother", "model": "PT-P950NW",
            "adapter": "brother_raster", "endpoint": endpoint,
            "media_width_mm": 24, "enabled": true,
        }),
        brother_pt_cap(0x70, 24, 1),
    )
    .await
}

async fn prequeue_fixed(
    env: &TestEnv,
    p: &Printer,
    page: &str,
    copies: u16,
    settings: Value,
    idem: &str,
) {
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p.id, "pages_base64": [page], "copies": copies, "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "{prev}");
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p.id, "name": idem, "pages_base64": [page], "copies": copies,
                "settings": prev["effective_settings"], "dispatch_mode": "fixed",
                "media_signature": prev["media_signature"], "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"], "idempotency_key": idem,
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "{created}");
}

/// Blocker 4a (exact 4th review example):
/// 8 labels, Epson LW-Z5000 (`each_label`) + Brother PT-P950NW (`every_n = 3`), Brother has 1
/// pre-queued job. Enqueue distributes Epson 1..=5 and Brother 6..=8. Brother's wire encoding cuts
/// ONLY after page 8 (NOT page 6). Preview MUST NOT mark page 6 as definite full cut!
#[tokio::test]
async fn blocker4a_dynamic_cross_vendor_every_n_does_not_mark_false_definite_cut() {
    let env = TestEnv::new();
    let eps = add_epson(
        &env,
        "Z5000-B4A",
        "LW-Z5000",
        "tcp://127.0.0.171:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let bro = add_p950nw(&env, "P950NW-B4A", "tcp://127.0.0.172:9100").await;

    let eps_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let bro_h = print_profiles::profile(&bro, &print_profiles::defaults(&bro).unwrap())
        .unwrap()
        .printable_height_points;
    let eps_page = asymmetric_left_png_b64(600, eps_h, 0);
    let bro_page = asymmetric_left_png_b64(720, bro_h, 0);

    // Pre-queue 1 job (1 label) on Brother so initial water-filling gives Epson 1..=5, Brother 6..=8.
    prequeue_fixed(
        &env,
        &bro,
        &bro_page,
        1,
        json!({"mode": "standard", "cut_mode": "each_label"}),
        "r4-b4a-prequeue-1",
    )
    .await;

    // Dynamic cross-vendor preview: 8 copies, Epson EachLabel + Brother EveryN=3.
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps.id,
                "candidate_printer_ids": [eps.id, bro.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [&eps_page],
                "copies": 8,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "each_label",
                    "pre_print_cut": true,
                },
                "variants": [{
                    "variant_id": "v_bro",
                    "representative_printer_id": bro.id,
                    "settings": {
                        "mode": "standard",
                        "cut_mode": "every_n",
                        "cut_every_n": 3,
                    },
                    "pages_base64": [&bro_page],
                }],
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "preview failed: {prev}");
    assert_eq!(prev["auto_distribute"], json!(true));

    // Enqueue with the confirmed fingerprint and decode real wire bytes!
    let v_bro_settings = prev["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["variant_id"] == "v_bro")
        .unwrap()["effective_settings"]
        .clone();
    let (jst, enq) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": eps.id,
                "name": "Blocker 4a Cross-Vendor",
                "pages_base64": [&eps_page],
                "copies": 8,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r4-b4a-enq-1",
                "variants": [{
                    "variant_id": "v_bro",
                    "representative_printer_id": bro.id,
                    "settings": v_bro_settings,
                    "pages_base64": [&bro_page],
                }],
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {enq}");
    let batch_id = enq["batch"]["batch_id"].as_str().unwrap();

    let sheets = collect_effective_batch_wire_sheets(&env, &[&eps, &bro], batch_id);
    assert_eq!(sheets.len(), 8);
    // Verify the actual split is Epson 1..=5, Brother 6..=8, and Brother cuts ONLY at page 8.
    assert!(sheets[0..5].iter().all(|(_, pid, _)| pid == &eps.id));
    assert!(sheets[5..8].iter().all(|(_, pid, _)| pid == &bro.id));
    let actual_cuts: Vec<bool> = sheets.iter().map(|(_, _, s)| s.cut_after).collect();
    assert_eq!(
        actual_cuts,
        vec![true, true, true, true, true, false, false, true],
        "Brother segment 6..=8 wire stream must cut ONLY at page 8"
    );

    // Every definite cut / definite non-cut promised by preview MUST hold on actual wire output!
    let prev_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
    let prev_unc: Vec<bool> = serde_json::from_value(prev["cut_after_uncertain"].clone()).unwrap();
    for i in 0..8 {
        if !prev_unc[i] {
            assert_eq!(
                prev_cuts[i],
                actual_cuts[i],
                "page {} preview promised definite cut_after={}, but wire stream had {} (prev={prev})",
                i + 1,
                prev_cuts[i],
                actual_cuts[i]
            );
        }
    }
    // Specifically page 6 (index 5) MUST be uncertain, and page 8 (index 7) MUST be definite cut.
    assert!(
        prev_unc[5],
        "page 6 must be uncertain (待定), not definite full cut: {prev}"
    );
    assert!(
        !prev_unc[7] && prev_cuts[7],
        "page 8 must be definite full cut: {prev}"
    );
}

/// Blocker 4b (exact 4th review example):
/// Brother PT-P950NW (`half_cut = true`, `cut_mode = after_job`) + Epson LW-Z5000 (`each_label`)
/// in dynamic cross-vendor pool (8 copies, Epson pre-queued 1 job so Brother gets 1..=5 and
/// full-cuts at page 5). Both pool preview AND Brother variant tab metadata (`variants[v_bro]`)
/// MUST NOT claim page 5 is a definite non-full-cut (must mark page 5 `cut_after_uncertain = true`).
#[tokio::test]
async fn blocker4b_dynamic_brother_variant_tab_matches_feasible_segment_cuts() {
    let env = TestEnv::new();
    let eps = add_epson(
        &env,
        "Z5000-B4B",
        "LW-Z5000",
        "tcp://127.0.0.173:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let bro = add_p950nw(&env, "P950NW-B4B", "tcp://127.0.0.174:9100").await;

    let eps_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let bro_h = print_profiles::profile(&bro, &print_profiles::defaults(&bro).unwrap())
        .unwrap()
        .printable_height_points;
    let eps_page = asymmetric_left_png_b64(600, eps_h, 0);
    let bro_page = asymmetric_left_png_b64(720, bro_h, 0);

    // Pre-queue 2 jobs on Epson so Brother receives 1..=5 and Epson receives 6..=8.
    prequeue_fixed(
        &env,
        &eps,
        &eps_page,
        2,
        json!({"mode": "fast", "density": 0, "cut_mode": "each_label"}),
        "r4-b4b-prequeue-1",
    )
    .await;

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps.id,
                "candidate_printer_ids": [eps.id, bro.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [&eps_page],
                "copies": 8,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "after_job",
                    "half_cut": false,
                    "pre_print_cut": true,
                },
                "variants": [{
                    "variant_id": "v_bro",
                    "representative_printer_id": bro.id,
                    "settings": {
                        "mode": "standard",
                        "cut_mode": "after_job",
                        "half_cut": true,
                    },
                    "pages_base64": [&bro_page],
                }],
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "preview failed: {prev}");
    let v_bro = prev["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["variant_id"] == "v_bro")
        .expect("v_bro present");

    // Enqueue and verify Brother's segment ends at page 5 with BOTH full cut and half cut!
    let (jst, enq) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": eps.id,
                "name": "Blocker 4b Brother Half+AfterJob",
                "pages_base64": [&eps_page],
                "copies": 8,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r4-b4b-enq-1",
                "variants": [{
                    "variant_id": "v_bro",
                    "representative_printer_id": bro.id,
                    "settings": v_bro["effective_settings"],
                    "pages_base64": [&bro_page],
                }],
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {enq}");
    let batch_id = enq["batch"]["batch_id"].as_str().unwrap();
    let sheets = collect_effective_batch_wire_sheets(&env, &[&eps, &bro], batch_id);
    assert_eq!(sheets.len(), 8);
    assert!(sheets[0..5].iter().all(|(_, pid, _)| pid == &bro.id));
    assert!(
        sheets[4].2.cut_after && sheets[4].2.half_cut_after == Some(true),
        "Brother segment end at page 5 must encode both full cut and half cut: {:?}",
        sheets[4].2
    );

    // Brother variant entry MUST include `cut_after_uncertain` and MUST NOT falsely mark page 5
    // as definite non-full-cut (uncertain=false, cut_after=false)!
    let v_cut_unc: Vec<bool> = serde_json::from_value(
        v_bro
            .get("cut_after_uncertain")
            .cloned()
            .unwrap_or(Value::Null),
    )
    .expect("v_bro must carry cut_after_uncertain for dynamic pool model tab");
    let v_cut: Vec<bool> = serde_json::from_value(v_bro["cut_after"].clone()).unwrap();
    assert_eq!(v_cut_unc.len(), 8);
    assert!(
        v_cut_unc[4] || v_cut[4],
        "Brother variant tab at page 5 must NOT claim definite non-full-cut when segment 1..=5 full-cuts: {v_bro}"
    );
    // Final page 8 on Brother is always definite full cut + half cut.
    assert!(
        !v_cut_unc[7] && v_cut[7],
        "page 8 must be definite full cut on Brother tab: {v_bro}"
    );
}

/// Blocker 5 (exact 4th review examples):
/// Three independent agents each with LW-Z5000, `after_job`:
/// 1) 69 copies, `pre_print_cut = true` (11,800 dots -> 23+23+23): first-segment agent goes offline.
///    Runtime reassignment MUST NOT produce extra cut at page 12 or extra pre-print cut at page 13!
/// 2) 69 copies, `pre_print_cut = false`, 11,750 dots: preview `total_length_mm` (~68,658.74 mm)
///    MUST NOT be exceeded by actual wire-decoded feed length after reassignment!
/// 3) 72 copies, `after_job`, `pre_print_cut = true` and `false` (both 24+24+24 tight budget AND
///    smaller label): first-segment agent goes offline -> actual wire cuts/pre-cuts/length never
///    exceed confirmation page!
#[tokio::test]
async fn blocker5_three_agents_runtime_reassignment_preserves_confirmed_cuts_precut_and_length() {
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();

    // Case 1 & 2: 69 copies, 11,750 dots, after_job, pre_print_cut = false AND true.
    for (pre_print_cut, width_dots, copies, tag) in [
        (true, 11_800u32, 69u16, "69-precut-on"),
        (false, 11_750u32, 69u16, "69-precut-off-11750"),
        (true, 11_200u32, 72u16, "72-precut-on-tight"),
        (false, 11_200u32, 72u16, "72-precut-off-tight"),
        (false, 600u32, 72u16, "72-precut-off-small"),
    ] {
        let env = TestEnv::new();
        let ag1 = add_epson(
            &env,
            "Z5000-Ag1",
            "LW-Z5000",
            &format!("agent://ag-b5-1-{tag}/usb/1"),
            24,
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
        let ag2 = add_epson(
            &env,
            "Z5000-Ag2",
            "LW-Z5000",
            &format!("agent://ag-b5-2-{tag}/usb/2"),
            24,
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
        let ag3 = add_epson(
            &env,
            "Z5000-Ag3",
            "LW-Z5000",
            &format!("agent://ag-b5-3-{tag}/usb/3"),
            24,
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
        let page = asymmetric_left_png_b64(width_dots, h, 0);
        let settings = json!({
            "mode": "fast",
            "density": 0,
            "cut_mode": "after_job",
            "pre_print_cut": pre_print_cut,
        });

        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": ag1.id,
                    "candidate_printer_ids": [ag1.id, ag2.id, ag3.id],
                    "scheduling_strategy": "model_and_media",
                    "pages_base64": [&page],
                    "copies": copies,
                    "settings": settings,
                })),
            )
            .await;
        assert_eq!(pst, StatusCode::OK, "[{tag}] preview failed: {prev}");
        assert_eq!(prev["auto_distribute"], json!(true), "[{tag}]");

        let (jst, enq) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": ag1.id,
                    "name": format!("Blocker 5 {tag}"),
                    "pages_base64": [&page],
                    "copies": copies,
                    "settings": prev["effective_settings"],
                    "dispatch_mode": "pool",
                    "scheduling_strategy": "model_and_media",
                    "candidate_targets": prev["scheduling"]["targets"],
                    "media_signature": prev["media_signature"],
                    "target_fingerprint": prev["target_fingerprint"],
                    "plan_fingerprint": prev["plan_fingerprint"],
                    "idempotency_key": format!("r4-b5-{tag}"),
                })),
            )
            .await;
        assert_eq!(jst, StatusCode::CREATED, "[{tag}] enqueue failed: {enq}");
        let batch_id = enq["batch"]["batch_id"].as_str().unwrap().to_owned();
        let init_jobs = enq["jobs"].as_array().unwrap();
        assert_eq!(init_jobs.len(), 3, "[{tag}] expected 3 initial segments");

        // Find the printer holding segment 1 (page_start == 1) and take it offline!
        let first_seg_pid = init_jobs
            .iter()
            .find(|j| j["native"]["batch"]["page_start"] == 1)
            .unwrap()["printer_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let offline_printer = [&ag1, &ag2, &ag3]
            .into_iter()
            .find(|p| p.id == first_seg_pid)
            .unwrap();
        env.state
            .store
            .probe_result(
                &offline_printer.id,
                &offline_printer.config.target_fingerprint(),
                "offline",
                Some(epson_cap("LW-Z5000", 5, 0)),
                Some("离线".into()),
            )
            .unwrap();
        env.state.store.schedule_dynamic_batches().unwrap();

        let (summary, _) = env.state.store.batch_detail(&batch_id).unwrap().unwrap();
        assert_eq!(
            summary.unassigned_pages, 0,
            "[{tag}] returned segment must be reassigned cleanly to surviving equivalent agent"
        );

        let sheets = collect_effective_batch_wire_sheets(&env, &[&ag1, &ag2, &ag3], &batch_id);
        assert_eq!(
            sheets.len(),
            usize::from(copies),
            "[{tag}] must have exact total pages"
        );

        let prev_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
        let prev_cut_unc: Vec<bool> =
            serde_json::from_value(prev["cut_after_uncertain"].clone()).unwrap();
        let prev_precut: Vec<bool> =
            serde_json::from_value(prev["pre_print_cut_before"].clone()).unwrap();
        let prev_precut_unc: Vec<bool> =
            serde_json::from_value(prev["pre_print_cut_uncertain"].clone()).unwrap();
        let prev_total_mm = prev["total_length_mm"].as_f64().unwrap();

        let mut actual_total_mm = 0.0_f64;
        for (idx, (page_num, _, sheet)) in sheets.iter().enumerate() {
            assert_eq!(*page_num, idx + 1, "[{tag}] page ordering mismatch");
            assert_eq!(
                sheet.left_heavy,
                Some(true),
                "[{tag}] page {} directional pixels corrupted",
                idx + 1
            );
            if !prev_cut_unc[idx] {
                assert_eq!(
                    sheet.cut_after,
                    prev_cuts[idx],
                    "[{tag}] page {} cut_after={} broke confirmed definite cut_after={}",
                    idx + 1,
                    sheet.cut_after,
                    prev_cuts[idx]
                );
            }
            if !prev_precut_unc[idx] {
                assert_eq!(
                    sheet.pre_print_cut_before,
                    prev_precut[idx],
                    "[{tag}] page {} pre_print_cut_before={} broke confirmed definite {}",
                    idx + 1,
                    sheet.pre_print_cut_before,
                    prev_precut[idx]
                );
            }
            actual_total_mm += sheet.feed_length_mm;
        }
        assert!(
            actual_total_mm <= prev_total_mm + 0.01,
            "[{tag}] actual wire feed length {actual_total_mm:.2} mm exceeded preview upper bound {prev_total_mm:.2} mm!"
        );
        // For the exact 11,750-dot 69-copy review example, verify exact 68,658.74 mm match!
        if tag == "69-precut-off-11750" {
            assert!(
                (prev_total_mm - 68_658.74).abs() < 0.05,
                "unexpected preview total_length_mm={prev_total_mm:.2}"
            );
            assert!(
                (actual_total_mm - 68_658.74).abs() < 0.05,
                "actual wire total_length_mm={actual_total_mm:.2} must equal 68,658.74 mm (no extra 5.08 mm pad!)"
            );
        }
    }
}

/// Blocker 5 Option (a) manual-recovery fallback + uncut mid-chunk protection:
/// When a LAN `after_job` segment (37 pages > 10 MB agent limit) returns and the only surviving
/// device is a 10 MB agent, auto-reassignment MUST NOT split it into 23+14 (which would inject
/// an unconfirmed cut and extra pad). Instead it marks the segment `failed` with a concise message
/// for the recovery page. Likewise, a mid-chunk failure inside an `after_job` segment MUST NOT
/// auto-shrink and split the uncut group.
#[tokio::test]
async fn blocker5_unsplittable_segment_falls_back_to_recovery_and_mid_chunk_never_splits_uncut_group()
 {
    let env = TestEnv::new();
    let p_lan = add_epson(
        &env,
        "Z5000-LAN",
        "LW-Z5000",
        "tcp://127.0.0.175:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p_ag = add_epson(
        &env,
        "Z5000-Agent",
        "LW-Z5000",
        "agent://ag-solo/usb/1",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;

    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page_b64 = asymmetric_left_png_b64(11_750, h, 0);
    let settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "after_job",
        "pre_print_cut": false,
    });

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_lan.id,
                "candidate_printer_ids": [p_ag.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page_b64],
                "copies": 60,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "preview failed: {prev}");
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_lan.id,
                "name": "R4 OptionA Recovery Fallback",
                "pages_base64": [page_b64],
                "copies": 60,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r4-blocker5-option-a-recovery",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(
        jobs.len(),
        2,
        "expected 2 initial chunks (LAN + Agent): {created}"
    );
    let lan_job = jobs
        .iter()
        .find(|j| j["printer_id"].as_str() == Some(p_lan.id.as_str()))
        .expect("LAN chunk");
    let ag_job_id = jobs
        .iter()
        .find(|j| j["printer_id"].as_str() == Some(p_ag.id.as_str()))
        .expect("Agent chunk")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let lan_pages = lan_job["native"]["output_pages"].as_u64().unwrap();
    assert!(
        lan_pages > 23,
        "LAN chunk should exceed 10 MB agent limit: {lan_job}"
    );

    // Take LAN offline -> its >10 MB `after_job` chunk cannot fit whole on p_ag and cannot be
    // split without changing confirmed cuts -> must become a failed job for manual recovery.
    env.state
        .store
        .probe_result(
            &p_lan.id,
            &p_lan.config.target_fingerprint(),
            "offline",
            Some(epson_cap("LW-Z5000", 5, 0)),
            Some("离线".into()),
        )
        .unwrap();
    env.state.store.schedule_dynamic_batches().unwrap();

    let (summary, all_jobs) = env.state.store.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(summary.unassigned_pages, 0, "{summary:?}");
    let queued_on_ag: Vec<_> = all_jobs
        .iter()
        .filter(|j| j.status == "queued" && j.printer_id == p_ag.id)
        .collect();
    assert_eq!(
        queued_on_ag.len(),
        1,
        "agent must NOT receive an unauthorized split of LAN's after_job chunk: {all_jobs:?}"
    );
    let failed_recovery_job = all_jobs
        .iter()
        .find(|j| {
            j.status == "failed"
                && j.native
                    .as_ref()
                    .and_then(|n| n.batch.as_ref())
                    .is_some_and(|b| b.page_end - b.page_start + 1 == lan_pages as usize)
        })
        .expect("unreassignable segment must be recorded as a failed job for manual recovery");
    let detail = failed_recovery_job.detail.as_deref().unwrap_or("");
    assert_eq!(detail, "自动改派与确认不符，请手动处理");
    assert!(detail.chars().count() <= 15);
    let (rst, rec) = env
        .call(
            Method::GET,
            &format!("/api/jobs/{}/recovery", failed_recovery_job.id),
            None,
        )
        .await;
    assert_eq!(rst, StatusCode::OK, "recovery endpoint must work: {rec}");

    // Mid-chunk failure inside p_ag's `after_job` chunk (5 pages transmitted of 23):
    // must NOT auto-shrink across uncut interior!
    env.state
        .store
        .transition(
            &ag_job_id,
            &["queued"],
            "sending",
            None,
            "开始",
            "job.sending",
        )
        .unwrap();
    env.state
        .store
        .transition_with_outcome(
            &ag_job_id,
            &["sending"],
            "needs_review",
            Some(5),
            "传输中断",
            "job.needs_review",
            Some(5),
            Some(5),
        )
        .unwrap();
    let ag_after = env.state.store.job(&ag_job_id).unwrap().unwrap();
    assert_eq!(
        ag_after.native.as_ref().unwrap().output_pages,
        60 - lan_pages as usize,
        "after_job chunk must NOT be auto-shrunk across an uncut boundary"
    );
    let (final_sum, _) = env.state.store.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(final_sum.unassigned_pages, 0);
}
