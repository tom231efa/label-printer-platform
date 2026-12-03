//! Reproduction and acceptance integration tests for r3b-fix-scheduling: Blockers 1–3.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{model::Job, print_profiles, protocol::epson};
use r3b_scheduling_helpers::{
    add_epson, b64_luma, collect_sorted_batch_epson_encodings, cut_positions_1based,
    encode_queued_epson, epson_cap_colored, luma_png_selflam_only_laminate_lead,
};
use serde_json::json;
use unsupported_options_fixtures::{TestEnv, epson_cap};

/// Blocker 1: Collated repeat + resumed short first group (`cut_first_group_n = 1` with
/// `cut_every_n = 3`, 2 source pages, 6 collated copies = 12 labels, `pre_print_cut = false`).
/// Preview cuts & pads MUST match re-encoded enqueued sub-jobs label-for-label.
/// Also checks aligned short group (`unit=2, N=4, first=2`), unsplittable short group
/// (`unit=2, N=4, first=1` -> single device), and `N` not dividing set length (`unit=3, N=2`).
#[tokio::test]
async fn blocker1_collated_short_first_group_preview_matches_enqueued_cuts_and_pads() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-B1A",
        "LW-Z5000",
        "tcp://127.0.0.111:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-B1B",
        "LW-Z5000",
        "tcp://127.0.0.112:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page_a = b64_luma(200, h, 0, 0);
    let page_b = b64_luma(240, h, 0, 0);
    let page_c = b64_luma(280, h, 0, 0);

    // Case 1A: Recheck report Blocker 1 exact scenario: 2 pages, collated x 6, every 3, first=1.
    let settings = json!({
        "mode": "fast", "density": 0, "cut_mode": "every_n",
        "cut_every_n": 3, "cut_first_group_n": 1,
        "collate": true, "pre_print_cut": false
    });
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page_a, page_b],
                "copies": 6,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "preview failed: {prev}");
    let prev_cuts: Vec<bool> = prev["cut_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_bool().unwrap())
        .collect();
    let prev_pads: Vec<u32> = prev["leading_pad_dots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert_eq!(cut_positions_1based(&prev_cuts), vec![1, 4, 7, 10, 12]);
    assert_eq!(
        prev_pads,
        vec![60, 60, 0, 0, 60, 0, 0, 60, 0, 0, 60, 0],
        "preview pads must include positions 2 and 5: {prev}"
    );

    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Collated Short First",
                "pages_base64": [page_a, page_b],
                "copies": 6,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "r3b-b1-collated-short-1",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {created}");
    let jobs = created["jobs"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![created["job"].clone()]);
    assert!(jobs.len() >= 2, "expected valid split at page 4: {created}");
    let (enc_cuts, enc_pads, _) = collect_sorted_batch_epson_encodings(&env, &[&p1, &p2], &jobs);
    assert_eq!(
        cut_positions_1based(&enc_cuts),
        vec![1, 4, 7, 10, 12],
        "enqueued sub-jobs must cut at 1,4,7,10,12, not 1,4,6,9,12"
    );
    assert_eq!(
        enc_pads, prev_pads,
        "enqueued pads must match preview label-for-label"
    );

    // Case 1B: Unsplittable short group (unit=2, every_n=4, first=1 -> no even boundary hits 1 mod 4).
    let unsplittable = json!({
        "mode": "fast", "density": 0, "cut_mode": "every_n",
        "cut_every_n": 4, "cut_first_group_n": 1,
        "collate": true, "pre_print_cut": false
    });
    let (upst, uprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page_a, page_b],
                "copies": 5,
                "settings": unsplittable,
            })),
        )
        .await;
    assert_eq!(upst, StatusCode::OK, "{uprev}");
    assert_eq!(uprev["auto_distribute"], json!(false), "{uprev}");
    let (ujst, ucreated) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Unsplittable",
                "pages_base64": [page_a, page_b],
                "copies": 5,
                "settings": uprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": uprev["scheduling"]["targets"],
                "media_signature": uprev["media_signature"],
                "target_fingerprint": uprev["target_fingerprint"],
                "idempotency_key": "r3b-b1-unsplittable-1",
            })),
        )
        .await;
    assert_eq!(ujst, StatusCode::CREATED, "{ucreated}");
    assert!(ucreated.get("batch").is_none() || ucreated["batch"].is_null());
    let ujob = ucreated["job"].clone();
    let (uenc_cuts, uenc_pads, _) =
        collect_sorted_batch_epson_encodings(&env, &[&p1, &p2], &[ujob]);
    let uprev_cuts: Vec<bool> = uprev["cut_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_bool().unwrap())
        .collect();
    let uprev_pads: Vec<u32> = uprev["leading_pad_dots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert_eq!(uenc_cuts, uprev_cuts);
    assert_eq!(uenc_pads, uprev_pads);

    // Case 1C: Aligned short group (unit=2, every_n=4, first=2 -> splits at 2, 6, ...).
    let aligned_short = json!({
        "mode": "fast", "density": 0, "cut_mode": "every_n",
        "cut_every_n": 4, "cut_first_group_n": 2,
        "collate": true, "pre_print_cut": false
    });
    let (apst, aprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page_a, page_b],
                "copies": 5,
                "settings": aligned_short,
            })),
        )
        .await;
    assert_eq!(apst, StatusCode::OK, "{aprev}");
    let (ajst, acreated) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Aligned Short",
                "pages_base64": [page_a, page_b],
                "copies": 5,
                "settings": aprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": aprev["scheduling"]["targets"],
                "media_signature": aprev["media_signature"],
                "target_fingerprint": aprev["target_fingerprint"],
                "idempotency_key": "r3b-b1-aligned-short-1",
            })),
        )
        .await;
    assert_eq!(ajst, StatusCode::CREATED, "{acreated}");
    let ajobs = acreated["jobs"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![acreated["job"].clone()]);
    let (aenc_cuts, aenc_pads, _) = collect_sorted_batch_epson_encodings(&env, &[&p1, &p2], &ajobs);
    assert_eq!(cut_positions_1based(&aenc_cuts), vec![2, 6, 10]);
    let aprev_pads: Vec<u32> = aprev["leading_pad_dots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert_eq!(aenc_pads, aprev_pads);

    // Case 1D: Every N where N does not divide set length (unit=3, every_n=2, copies=4 -> total 12).
    let non_div = json!({
        "mode": "fast", "density": 0, "cut_mode": "every_n",
        "cut_every_n": 2, "collate": true, "pre_print_cut": false
    });
    let (npst, nprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page_a, page_b, page_c],
                "copies": 4,
                "settings": non_div,
            })),
        )
        .await;
    assert_eq!(npst, StatusCode::OK, "{nprev}");
    let (njst, ncreated) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 NonDiv N",
                "pages_base64": [page_a, page_b, page_c],
                "copies": 4,
                "settings": nprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": nprev["scheduling"]["targets"],
                "media_signature": nprev["media_signature"],
                "target_fingerprint": nprev["target_fingerprint"],
                "idempotency_key": "r3b-b1-nondiv-1",
            })),
        )
        .await;
    assert_eq!(njst, StatusCode::CREATED, "{ncreated}");
    let njobs = ncreated["jobs"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![ncreated["job"].clone()]);
    let (nenc_cuts, nenc_pads, _) = collect_sorted_batch_epson_encodings(&env, &[&p1, &p2], &njobs);
    assert_eq!(cut_positions_1based(&nenc_cuts), vec![2, 4, 6, 8, 10, 12]);
    let nprev_pads: Vec<u32> = nprev["leading_pad_dots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert_eq!(nenc_pads, nprev_pads);
}

