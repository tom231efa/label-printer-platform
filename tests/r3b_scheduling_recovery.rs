//! Reproduction and acceptance integration tests for r3b-fix-scheduling:
//! Blockers 4–5 and multi-agent dynamic pool per-segment 10 MB budgeting.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{
    model::{Job, Page},
    print_profiles,
    protocol::epson,
};
use r3b_scheduling_helpers::{
    add_epson, b64_luma, collect_sorted_batch_epson_encodings, encode_queued_epson,
    epson_cap_colored,
};
use serde_json::{Value, json};
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap};

/// Blocker 4: Direct LAN LW-Z5000 job (535 dots, 500 copies, every_n=2, pre_print_cut=false)
/// confirmed 1 page printed -> remaining 499 pages = 10,753,372 bytes > 10 MB agent limit.
/// Same-model agent MUST NOT be listed as eligible in recovery options, and direct POST /recover
/// targeting that agent MUST be rejected.
#[tokio::test]
async fn blocker4_switch_recovery_to_agent_rejects_over_10mb_remainder() {
    let env = TestEnv::new();
    let lan_p = add_epson(
        &env,
        "Z5000-LAN-B4",
        "LW-Z5000",
        "tcp://127.0.0.141:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let agent_p = add_epson(
        &env,
        "Z5000-Agent-B4",
        "LW-Z5000",
        "agent://ag_b4/usb/z5000-b4",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page = b64_luma(535, h, 0, 0);
    let off_s = json!({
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
                "settings": off_s,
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
                "name": "Blocker4 LAN 500",
                "pages_base64": [page],
                "copies": 500,
                "settings": prev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "r3b-b4-lan-500",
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

    // Recovery options: agent_p MUST NOT be eligible for remaining 499 pages (> 10 MB).
    let (ost, opts) = env
        .call(Method::GET, &format!("/api/jobs/{job_id}/recovery"), None)
        .await;
    assert_eq!(ost, StatusCode::OK, "{opts}");
    let agent_cand = opts["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == agent_p.id);
    assert!(
        agent_cand.is_none_or(|c| c["eligible"] == false),
        "over-10MB agent must not be selectable in recovery candidates: {opts}"
    );

    // Direct POST /recover targeting agent_p with resume_from_page=2 MUST be rejected.
    let (rst, rbody) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{job_id}/recover"),
            Some(json!({
                "action": "switch_printer",
                "target_printer_id": agent_p.id,
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "r3b-b4-switch-agent-reject",
            })),
        )
        .await;
    assert!(
        !rst.is_success(),
        "switching 499-page >10MB remainder to agent must be rejected, got {rst}: {rbody}"
    );
    assert!(
        rbody["error"].as_str().unwrap_or("").contains("10 MB"),
        "expected 10 MB error, got: {rbody}"
    );

    // Control: resuming from page 251 (250 remaining pages = 5.38 MB <= 10 MB) succeeds.
    let (ok_st, ok_body) = env
        .call(
            Method::POST,
            &format!("/api/jobs/{job_id}/recover"),
            Some(json!({
                "action": "switch_printer",
                "target_printer_id": agent_p.id,
                "resume_from_page": 251,
                "confirmed_pages": 250,
                "idempotency_key": "r3b-b4-switch-agent-250-ok",
            })),
        )
        .await;
    assert_eq!(ok_st, StatusCode::CREATED, "{ok_body}");
    let cont_id = ok_body["continuation_job"]["id"].as_str().unwrap();
    let enc = encode_queued_epson(&env, &agent_p, cont_id);
    assert!(enc.encoded_bytes <= lp_agent_proto::MAX_PAYLOAD_BYTES);
}

/// Blocker 5 (all 3 backend examples):
/// 5A) Dynamic Epson + Brother 4 x 60 mm: preview `page_lengths_mm` / `total_length_mm` upper-bounds
///     the physical length including Brother's both-ends device margin (`>= actual ~244 mm`), with
///     `length_estimated = true`.
/// 5B) Dynamic 2 Epsons x 4 labels with `cut_mode = after_job`: intermediate pages have
///     `cut_after_uncertain = true`, final page has `cut_after = true, cut_after_uncertain = false`.
/// 5C) Non-split `width_and_color` where reference has self-lam and selected peer has standard tape:
///     preview returns selected peer's `media_shape = "continuous"` and `label_shape = null`.
#[tokio::test]
async fn blocker5_preview_physical_length_upper_bound_uncertain_cuts_and_selected_media_shape() {
    let env = TestEnv::new();
    let eps_a = add_epson(
        &env,
        "Z5000-B5A",
        "LW-Z5000",
        "tcp://127.0.0.151:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let eps_b = add_epson(
        &env,
        "Z5000-B5B",
        "LW-Z5000",
        "tcp://127.0.0.152:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let eps_lam = add_epson(
        &env,
        "Z5000-B5Lam",
        "LW-Z5000",
        "tcp://127.0.0.153:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 16),
    )
    .await;
    let pt = env
        .add_ready(
            json!({
                "name": "PT-P950NW-B5",
                "manufacturer": "Brother",
                "model": "PT-P950NW",
                "adapter": "brother_raster",
                "endpoint": "tcp://127.0.0.154:9100",
                "media_width_mm": 24,
                "enabled": true,
            }),
            brother_pt_cap(0x70, 24, 1),
        )
        .await;

    let eps_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let eps_60 = b64_luma(709, eps_h, 0, 0);
    let pt_prof = print_profiles::profile(&pt, &print_profiles::defaults(&pt).unwrap()).unwrap();
    let pt_60 = b64_luma(850, pt_prof.printable_height_points, 0, 0);

    // 5A: Epson + Brother dynamic 4 x 60 mm
    let (st5a, prev5a) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_a.id,
                "candidate_printer_ids": [eps_a.id, pt.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [eps_60],
                "copies": 4,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":true},
                "variants": [{
                    "variant_id": "brother_pt",
                    "representative_printer_id": pt.id,
                    "settings": {"mode":"standard","cut_mode":"each_label","margin_mm":1.0},
                    "pages_base64": [pt_60],
                }],
            })),
        )
        .await;
    assert_eq!(st5a, StatusCode::OK, "{prev5a}");
    assert_eq!(prev5a["auto_distribute"], true, "{prev5a}");
    assert_eq!(prev5a["length_estimated"], true, "{prev5a}");
    let total_mm = prev5a["total_length_mm"].as_f64().expect("total_length_mm");
    // Brother 850 + 2*14 = 878 dots @ 360 dpi = 61.9478 mm -> 4 * 61.9478 = 247.79 mm (>= actual ~244 mm)
    assert!(
        total_mm >= 247.0,
        "dynamic Epson+Brother upper bound must cover Brother margins (>= 247 mm), got {total_mm}: {prev5a}"
    );

    // 5B: 2 Epsons x 4 copies with AfterJob -> intermediate pages cut_after_uncertain = true
    let (st5b, prev5b) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_a.id,
                "candidate_printer_ids": [eps_a.id, eps_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [eps_60],
                "copies": 4,
                "settings": {"mode":"fast","density":0,"cut_mode":"after_job","pre_print_cut":true},
            })),
        )
        .await;
    assert_eq!(st5b, StatusCode::OK, "{prev5b}");
    assert_eq!(prev5b["auto_distribute"], true);
    assert_eq!(
        prev5b["cut_after_uncertain"],
        json!([true, true, true, false]),
        "AfterJob dynamic intermediate pages must be marked uncertain, final page definite: {prev5b}"
    );
    assert_eq!(prev5b["cut_after"][3], json!(true));

    // 5C: Non-split width_and_color: reference is self-lam (busy), selected idle peer is standard tape.
    let (bpst, bprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_lam.id,
                "pages_base64": [eps_60],
                "copies": 1,
                "settings": {"mode":"fast","density":0,"cut_mode":"each_label"},
            })),
        )
        .await;
    assert_eq!(bpst, StatusCode::OK);
    let (bjst, _) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": eps_lam.id,
                "name": "Busy SelfLam",
                "pages_base64": [eps_60],
                "copies": 1,
                "settings": bprev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": bprev["media_signature"],
                "target_fingerprint": bprev["target_fingerprint"],
                "idempotency_key": "r3b-b5c-busy-lam",
            })),
        )
        .await;
    assert_eq!(bjst, StatusCode::CREATED);

    let off_settings =
        json!({"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":false});
    let (st5c, prev5c) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_lam.id,
                "candidate_printer_ids": [eps_lam.id, eps_a.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [&eps_60],
                "copies": 1,
                "settings": off_settings,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": eps_a.id,
                    "settings": off_settings,
                    "pages_base64": [&eps_60],
                }],
            })),
        )
        .await;
    assert_eq!(st5c, StatusCode::OK, "{prev5c}");
    assert_eq!(prev5c["scheduling"]["selected_printer_id"], eps_a.id);
    assert_ne!(
        prev5c["profile"]["media_shape"],
        json!("self_laminating"),
        "selected standard-tape peer must not inherit self_laminating media_shape: {prev5c}"
    );
    assert_ne!(
        prev5c["selected_profile"]["media_shape"],
        json!("self_laminating"),
        "selected_profile must reflect standard-tape peer: {prev5c}"
    );
    assert_eq!(prev5c["selected_profile"], prev5c["profile"]);
    assert_eq!(
        prev5c["selected_settings"]["expected_media_type"],
        json!(0),
        "selected_settings must use standard-tape peer media_type=0, not self-lam 16: {prev5c}"
    );
    assert!(
        prev5c["profile"]
            .get("label_shape")
            .is_none_or(Value::is_null),
        "selected standard-tape peer must not inherit self_laminating label_shape: {prev5c}"
    );
}

