//! Integration tests for Round 4 Single-Device Package:
//! - Blocker 2: Multi-chunk recovery cut preservation (`AfterJob` on LW-Z5000, `EveryN` on
//!   QL-820NWB / QL-2150NWB / TD-4550DNWB) and unexpressible cut-change confirmation gate.
//! - Blocker 3: Secondary interruption retry of Chunk 1 must be claimed strictly before Chunk 2
//!   via `queue_order` reservation + `job_dependencies`, with idempotent replay and abandon splice.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::Engine;
use image::{GrayImage, Luma, codecs::png::PngEncoder};
use label_printer_platform::{
    model::Printer,
    models,
    native_page_records::{PageRecordEncodeRequest, encode_adapter_records},
    native_payload, print_profiles,
    print_settings::output_order,
    protocol::{epson, page_record::EncodedPageRecord},
};
use r3b_scheduling_helpers::add_epson;
use serde_json::json;
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap, ql_cap, ql2_cap, tdrj_cap};

fn make_distinct_luma_png(w: u32, h: u32, seed: u32) -> String {
    let mut img = GrayImage::from_pixel(w, h, Luma([255u8]));
    let x0 = (seed * 7) % (w.saturating_sub(8).max(1));
    for y in (h / 4)..((h * 3 / 4).max(h / 4 + 2)) {
        for x in x0..(x0 + 6).min(w) {
            img.put_pixel(x, y, Luma([0u8]));
        }
    }
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ExtendedColorType::L8)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(out)
}

