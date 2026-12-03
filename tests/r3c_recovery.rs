//! Integration tests for r3c Blocker 4 (high-copy multi-chunk recovery without skipping pages)
//! and Should-Fix Row 1 (`GET /api/jobs/{id}/recovery?resume_from_page=N`).
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{native_payload, protocol::epson};
use r3b_scheduling_helpers::{add_epson, b64_luma, encode_queued_epson};
use serde_json::json;
use unsupported_options_fixtures::{TestEnv, epson_cap};

/// Reads back a queued Epson continuation job's actual encoded page widths and cut flags.
fn decode_epson_job_sequence(
    env: &TestEnv,
    printer: &label_printer_platform::model::Printer,
    job_id: &str,
) -> (Vec<u32>, Vec<bool>) {
    let enc = encode_queued_epson(env, printer, job_id);
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let raw = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let pages = native_payload::unpack(&raw).unwrap();
    let widths: Vec<u32> = pages
        .iter()
        .map(|png| image::load_from_memory(png).unwrap().width())
        .collect();
    let order = label_printer_platform::print_settings::output_order(
        pages.len(),
        job.copies as u16,
        &native.settings,
    )
    .unwrap();
    let seq_widths: Vec<u32> = order.into_iter().map(|i| widths[i]).collect();
    assert_eq!(seq_widths.len(), enc.cut_after.len());
    (seq_widths, enc.cut_after)
}

fn expected_every_n_cuts_from(total_orig: usize, resume_from: usize, n: usize) -> Vec<bool> {
    (resume_from..=total_orig)
        .map(|global_page| global_page == total_orig || global_page % n == 0)
        .collect()
}