/// Multi-agent dynamic pool (Trade-off #1): Two independent agents submitting 500 copies
/// (535 dots, every_n=2, pre_print_cut=false) MUST succeed in preview & enqueue with 250 copies
/// each (5,386,875 bytes <= 10 MB per segment), while fixed single agent STILL rejects 400.
/// Also checks runtime re-slicing when 2 of 3 agents drop out and 500 copies return to 1 agent.
#[tokio::test]
async fn multi_agent_dynamic_pool_budgets_per_segment_and_reslices_on_device_loss() {
    let env = TestEnv::new();
    let ag1 = add_epson(
        &env,
        "Z5000-Ag1",
        "LW-Z5000",
        "agent://ag_multi_1/usb/z5000-1",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let ag2 = add_epson(
        &env,
        "Z5000-Ag2",
        "LW-Z5000",
        "agent://ag_multi_2/usb/z5000-2",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let ag3 = add_epson(
        &env,
        "Z5000-Ag3",
        "LW-Z5000",
        "agent://ag_multi_3/usb/z5000-3",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page = b64_luma(535, h, 0, 0);
    let off_s = json!({
        "mode": "fast", "density": 0, "cut_mode": "every_n",
        "cut_every_n": 2, "pre_print_cut": false
    });

    // 2 agents x 500 copies -> preview 200, enqueue 201, 2 chunks of 250 copies <= 10 MB each.
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ag1.id,
                "candidate_printer_ids": [ag1.id, ag2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page],
                "copies": 500,
                "settings": off_s,
            })),
        )
        .await;
    assert_eq!(
        pst,
        StatusCode::OK,
        "2-agent 500 preview must succeed: {prev}"
    );
    assert_eq!(prev["auto_distribute"], json!(true));
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": ag1.id,
                "name": "Two Agents 500 Copies",
                "pages_base64": [page],
                "copies": 500,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "r3b-two-agents-500",
            })),
        )
        .await;
    assert_eq!(
        jst,
        StatusCode::CREATED,
        "2-agent 500 enqueue must succeed: {created}"
    );
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2, "{created}");
    let (_, _, sizes) = collect_sorted_batch_epson_encodings(&env, &[&ag1, &ag2], jobs);
    assert_eq!(sizes, vec![5_386_875, 5_386_875]);
    assert!(
        sizes
            .iter()
            .all(|&b| b <= lp_agent_proto::MAX_PAYLOAD_BYTES)
    );

    // Control: fixed single agent with 500 copies STILL rejected 400.
    let (fst, fprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ag1.id,
                "pages_base64": [page],
                "copies": 500,
                "settings": off_s,
            })),
        )
        .await;
    assert_eq!(fst, StatusCode::BAD_REQUEST, "{fprev}");
    assert_eq!(fprev["error"], json!("打印数据超过 10 MB"));

    // Runtime re-slicing: 3 agents with 750 copies (250 each); ag2 and ag3 go offline before start,
    // returning 500 copies (> 10 MB as one chunk) -> ag1 re-slices under 10 MB budget cleanly.
    for j in jobs {
        let jid = j["id"].as_str().unwrap();
        let _ = env
            .call(Method::POST, &format!("/api/jobs/{jid}/cancel"), None)
            .await;
    }
    let (p3st, p3prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ag1.id,
                "candidate_printer_ids": [ag1.id, ag2.id, ag3.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [page],
                "copies": 750,
                "settings": off_s,
            })),
        )
        .await;
    assert_eq!(p3st, StatusCode::OK, "{p3prev}");
    let (j3st, c3) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": ag1.id,
                "name": "Three Agents 750 Reslice",
                "pages_base64": [page],
                "copies": 750,
                "settings": p3prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": p3prev["scheduling"]["targets"],
                "media_signature": p3prev["media_signature"],
                "target_fingerprint": p3prev["target_fingerprint"],
                "idempotency_key": "r3b-three-agents-750",
            })),
        )
        .await;
    assert_eq!(j3st, StatusCode::CREATED, "{c3}");
    let batch_id = c3["batch"]["batch_id"].as_str().unwrap().to_owned();
    let jobs3 = c3["jobs"].as_array().unwrap();
    assert_eq!(jobs3.len(), 3);
    for dead in [&ag2, &ag3] {
        env.state
            .store
            .probe_result(
                &dead.id,
                &dead.config.target_fingerprint(),
                "offline",
                Some(epson_cap("LW-Z5000", 5, 0)),
                Some("离线".into()),
            )
            .unwrap();
    }
    env.state.store.schedule_dynamic_batches().unwrap();
    let (summary, all_batch_jobs) = env.state.store.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(summary.unassigned_pages, 0, "{summary:?}");
    let active_on_ag1: Vec<&Job> = all_batch_jobs
        .iter()
        .filter(|j| j.status == "queued" && j.printer_id == ag1.id)
        .collect();
    assert!(
        active_on_ag1.len() >= 3,
        "500 returned pages must be re-sliced into <=10MB chunks on ag1: {all_batch_jobs:?}"
    );
    let total_queued_pages: usize = active_on_ag1
        .iter()
        .map(|j| j.native.as_ref().unwrap().output_pages)
        .sum();
    assert_eq!(total_queued_pages, 750);
    for j in active_on_ag1 {
        let enc = encode_queued_epson(&env, &ag1, &j.id);
        assert!(
            enc.encoded_bytes <= lp_agent_proto::MAX_PAYLOAD_BYTES,
            "re-sliced chunk {} exceeded 10 MB: {}",
            j.id,
            enc.encoded_bytes
        );
    }
    assert!(
        all_batch_jobs.iter().all(|j| j.status != "failed"),
        "no chunk should fail during runtime re-slicing: {all_batch_jobs:?}"
    );
    let _ = env.state.store.jobs(&Page::default()).unwrap();
}