fn reencode_job_records(env: &TestEnv, printer: &Printer, job_id: &str) -> Vec<EncodedPageRecord> {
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

async fn submit_fixed_job(
    env: &TestEnv,
    printer: &Printer,
    name: &str,
    pages_b64: &[String],
    copies: u16,
    settings: serde_json::Value,
    idem: &str,
) -> String {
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
    assert_eq!(pst, StatusCode::OK, "preview failed for {name}: {prev}");
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer.id,
                "name": name,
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
    assert_eq!(
        jst,
        StatusCode::CREATED,
        "submit failed for {name}: {created}"
    );
    created["job"]["id"]
        .as_str()
        .or_else(|| created["id"].as_str())
        .unwrap()
        .to_owned()
}

fn interrupt_job(env: &TestEnv, job_id: &str, confirmed_pages: usize) {
    env.state
        .store
        .transition(job_id, &["queued"], "sending", None, "开始", "job.sending")
        .unwrap();
    env.state
        .store
        .transition_with_outcome(
            job_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "job.uncertain",
            Some(confirmed_pages),
            None,
        )
        .unwrap();
}

/// Blocker 2a: LW-Z5000 2 pages × 202 copies, `CutMode::AfterJob`, confirm 1 printed ->
/// BOTH collated and uncollated multi-chunk continuations must cut ONLY at page 404 (no cut at
/// page 2 or page 202, and no unwanted pre-print cut before Chunk 2).
#[tokio::test]
async fn blocker2a_lwz5000_after_job_2x202_collated_and_uncollated_cut_only_at_404() {
    for collate in [true, false] {
        let env = TestEnv::new();
        let printer = add_epson(
            &env,
            "Z5000-B2A",
            "LW-Z5000",
            "tcp://127.0.0.221:9100",
            24,
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
        let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
        let pages = vec![
            make_distinct_luma_png(180, h, 1),
            make_distinct_luma_png(210, h, 2),
        ];
        let job_id = submit_fixed_job(
            &env,
            &printer,
            &format!("B2A AfterJob collate={collate}"),
            &pages,
            202,
            json!({
                "mode": "fast",
                "density": 0,
                "cut_mode": "after_job",
                "collate": collate,
                "reverse_order": false,
                "pre_print_cut": true,
            }),
            &format!("r4-b2a-afterjob-{collate}"),
        )
        .await;

        let orig_records = env
            .state
            .store
            .job_page_records(&job_id)
            .unwrap()
            .expect("original per-page records must be saved");
        assert_eq!(orig_records.len(), 404);
        assert!(orig_records[..403].iter().all(|r| !r.cut_after));
        assert!(orig_records[403].cut_after);

        interrupt_job(&env, &job_id, 1);

        let (ost, opts) = env
            .call(Method::GET, &format!("/api/jobs/{job_id}/recovery"), None)
            .await;
        assert_eq!(ost, StatusCode::OK, "{opts}");
        assert_eq!(opts["original_printer"]["can_retry"], true, "{opts}");
        assert_ne!(
            opts["original_printer"]["requires_cut_confirmation"],
            json!(true),
            "AfterJob LW-Z5000 continuation must preserve exact cuts without cut-change prompt: {opts}"
        );

        let (rst, out) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{job_id}/recover"),
                Some(json!({
                    "action": "retry",
                    "resume_from_page": 2,
                    "confirmed_pages": 1,
                    "idempotency_key": format!("r4-b2a-recover-{collate}"),
                })),
            )
            .await;
        assert_eq!(rst, StatusCode::CREATED, "collate={collate}: {out}");
        let chunks = out["continuation_jobs"].as_array().unwrap();
        assert_eq!(
            chunks.len(),
            2,
            "collate={collate}: expected 2 chunks: {out}"
        );

        let mut all_persisted = Vec::new();
        let mut all_reencoded = Vec::new();
        for (idx, cj) in chunks.iter().enumerate() {
            let cid = cj["id"].as_str().unwrap();
            let saved = env
                .state
                .store
                .job_page_records(cid)
                .unwrap()
                .expect("continuation chunk records must be persisted");
            let fresh = reencode_job_records(&env, &printer, cid);
            assert_eq!(saved.len(), fresh.len());
            if idx > 0 {
                assert!(
                    !fresh[0].pre_print_cut_before,
                    "collate={collate}: Chunk {idx} must NOT pre-print cut between uncut AfterJob chunks"
                );
            }
            all_persisted.extend(saved);
            all_reencoded.extend(fresh);
        }

        assert_eq!(all_persisted.len(), 403);
        assert_eq!(all_reencoded.len(), 403);
        for (i, (exp, act)) in orig_records[1..]
            .iter()
            .zip(all_reencoded.iter())
            .enumerate()
        {
            let page_no = i + 2;
            assert_eq!(
                act.pixel_digest, exp.pixel_digest,
                "collate={collate} page {page_no} pixel digest mismatch"
            );
            assert_eq!(
                act.cut_after,
                page_no == 404,
                "collate={collate} page {page_no} cut_after mismatch (only page 404 may cut)"
            );
            assert_eq!(act.cut_after, all_persisted[i].cut_after);
        }
    }
}

/// Blocker 2b: QL-820NWB, QL-2150NWB, TD-4550DNWB — 8 pages `EveryN(3)`, same-device retry from
/// page 2 MUST preserve cuts at 1-based pages 3, 6, 8 via ordered prefix + aligned tail chunks.
#[tokio::test]
async fn blocker2b_ql_ql2_tdrj_every_n_3_8_pages_retry_from_page_2_preserves_cuts_3_6_8() {
    let cases: Vec<(&str, &str, Option<u16>, serde_json::Value)> = vec![
        (
            models::ADAPTER_BROTHER_QL,
            "QL-820NWB",
            Some(62),
            ql_cap("QL-820NWB", "62"),
        ),
        (
            models::ADAPTER_BROTHER_QL2,
            "QL-2150NWB",
            Some(62),
            ql2_cap("QL-2150NWB", "62"),
        ),
        (
            models::ADAPTER_BROTHER_TDRJ,
            "TD-4550DNWB",
            None,
            tdrj_cap("TD-4550DNWB"),
        ),
    ];

    for (adapter, model, width_mm, cap) in cases {
        let env = TestEnv::new();
        let mut cfg = json!({
            "name": format!("{model}-B2B"),
            "manufacturer": "Brother",
            "adapter": adapter,
            "model": model,
            "endpoint": "tcp://127.0.0.222:9100",
            "enabled": true,
        });
        if let Some(w) = width_mm {
            cfg["media_width_mm"] = json!(w);
        }
        let printer = env.add_ready(cfg, cap).await;
        let settings = json!({
            "mode": "standard",
            "cut_mode": "every_n",
            "cut_every_n": 3,
            "cut_at_end": true,
        });
        let parsed_settings: label_printer_platform::print_settings::PrintSettings =
            serde_json::from_value(settings.clone()).unwrap();
        let profile = print_profiles::profile(&printer, &parsed_settings).unwrap();
        let pages: Vec<String> = (1..=8)
            .map(|i| make_distinct_luma_png(360 + i * 4, profile.printable_height_points, i))
            .collect();
        let job_id = submit_fixed_job(
            &env,
            &printer,
            &format!("{model} EveryN 3"),
            &pages,
            1,
            settings,
            &format!("r4-b2b-everyn-{model}"),
        )
        .await;

        let orig_records = env.state.store.job_page_records(&job_id).unwrap().unwrap();
        let orig_cuts: Vec<usize> = orig_records
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.cut_after.then_some(i + 1))
            .collect();
        assert_eq!(orig_cuts, vec![3, 6, 8], "{model} original cuts");

        interrupt_job(&env, &job_id, 1);

        let (rst, out) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{job_id}/recover"),
                Some(json!({
                    "action": "retry",
                    "resume_from_page": 2,
                    "confirmed_pages": 1,
                    "idempotency_key": format!("r4-b2b-recover-{model}"),
                })),
            )
            .await;
        assert_eq!(rst, StatusCode::CREATED, "{model}: {out}");
        let chunks = out["continuation_jobs"].as_array().unwrap();
        assert_eq!(
            chunks.len(),
            2,
            "{model}: expected 2 chunks ([2,3] + [4..8]): {out}"
        );
        assert_eq!(chunks[0]["native"]["output_pages"], 2);
        assert_eq!(chunks[1]["native"]["output_pages"], 5);

        let mut actual_records = Vec::new();
        for cj in chunks {
            let cid = cj["id"].as_str().unwrap();
            actual_records.extend(reencode_job_records(&env, &printer, cid));
        }
        assert_eq!(actual_records.len(), 7, "{model} remaining count");
        let actual_cuts: Vec<usize> = actual_records
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.cut_after.then_some(i + 2))
            .collect();
        assert_eq!(
            actual_cuts,
            vec![3, 6, 8],
            "{model} continuation cuts must remain 3, 6, 8"
        );
        for (i, (exp, act)) in orig_records[1..]
            .iter()
            .zip(actual_records.iter())
            .enumerate()
        {
            assert_eq!(
                act.pixel_digest,
                exp.pixel_digest,
                "{model} page {} pixel digest mismatch",
                i + 2
            );
        }
    }
}