/// Blocker 4A: Pool 2-page collated 202 copies (first segment = 202 pages), confirmed 1 page ->
/// recovering from page 2 MUST succeed (201) via cut-aligned multi-chunk continuation, zero
/// skipped pages, identical EveryN=3 cut phase, idempotent replay, and consistent batch progress.
#[tokio::test]
async fn blocker4_pool_collated_202_copies_mid_set_recovery_preserves_every_page_and_cut_phase() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-R4A-1",
        "LW-Z5000",
        "tcp://127.0.0.211:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-R4A-2",
        "LW-Z5000",
        "tcp://127.0.0.212:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page_a = b64_luma(211, h, 0, 0);
    let page_b = b64_luma(222, h, 0, 0);
    let settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "every_n",
        "cut_every_n": 3,
        "collate": true,
        "reverse_order": false,
        "pre_print_cut": true,
    });

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&page_a, &page_b],
                "copies": 202,
                "settings": settings,
                "split": true,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "{prev}");

    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker4 Pool Collated 202",
                "pages_base64": [&page_a, &page_b],
                "copies": 202,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "split": true,
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r3c-b4-pool-collated-202",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "{created}");
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2, "expected 2 split segments: {created}");
    let seg0_id = jobs[0]["id"].as_str().unwrap().to_owned();
    let seg0_pages = jobs[0]["native"]["output_pages"].as_u64().unwrap() as usize;
    // Dynamic collated pool aligns granule = lcm(2 pages, EveryN=3) = 6 -> 34 * 6 = 204 pages.
    assert_eq!(
        seg0_pages, 204,
        "expected 6-page granule aligned seg0=204: {created}"
    );

    // Mark seg0 as interrupted after printing 1 page.
    env.state
        .store
        .transition(
            &seg0_id,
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
            &seg0_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "job.uncertain",
            Some(1),
            None,
        )
        .unwrap();

    // Recovery options must show original printer retryable (and peer eligible once its job finishes).
    let (ost, opts) = env
        .call(Method::GET, &format!("/api/jobs/{seg0_id}/recovery"), None)
        .await;
    assert_eq!(ost, StatusCode::OK, "{opts}");
    assert_eq!(
        opts["original_printer"]["can_retry"], true,
        "high-copy mid-set remainder must be retryable without skipping page 2: {opts}"
    );
    assert_eq!(opts["default_resume_page"], 2);
    assert_eq!(opts["evaluated_resume_page"], 2);

    // Recover from page 2 (remaining 200 pages starting mid-set: `[B, A, B, ..., A]`).
    let recover_body = json!({
        "action": "retry",
        "resume_from_page": 2,
        "confirmed_pages": 1,
        "idempotency_key": "r3c-b4-pool-retry-p2",
    });
    let (rst, outcome) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{seg0_id}/recover"),
            Some(recover_body.clone()),
        )
        .await;
    assert_eq!(rst, StatusCode::CREATED, "{outcome}");
    let cont_jobs = outcome["continuation_jobs"].as_array().unwrap();
    assert!(
        cont_jobs.len() >= 2,
        "expected multi-chunk continuation, got: {outcome}"
    );
    assert_eq!(
        outcome["continuation_job"]["id"], cont_jobs[0]["id"],
        "continuation_job must remain chunk 0 for backward compatibility"
    );
    let rec_ids = outcome["original_job"]["native"]["recovery"]["continuation_job_ids"]
        .as_array()
        .unwrap();
    assert_eq!(rec_ids.len(), cont_jobs.len());

    // Re-encode every continuation chunk in queue order and verify zero skipped pages & exact cuts.
    let seg0_printer = if jobs[0]["printer_id"] == p1.id {
        &p1
    } else {
        &p2
    };
    let mut actual_widths = Vec::new();
    let mut actual_cuts = Vec::new();
    let mut expected_page_start = 2usize;
    for cj in cont_jobs {
        let cid = cj["id"].as_str().unwrap();
        let batch_seg = &cj["native"]["batch"];
        let ps = batch_seg["page_start"].as_u64().unwrap() as usize;
        let pe = batch_seg["page_end"].as_u64().unwrap() as usize;
        assert_eq!(
            ps, expected_page_start,
            "contiguous non-overlapping batch range"
        );
        expected_page_start = pe + 1;
        let (ws, cs) = decode_epson_job_sequence(&env, seg0_printer, cid);
        assert_eq!(ws.len(), pe - ps + 1);
        actual_widths.extend(ws);
        actual_cuts.extend(cs);
    }
    assert_eq!(expected_page_start - 1, seg0_pages);
    let expected_widths: Vec<u32> = (1..seg0_pages)
        .map(|i| if i % 2 == 0 { 211 } else { 222 })
        .collect();
    assert_eq!(actual_widths, expected_widths);
    assert_eq!(
        actual_cuts,
        expected_every_n_cuts_from(seg0_pages, 2, 3),
        "EveryN=3 cut phase must match the unsplit stream on every page"
    );

    // Idempotent replay must return 200 OK with the exact same continuation chunks.
    let (rep_st, replay) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{seg0_id}/recover"),
            Some(recover_body),
        )
        .await;
    assert_eq!(rep_st, StatusCode::OK, "{replay}");
    assert_eq!(replay["created"], false);
    assert_eq!(
        replay["continuation_jobs"].as_array().unwrap().len(),
        cont_jobs.len()
    );

    // Exact Blocker 4 example: 2 pages collated 202 copies with EachLabel -> first segment = 202
    // pages, confirmed 1 -> resume from page 2 (201 pages = `[222]` + `[211, 222]*100`).
    let env2 = TestEnv::new();
    let e1 = add_epson(
        &env2,
        "Z5000-R4E-1",
        "LW-Z5000",
        "tcp://127.0.0.216:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let e2 = add_epson(
        &env2,
        "Z5000-R4E-2",
        "LW-Z5000",
        "tcp://127.0.0.217:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let each_settings = json!({
        "mode": "fast", "density": 0, "cut_mode": "each_label",
        "collate": true, "reverse_order": false, "pre_print_cut": true,
    });
    let (epst, eprev) = env2
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": e1.id,
                "candidate_printer_ids": [e1.id, e2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&page_a, &page_b],
                "copies": 202,
                "settings": each_settings,
            })),
        )
        .await;
    assert_eq!(epst, StatusCode::OK, "{eprev}");
    let (ejst, ecreated) = env2
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": e1.id,
                "name": "Blocker4 Exact 202 EachLabel",
                "pages_base64": [&page_a, &page_b],
                "copies": 202,
                "settings": eprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": eprev["scheduling"]["targets"],
                "media_signature": eprev["media_signature"],
                "target_fingerprint": eprev["target_fingerprint"],
                "plan_fingerprint": eprev["plan_fingerprint"],
                "idempotency_key": "r3c-b4-exact-202-each",
            })),
        )
        .await;
    assert_eq!(ejst, StatusCode::CREATED, "{ecreated}");
    let ejobs = ecreated["jobs"].as_array().unwrap();
    assert_eq!(ejobs.len(), 2);
    let eseg0_id = ejobs[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(ejobs[0]["native"]["output_pages"], 202);
    env2.state
        .store
        .transition(
            &eseg0_id,
            &["queued"],
            "sending",
            None,
            "开始",
            "job.sending",
        )
        .unwrap();
    env2.state
        .store
        .transition_with_outcome(
            &eseg0_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "job.uncertain",
            Some(1),
            None,
        )
        .unwrap();
    let (erst, eout) = env2
        .call(
            Method::POST,
            &format!("/api/jobs/{eseg0_id}/recover"),
            Some(json!({
                "action": "retry",
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "r3c-b4-exact-202-retry-p2",
            })),
        )
        .await;
    assert_eq!(erst, StatusCode::CREATED, "{eout}");
    let echunks = eout["continuation_jobs"].as_array().unwrap();
    assert_eq!(
        echunks.len(),
        2,
        "expected [B] (1 page) + [A,B]*100 (200 pages): {eout}"
    );
    assert_eq!(echunks[0]["native"]["output_pages"], 1);
    assert_eq!(echunks[1]["native"]["output_pages"], 200);
    let e_printer = if ejobs[0]["printer_id"] == e1.id {
        &e1
    } else {
        &e2
    };
    let mut e_widths = Vec::new();
    for cj in echunks {
        let (ws, cs) = decode_epson_job_sequence(&env2, e_printer, cj["id"].as_str().unwrap());
        assert!(cs.iter().all(|&c| c));
        e_widths.extend(ws);
    }
    let expected_201: Vec<u32> = (1..202)
        .map(|i| if i % 2 == 0 { 211 } else { 222 })
        .collect();
    assert_eq!(e_widths, expected_201);
}