/// Blocker 2: Two devices where one already has 2 queued labels; submit 2 distinct source pages
/// uncollated 201 copies (402 total). Must NOT create any immediately failed job; after artificially
/// failing a segment at runtime, recovery MUST succeed. Empty-payload failed job MUST report
/// `can_retry = false`.
#[tokio::test]
async fn blocker2_large_uncollated_copies_create_no_failed_jobs_and_runtime_failure_is_recoverable()
{
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-B2A",
        "LW-Z5000",
        "tcp://127.0.0.121:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-B2B",
        "LW-Z5000",
        "tcp://127.0.0.122:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page_a = b64_luma(200, h, 0, 0);
    let page_b = b64_luma(240, h, 10, 0);

    // Seed 2 queued labels on p2.
    let (bpst, bprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p2.id,
                "pages_base64": [page_a],
                "copies": 2,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label"},
            })),
        )
        .await;
    assert_eq!(bpst, StatusCode::OK, "{bprev}");
    let (bjst, bjob) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p2.id,
                "name": "Seed 2 Queued",
                "pages_base64": [page_a],
                "copies": 2,
                "settings": bprev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": bprev["media_signature"],
                "target_fingerprint": bprev["target_fingerprint"],
                "idempotency_key": "r3b-b2-seed-p2-1",
            })),
        )
        .await;
    assert_eq!(bjst, StatusCode::CREATED, "{bjob}");

    // Submit 2 distinct pages uncollated 201 copies.
    let settings = json!({
        "mode": "fast", "density": 0, "cut_mode": "each_label",
        "collate": false, "pre_print_cut": true
    });
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page_a, page_b],
                "copies": 201,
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
                "printer_id": p1.id,
                "name": "Blocker2 201 Uncollated",
                "pages_base64": [page_a, page_b],
                "copies": 201,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "r3b-b2-uncollated-201",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "{created}");
    let jobs = created["jobs"].as_array().unwrap();
    assert!(!jobs.is_empty(), "expected queued segments: {created}");
    for j in jobs {
        assert_eq!(
            j["status"], "queued",
            "no immediately failed segment allowed at batch accept: {created}"
        );
        assert!(j["native"]["source_pages"].as_u64().unwrap() >= 1);
        assert!(j["payload_bytes"].as_u64().unwrap() > 0);
    }

    // Artificially fail first segment during runtime (after 1 page transmitted) -> recovery works.
    let seg0_id = jobs[0]["id"].as_str().unwrap().to_owned();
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
            "传输中断",
            "job.uncertain",
            Some(1),
            None,
        )
        .unwrap();
    let (rst, rec_opts) = env
        .call(Method::GET, &format!("/api/jobs/{seg0_id}/recovery"), None)
        .await;
    assert_eq!(rst, StatusCode::OK, "{rec_opts}");
    assert_eq!(
        rec_opts["original_printer"]["can_retry"], true,
        "{rec_opts}"
    );
    let (exec_st, exec_body) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{seg0_id}/recover"),
            Some(json!({
                "action": "retry",
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "r3b-b2-retry-seg0-1",
            })),
        )
        .await;
    assert_eq!(
        exec_st,
        StatusCode::CREATED,
        "recovery retry failed: {exec_body}"
    );

    // Empty-payload failed job in DB MUST NOT report can_retry=true or eligible same_payload.
    let empty_id = "r3b-b2-empty-payload-job";
    let mut empty_job: Job = serde_json::from_value(jobs[0].clone()).unwrap();
    empty_job.id = empty_id.into();
    empty_job.status = "failed".into();
    empty_job.batch_id = None;
    empty_job.payload_bytes = 0;
    empty_job.native.as_mut().unwrap().source_pages = 0;
    empty_job.native.as_mut().unwrap().batch = None;
    let conn = rusqlite::Connection::open(&env.db_path).unwrap();
    conn.execute(
        "INSERT INTO jobs(id,printer_id,status,created_at,updated_at,data,payload,idem,fingerprint,priority,queue_order,batch_id) \
         VALUES(?1,?2,'failed',1,1,?3,X'','idem-empty-b2','fp-empty-b2',50,999,NULL)",
        rusqlite::params![
            empty_job.id,
            empty_job.printer_id,
            serde_json::to_string(&empty_job).unwrap()
        ],
    )
    .unwrap();
    let (est, eopts) = env
        .call(Method::GET, &format!("/api/jobs/{empty_id}/recovery"), None)
        .await;
    assert_eq!(est, StatusCode::OK, "{eopts}");
    assert_eq!(
        eopts["original_printer"]["can_retry"], false,
        "empty-payload failed job must not be retryable: {eopts}"
    );
    assert!(
        eopts["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["eligible"] != true),
        "empty-payload job must have no eligible switch candidate: {eopts}"
    );
}