/// Blocker 2c: When switching a failed Brother PT segment (`chain_print: true` -> last page NOT
/// cut) to an Epson LW-Z5000 that cannot suppress the final cut, recovery options MUST report
/// `requires_cut_confirmation: true` with exact `extra_cuts`, POST without
/// `confirm_cut_changes: true` MUST return 409 Conflict with 0 new jobs, and POST with
/// `confirm_cut_changes: true` MUST succeed (201).
#[tokio::test]
async fn blocker2c_unexpressible_cut_change_requires_confirmation_and_409_without_flag() {
    let env = TestEnv::new();
    // 1. Primary Brother PT-P950NW (24mm laminated black-on-white) + Epson LW-Z5000 (24mm)
    let p_pt = env
        .add_ready(
            json!({
                "name": "PT-P950NW-B2C",
                "manufacturer": "Brother",
                "adapter": models::ADAPTER_BROTHER_RASTER,
                "model": "PT-P950NW",
                "endpoint": "tcp://127.0.0.223:9100",
                "media_width_mm": 24,
                "enabled": true,
            }),
            brother_pt_cap(0x70, 24, 0x01),
        )
        .await;
    let mut ep_cap = epson_cap("LW-Z5000", 5, 0);
    ep_cap["tape_color"] = json!(9);
    ep_cap["ribbon_color"] = json!(0);
    ep_cap["raw_fields"]["T8S"] = json!(9);
    ep_cap["raw_fields"]["T8O"] = json!(0);
    let p_ep = add_epson(
        &env,
        "LW-Z5000-B2C",
        "LW-Z5000",
        "tcp://127.0.0.226:9100",
        24,
        ep_cap,
    )
    .await;

    let settings = json!({
        "mode": "standard",
        "cut_mode": "each_label",
        "chain_print": true,
        "margin_mm": 2.0,
        "expected_media_type": 1,
    });
    let pt_parsed: label_printer_platform::print_settings::PrintSettings =
        serde_json::from_value(settings.clone()).unwrap();
    let pt_h = print_profiles::profile(&p_pt, &pt_parsed)
        .unwrap()
        .printable_height_points;
    let ep_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let pt_pages: Vec<String> = (1..=6)
        .map(|i| make_distinct_luma_png(220, pt_h, i))
        .collect();
    let ep_pages: Vec<String> = (1..=6)
        .map(|i| make_distinct_luma_png(200, ep_h, i))
        .collect();

    let ep_settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "each_label",
        "pre_print_cut": true,
    });

    // Preview & submit a static 2-device WidthAndColor split so both PT and Epson variants exist.
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_pt.id,
                "candidate_printer_ids": [p_pt.id, p_ep.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "pages_base64": pt_pages,
                "copies": 1,
                "settings": settings,
                "variants": [{
                    "variant_id": "v-epson",
                    "representative_printer_id": p_ep.id,
                    "settings": ep_settings,
                    "pages_base64": ep_pages,
                }],
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "preview failed: {prev}");
    assert_eq!(
        prev["split_plan"]["split_active"], true,
        "expected split_active=true: scheduling={} split_plan={}",
        prev["scheduling"], prev["split_plan"]
    );
    let ep_effective = prev["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["variant_id"] == "v-epson")
        .expect("epson variant expected")["effective_settings"]
        .clone();

    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_pt.id,
                "name": "B2C PT-to-Epson Cut Diff",
                "pages_base64": pt_pages,
                "copies": 1,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "split": true,
                "candidate_targets": prev["scheduling"]["targets"],
                "variants": [{
                    "variant_id": "v-epson",
                    "representative_printer_id": p_ep.id,
                    "settings": ep_effective,
                    "pages_base64": ep_pages,
                }],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r4-b2c-pt-epson-split",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "submit failed: {created}");
    let jobs = created["jobs"].as_array().expect("expected 2 split jobs");
    let final_seg = jobs
        .iter()
        .max_by_key(|j| j["native"]["batch"]["page_end"].as_u64().unwrap_or(0))
        .unwrap();
    let final_is_pt = final_seg["printer_id"] == p_pt.id;
    let target_job_id = final_seg["id"].as_str().unwrap().to_owned();
    let switch_target_id = if final_is_pt { &p_ep.id } else { &p_pt.id };
    let other_seg_id = jobs
        .iter()
        .find(|j| j["id"].as_str().unwrap() != target_job_id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    env.state
        .store
        .transition(
            &other_seg_id,
            &["queued"],
            "sending",
            None,
            "开始",
            "job.sending",
        )
        .unwrap();
    env.state
        .store
        .transition(
            &other_seg_id,
            &["sending"],
            "completed",
            None,
            "完成",
            "job.completed",
        )
        .unwrap();

    interrupt_job(&env, &target_job_id, 0);

    let (ost, opts) = env
        .call(
            Method::GET,
            &format!("/api/jobs/{target_job_id}/recovery"),
            None,
        )
        .await;
    assert_eq!(ost, StatusCode::OK, "{opts}");
    let cand = opts["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == *switch_target_id)
        .expect("switch candidate must be present");
    assert_eq!(cand["eligible"], true, "{opts}");
    assert_eq!(
        cand["requires_cut_confirmation"], true,
        "cross-vendor chain_print cut difference must surface requires_cut_confirmation: {cand}"
    );
    let cmp = &cand["cut_comparison"];
    assert_eq!(cmp["identical"], false, "{cand}");
    let has_diff = !cmp["extra_cuts"].as_array().unwrap().is_empty()
        || !cmp["missing_cuts"].as_array().unwrap().is_empty();
    assert!(has_diff, "expected extra_cuts or missing_cuts in {cmp}");

    let (_, before_jobs) = env.call(Method::GET, "/api/jobs", None).await;
    let before_count = before_jobs["items"].as_array().unwrap().len();

    // Without confirm_cut_changes -> 409 Conflict and 0 new jobs created
    let (st_no, err_no) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{target_job_id}/recover"),
            Some(json!({
                "action": "switch_printer",
                "target_printer_id": switch_target_id,
                "resume_from_page": 1,
                "confirmed_pages": 0,
                "idempotency_key": "r4-b2c-reject-no-confirm",
            })),
        )
        .await;
    assert_eq!(st_no, StatusCode::CONFLICT, "{err_no}");
    let (_, after_no_jobs) = env.call(Method::GET, "/api/jobs", None).await;
    assert_eq!(
        after_no_jobs["items"].as_array().unwrap().len(),
        before_count
    );

    // With confirm_cut_changes: true -> 201 Created
    let (st_ok, ok_out) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{target_job_id}/recover"),
            Some(json!({
                "action": "switch_printer",
                "target_printer_id": switch_target_id,
                "resume_from_page": 1,
                "confirmed_pages": 0,
                "confirm_cut_changes": true,
                "idempotency_key": "r4-b2c-accept-confirmed",
            })),
        )
        .await;
    assert_eq!(st_ok, StatusCode::CREATED, "{ok_out}");
    assert_eq!(ok_out["continuation_job"]["printer_id"], *switch_target_id);
}