/// Blocker 4B: Fixed single printer, 2 pages uncollated × 202 copies (404 pages), confirmed 1 ->
/// recovering from page 2 (remaining 403 pages `[A×201, B×202]`) MUST succeed (201) and preserve
/// exact page order and EveryN=3 cut phase; also covers pool `switch_printer` with `reverse_order`.
#[tokio::test]
async fn blocker4_fixed_uncollated_202_and_pool_switch_reverse_collated_recover_cleanly() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-R4B-1",
        "LW-Z5000",
        "tcp://127.0.0.213:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-R4B-2",
        "LW-Z5000",
        "tcp://127.0.0.214:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page_a = b64_luma(211, h, 0, 0);
    let page_b = b64_luma(222, h, 0, 0);

    // Part 1: Fixed single printer, 2 pages uncollated 202 copies, EveryN=3.
    let uncollated_settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "every_n",
        "cut_every_n": 3,
        "collate": false,
        "reverse_order": false,
        "pre_print_cut": true,
    });
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [&page_a, &page_b],
                "copies": 202,
                "settings": uncollated_settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "{prev}");
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker4 Fixed Uncollated 202",
                "pages_base64": [&page_a, &page_b],
                "copies": 202,
                "settings": prev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r3c-b4-fixed-uncollated-202",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "{created}");
    let fixed_id = created["job"]["id"].as_str().unwrap().to_owned();
    env.state
        .store
        .transition(
            &fixed_id,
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
            &fixed_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "job.uncertain",
            Some(1),
            None,
        )
        .unwrap();

    let (rst, outcome) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{fixed_id}/recover"),
            Some(json!({
                "action": "retry",
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "r3c-b4-fixed-uncollated-retry",
            })),
        )
        .await;
    assert_eq!(rst, StatusCode::CREATED, "{outcome}");
    let cont_jobs = outcome["continuation_jobs"].as_array().unwrap();
    assert!(cont_jobs.len() >= 2, "{outcome}");

    let mut actual_widths = Vec::new();
    let mut actual_cuts = Vec::new();
    for cj in cont_jobs {
        let (ws, cs) = decode_epson_job_sequence(&env, &p1, cj["id"].as_str().unwrap());
        actual_widths.extend(ws);
        actual_cuts.extend(cs);
    }
    let mut expected_widths = vec![211u32; 201];
    expected_widths.extend(std::iter::repeat_n(222u32, 202));
    assert_eq!(actual_widths, expected_widths);
    assert_eq!(actual_cuts, expected_every_n_cuts_from(404, 2, 3));

    // Part 2: Fixed job with collated + reverse_order (`[B, A] * 101 = 202 pages`), confirmed 1 ->
    // switch_printer to p2 from page 2 (`[A, B, A, ..., B, A]` = 201 pages, EachLabel).
    // Clear p1's queued chunks first isn't needed for p2 since p2 has 0 unsettled jobs.
    let rev_collated = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "each_label",
        "collate": true,
        "reverse_order": true,
        "pre_print_cut": true,
    });
    let (pst2, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": [&page_a, &page_b],
                "copies": 101,
                "settings": rev_collated,
            })),
        )
        .await;
    assert_eq!(pst2, StatusCode::OK, "{prev2}");
    let (jst2, created2) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker4 Reverse Collated Switch",
                "pages_base64": [&page_a, &page_b],
                "copies": 101,
                "settings": prev2["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": prev2["media_signature"],
                "target_fingerprint": prev2["target_fingerprint"],
                "plan_fingerprint": prev2["plan_fingerprint"],
                "idempotency_key": "r3c-b4-rev-collated-101",
            })),
        )
        .await;
    assert_eq!(jst2, StatusCode::CREATED, "{created2}");
    let rev_id = created2["job"]["id"].as_str().unwrap().to_owned();
    env.state
        .store
        .transition(&rev_id, &["queued"], "sending", None, "开始", "job.sending")
        .unwrap();
    env.state
        .store
        .transition_with_outcome(
            &rev_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "job.uncertain",
            Some(1),
            None,
        )
        .unwrap();

    let (ost2, opts2) = env
        .call(Method::GET, &format!("/api/jobs/{rev_id}/recovery"), None)
        .await;
    assert_eq!(ost2, StatusCode::OK, "{opts2}");
    let p2_cand = opts2["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == p2.id)
        .unwrap();
    assert_eq!(p2_cand["eligible"], true, "{opts2}");

    let (sw_st, sw_out) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{rev_id}/recover"),
            Some(json!({
                "action": "switch_printer",
                "target_printer_id": p2.id,
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "r3c-b4-rev-collated-switch-p2",
            })),
        )
        .await;
    assert_eq!(sw_st, StatusCode::CREATED, "{sw_out}");
    let sw_chunks = sw_out["continuation_jobs"].as_array().unwrap();
    assert_eq!(sw_chunks.len(), 2, "EachLabel [A] + [B, A]*100 -> 2 chunks");

    let mut sw_widths = Vec::new();
    for cj in sw_chunks {
        assert_eq!(cj["printer_id"], p2.id);
        let (ws, cs) = decode_epson_job_sequence(&env, &p2, cj["id"].as_str().unwrap());
        assert!(cs.iter().all(|&c| c));
        sw_widths.extend(ws);
    }
    let mut expected_sw = vec![211u32];
    for _ in 0..100 {
        expected_sw.push(222);
        expected_sw.push(211);
    }
    assert_eq!(sw_widths, expected_sw);
}