/// Blocker 3: After preview succeeds on self-lam LW-Z5000, queue load changes so standard-tape
/// LW-Z5000 has lower load (where 11,811 + 60 pad overflows max_length). Re-preview and submitting
/// the frozen request MUST reach the exact same conclusion, and an enqueued job MUST encode cleanly.
#[tokio::test]
async fn blocker3_queue_load_shift_after_preview_matches_repreview_and_never_enqueues_overlong() {
    let env = TestEnv::new();
    let p_lam = add_epson(
        &env,
        "Z5000-Lam",
        "LW-Z5000",
        "tcp://127.0.0.131:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 16),
    )
    .await;
    let p_std = add_epson(
        &env,
        "Z5000-Std",
        "LW-Z5000",
        "tcp://127.0.0.132:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let max_lam_png = STANDARD.encode(luma_png_selflam_only_laminate_lead(11_811, h));
    let small_png = b64_luma(200, h, 0, 0);

    let off_settings = json!({
        "mode": "fast", "density": 0, "cut_mode": "each_label", "pre_print_cut": false
    });
    let (p1_st, prev1) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_lam.id,
                "candidate_printer_ids": [p_lam.id, p_std.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [max_lam_png],
                "copies": 1,
                "settings": off_settings,
            })),
        )
        .await;
    assert_eq!(p1_st, StatusCode::OK, "{prev1}");
    assert_eq!(prev1["scheduling"]["selected_printer_id"], p_lam.id);

    // Queue a job on p_lam so p_std has lower queue load.
    let (spst, sprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_lam.id,
                "pages_base64": [small_png],
                "copies": 2,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label"},
            })),
        )
        .await;
    assert_eq!(spst, StatusCode::OK);
    let (sjst, _) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_lam.id,
                "name": "Load Lam",
                "pages_base64": [small_png],
                "copies": 2,
                "settings": sprev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": sprev["media_signature"],
                "target_fingerprint": sprev["target_fingerprint"],
                "idempotency_key": "r3b-b3-load-lam-1",
            })),
        )
        .await;
    assert_eq!(sjst, StatusCode::CREATED);

    // Re-preview after load shift + submit with BOTH frozen targets.
    let (p2_st, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_lam.id,
                "candidate_printer_ids": [p_lam.id, p_std.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [max_lam_png],
                "copies": 1,
                "settings": off_settings,
            })),
        )
        .await;
    let both_targets = json!([
        {
            "printer_id": p_lam.id,
            "target_fingerprint": p_lam.config.target_fingerprint(),
            "media_signature": print_profiles::media_signature(&p_lam).unwrap().unwrap(),
        },
        {
            "printer_id": p_std.id,
            "target_fingerprint": p_std.config.target_fingerprint(),
            "media_signature": print_profiles::media_signature(&p_std).unwrap().unwrap(),
        }
    ]);
    let (j2_st, job2) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_lam.id,
                "name": "Blocker3 After Shift",
                "pages_base64": [max_lam_png],
                "copies": 1,
                "settings": prev1["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "candidate_targets": both_targets,
                "media_signature": prev1["media_signature"],
                "target_fingerprint": prev1["target_fingerprint"],
                "idempotency_key": "r3b-b3-after-shift-1",
            })),
        )
        .await;
    assert_eq!(p2_st, StatusCode::OK, "p_lam is still feasible: {prev2}");
    assert_eq!(
        j2_st,
        StatusCode::CREATED,
        "enqueue must agree with re-preview: {job2}"
    );
    assert_eq!(
        job2["job"]["printer_id"], p_lam.id,
        "must not assign overlong label to standard-tape p_std: {job2}"
    );
    let enc = encode_queued_epson(&env, &p_lam, job2["job"]["id"].as_str().unwrap());
    assert_eq!(enc.leading_pad_dots, vec![0]);

    // Make p_lam offline so ONLY p_std remains: BOTH re-preview and enqueue MUST reject 400.
    env.state
        .store
        .probe_result(
            &p_lam.id,
            &p_lam.config.target_fingerprint(),
            "offline",
            Some(epson_cap_colored("LW-Z5000", 5, 16)),
            Some("离线".into()),
        )
        .unwrap();
    let (p3_st, prev3) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_lam.id,
                "candidate_printer_ids": [p_lam.id, p_std.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [max_lam_png],
                "copies": 1,
                "settings": off_settings,
            })),
        )
        .await;
    let (j3_st, job3) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p_lam.id,
                "name": "Blocker3 Only Std Left",
                "pages_base64": [max_lam_png],
                "copies": 1,
                "settings": prev1["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "candidate_targets": both_targets,
                "media_signature": prev1["media_signature"],
                "target_fingerprint": prev1["target_fingerprint"],
                "idempotency_key": "r3b-b3-only-std-1",
            })),
        )
        .await;
    assert!(
        p3_st == StatusCode::BAD_REQUEST
            || (p3_st == StatusCode::OK && prev3["scheduling"]["selected_printer_id"].is_null()),
        "re-preview must have no eligible printer when only p_std remains: {prev3}"
    );
    assert!(
        matches!(j3_st, StatusCode::BAD_REQUEST | StatusCode::CONFLICT),
        "enqueue must reject when p_lam is offline and p_std differs in printable area: {job3}"
    );
}