/// Blocker 3: Secondary interruption on Chunk 1 of a 2-chunk `AfterJob` recovery -> retrying
/// Chunk 1 MUST be claimed strictly BEFORE Chunk 2 (`Store::claim_with` & `job_dependencies`),
/// for both collated and uncollated orders, with idempotent replay and abandon-splice safety.
#[tokio::test]
async fn blocker3_secondary_interruption_retry_chunk1_claimed_strictly_before_chunk2() {
    let claim_next = |env: &TestEnv| {
        env.state
            .store
            .claim_with(|_, _| Some(()))
            .unwrap()
            .map(|(job, _, _)| job)
    };
    for (idx, collate) in [true, false].into_iter().enumerate() {
        let env = TestEnv::new();
        let printer = add_epson(
            &env,
            "Z5000-B3",
            "LW-Z5000",
            &format!("tcp://127.0.0.{}:9100", 224 + idx),
            24,
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
        let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
        let pages = vec![
            make_distinct_luma_png(180, h, 3),
            make_distinct_luma_png(210, h, 4),
        ];
        let orig_id = submit_fixed_job(
            &env,
            &printer,
            &format!("B3 Secondary collate={collate}"),
            &pages,
            202,
            json!({
                "mode": "fast", "density": 0, "cut_mode": "after_job",
                "collate": collate, "reverse_order": false, "pre_print_cut": true,
            }),
            &format!("r4-b3-orig-{collate}"),
        )
        .await;
        interrupt_job(&env, &orig_id, 1);

        let (rst1, out1) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{orig_id}/recover"),
                Some(json!({
                    "action": "retry", "resume_from_page": 2, "confirmed_pages": 1,
                    "idempotency_key": format!("r4-b3-rec1-{collate}"),
                })),
            )
            .await;
        assert_eq!(rst1, StatusCode::CREATED, "{out1}");
        let chunks1 = out1["continuation_jobs"].as_array().unwrap();
        assert_eq!(chunks1.len(), 2);
        let chunk1_id = chunks1[0]["id"].as_str().unwrap().to_owned();
        let chunk2_id = chunks1[1]["id"].as_str().unwrap().to_owned();

        assert_eq!(claim_next(&env).unwrap().id, chunk1_id, "Chunk 1 first");
        env.state
            .store
            .transition_with_outcome(
                &chunk1_id,
                &["sending"],
                "needs_review",
                None,
                "二次中断",
                "job.uncertain",
                Some(0),
                None,
            )
            .unwrap();
        assert!(
            claim_next(&env).is_none(),
            "Chunk 2 blocked while Chunk 1 needs_review"
        );

        let idem2 = format!("r4-b3-rec2-{collate}");
        let req2 = json!({
            "action": "retry", "resume_from_page": 1, "confirmed_pages": 0,
            "idempotency_key": idem2,
        });
        let (rst2, out2) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{chunk1_id}/recover"),
                Some(req2.clone()),
            )
            .await;
        assert_eq!(rst2, StatusCode::CREATED, "{out2}");
        let retried_chunk1_id = out2["continuation_job"]["id"].as_str().unwrap().to_owned();

        // Idempotent replay returns 200 OK with exact same job and zero duplicates
        let (rst2_rep, out2_rep) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{chunk1_id}/recover"),
                Some(req2),
            )
            .await;
        assert_eq!(rst2_rep, StatusCode::OK, "{out2_rep}");
        assert_eq!(out2_rep["created"], false);
        assert_eq!(out2_rep["continuation_job"]["id"], retried_chunk1_id);

        assert_eq!(
            claim_next(&env).unwrap().id,
            retried_chunk1_id,
            "collate={collate}: retried Chunk 1 MUST claim strictly before Chunk 2"
        );
        assert!(
            claim_next(&env).is_none(),
            "Chunk 2 blocked while retried Chunk 1 sending"
        );

        if collate {
            env.state
                .store
                .transition(
                    &retried_chunk1_id,
                    &["sending"],
                    "completed",
                    None,
                    "完成",
                    "job.completed",
                )
                .unwrap();
        } else {
            // Also verify abandoning retried Chunk 1 splices out its dependency so Chunk 2 unblocks.
            env.state
                .store
                .transition_with_outcome(
                    &retried_chunk1_id,
                    &["sending"],
                    "needs_review",
                    None,
                    "三次中断",
                    "job.uncertain",
                    Some(0),
                    None,
                )
                .unwrap();
            let (ast, aout) = env
                .call(
                    Method::POST,
                    &format!("/api/jobs/{retried_chunk1_id}/recover"),
                    Some(json!({
                        "action": "abandon", "confirmed_pages": 0,
                        "idempotency_key": "r4-b3-abandon-retried",
                    })),
                )
                .await;
            assert_eq!(ast, StatusCode::OK, "{aout}");
        }
        assert_eq!(
            claim_next(&env).unwrap().id,
            chunk2_id,
            "collate={collate}: Chunk 2 must claim once predecessor finishes or is abandoned"
        );
    }
}