/// Should-Fix Row 1: `GET /api/jobs/{id}/recovery?resume_from_page=N` re-evaluates candidate
/// eligibility for the operator's requested start page (500-page LAN job -> agent disabled at
/// default page 2 due to >10 MB remainder, becomes eligible at `resume_from_page=251`).
#[tokio::test]
async fn row1_recovery_options_requeries_candidate_eligibility_for_resume_from_page() {
    let env = TestEnv::new();
    let lan_p = add_epson(
        &env,
        "Z5000-Row1-LAN",
        "LW-Z5000",
        "tcp://127.0.0.215:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let agent_p = add_epson(
        &env,
        "Z5000-Row1-Agent",
        "LW-Z5000",
        "agent://ag_row1/usb/z5000",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page = b64_luma(535, h, 0, 0);
    let settings = json!({
        "mode": "fast", "density": 0, "cut_mode": "every_n",
        "cut_every_n": 2, "pre_print_cut": false
    });

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": lan_p.id,
                "pages_base64": [page],
                "copies": 500,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "{prev}");
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": lan_p.id,
                "name": "Row1 500 LAN",
                "pages_base64": [page],
                "copies": 500,
                "settings": prev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": "r3c-row1-500-lan",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "{created}");
    let job_id = created["job"]["id"].as_str().unwrap().to_owned();
    env.state
        .store
        .transition(&job_id, &["queued"], "sending", None, "开始", "job.sending")
        .unwrap();
    env.state
        .store
        .transition_with_outcome(
            &job_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "job.uncertain",
            Some(1),
            None,
        )
        .unwrap();

    // Default (page 2 -> 499 pages > 10 MB): agent candidate disabled.
    let (st_default, opts_default) = env
        .call(Method::GET, &format!("/api/jobs/{job_id}/recovery"), None)
        .await;
    assert_eq!(st_default, StatusCode::OK, "{opts_default}");
    assert_eq!(opts_default["default_resume_page"], 2);
    assert_eq!(opts_default["evaluated_resume_page"], 2);
    let cand_default = opts_default["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == agent_p.id)
        .unwrap();
    assert_eq!(cand_default["eligible"], false, "{opts_default}");

    // Explicit `resume_from_page=251` (250 pages <= 10 MB): agent candidate becomes eligible!
    let (st_251, opts_251) = env
        .call(
            Method::GET,
            &format!("/api/jobs/{job_id}/recovery?resume_from_page=251"),
            None,
        )
        .await;
    assert_eq!(st_251, StatusCode::OK, "{opts_251}");
    assert_eq!(opts_251["default_resume_page"], 2);
    assert_eq!(opts_251["evaluated_resume_page"], 251);
    let cand_251 = opts_251["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == agent_p.id)
        .unwrap();
    assert_eq!(cand_251["eligible"], true, "{opts_251}");
    assert_eq!(cand_251["reuse_mode"], "same_payload");

    // Invalid bounds return 400 Bad Request.
    for bad in [0usize, 501usize] {
        let (bad_st, _) = env
            .call(
                Method::GET,
                &format!("/api/jobs/{job_id}/recovery?resume_from_page={bad}"),
                None,
            )
            .await;
        assert_eq!(bad_st, StatusCode::BAD_REQUEST, "bad start page {bad}");
    }

    // Verify GET /recovery created 0 extra queued jobs.
    let (lst, list) = env.call(Method::GET, "/api/jobs?status=queued", None).await;
    assert_eq!(lst, StatusCode::OK, "{list}");
    assert_eq!(list["total"], 0);
}
