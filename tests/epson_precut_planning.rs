//! Integration tests for Epson `pre_print_cut` batch planning, dynamic pool pre-checks,
//! dynamic scheduler failure handling, agent payload limits, and preview/execution parity.
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    model::{Page, Printer},
    protocol::epson,
};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{TestEnv, assert_concise_zh_error, epson_cap};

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

fn luma_png_selflam_only_laminate_lead(width: u32, height: u32) -> Vec<u8> {
    // White printable zone on 24 mm 300 dpi self-lam (y < 60) has 80 leading blank dots,
    // while laminate zone (y >= 60) has ink starting at x = 0.
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in 10..40 {
        for x in 80..width.min(180) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    for y in 90..150 {
        for x in 0..40.min(width) {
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

fn frozen_target(p: &Printer, preview: &Value) -> Value {
    let sig = preview["scheduling"]["targets"]
        .as_array()
        .and_then(|arr| arr.iter().find(|t| t["printer_id"] == p.id))
        .and_then(|t| t["media_signature"].as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            label_printer_platform::print_profiles::media_signature(p)
                .unwrap()
                .expect("media signature")
        });
    json!({
        "printer_id": p.id,
        "target_fingerprint": p.config.target_fingerprint(),
        "media_signature": sig,
    })
}

/// Blocker 1 (audit scenario): two idle LW-Z5000 printers, two source pages (200 dots and
/// 11,811 dots, both with ink in column 0), uncollated copies=2 (`[0, 0, 1, 1]`),
/// `pre_print_cut = false`. Both preview and enqueue must reject up front instead of accepting
/// and getting stuck halfway during dynamic scheduling.
#[tokio::test]
async fn blocker1_dynamic_pool_rejects_overlong_padded_page_before_accept_in_preview_and_enqueue() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-A",
        "LW-Z5000",
        "tcp://127.0.0.101:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-B",
        "LW-Z5000",
        "tcp://127.0.0.102:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let short_png = luma_png_with_margins(200, h, 0, 0);
    let max_len_png = luma_png_with_margins(11_811, h, 0, 0);
    let pages = vec![STANDARD.encode(&short_png), STANDARD.encode(&max_len_png)];

    // Control: pre_print_cut = true succeeds in preview & enqueue (2 chunks, 4 pages total).
    let (on_st, on_prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": pages,
                "copies": 2,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "collate": false, "pre_print_cut": true },
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    assert_eq!(
        on_st,
        StatusCode::OK,
        "control ON preview failed: {on_prev}"
    );
    assert_eq!(on_prev["auto_distribute"], json!(true));

    // Audit scenario: pre_print_cut = false, uncollated copies=2 -> page 1 (11,811 dots) can start a chunk
    // and would become 11,871 dots > 11,811. Preview MUST reject with concise error.
    let (off_pst, off_prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": pages,
                "copies": 2,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "collate": false, "pre_print_cut": false },
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    assert_eq!(
        off_pst,
        StatusCode::BAD_REQUEST,
        "preview must reject overlong dynamic chunk up front: {off_prev}"
    );
    assert_concise_zh_error(&off_prev, "blocker1 preview");
    assert!(
        off_prev["error"].as_str().unwrap_or("").contains("超长"),
        "unexpected error: {off_prev}"
    );

    // Enqueue MUST also reject up front and create zero jobs/batches.
    let targets = vec![frozen_target(&p1, &on_prev), frozen_target(&p2, &on_prev)];
    let (off_jst, off_job) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Reject",
                "pages_base64": pages,
                "copies": 2,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "collate": false, "pre_print_cut": false },
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": targets,
                "media_signature": on_prev["media_signature"],
                "target_fingerprint": on_prev["target_fingerprint"],
                "idempotency_key": "blocker1-overlong-reject-1",
            })),
        )
        .await;
    assert_eq!(
        off_jst,
        StatusCode::BAD_REQUEST,
        "enqueue must reject overlong dynamic batch up front: {off_job}"
    );
    assert_concise_zh_error(&off_job, "blocker1 enqueue");
    let listed = env.state.store.jobs(&Page::default()).unwrap();
    assert!(
        listed["items"].as_array().unwrap().is_empty(),
        "rejected batch must not enqueue partial jobs: {listed}"
    );

    // Control 2: collated copies=2 (`[0, 1, 0, 1]`, granule=2, each_label) never starts a chunk with page 1,
    // so preview and enqueue both succeed cleanly!
    let (col_pst, col_prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": pages,
                "copies": 2,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "collate": true, "pre_print_cut": false },
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
            })),
        )
        .await;
    assert_eq!(
        col_pst,
        StatusCode::OK,
        "collated preview should succeed: {col_prev}"
    );
    let (col_jst, col_job) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Collated OK",
                "pages_base64": pages,
                "copies": 2,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "collate": true, "pre_print_cut": false },
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": [frozen_target(&p1, &col_prev), frozen_target(&p2, &col_prev)],
                "media_signature": col_prev["media_signature"],
                "target_fingerprint": col_prev["target_fingerprint"],
                "idempotency_key": "blocker1-collated-ok-1",
            })),
        )
        .await;
    assert_eq!(
        col_jst,
        StatusCode::CREATED,
        "collated enqueue failed: {col_job}"
    );
    assert_eq!(
        col_job["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    assert_eq!(col_job["jobs"].as_array().unwrap().len(), 2);
}

/// Blocker 1 runtime path: an already-enqueued dynamic batch later dispatches a pending range to
/// a candidate whose loaded tape causes leading-blank padding to overflow max length. The
/// scheduler MUST NOT silently skip and leave `unassigned_ranges` waiting forever; it must mark
/// the range failed with a clear reason and settle the batch cleanly.
#[tokio::test]
async fn blocker1_dynamic_scheduler_marks_unplannable_range_failed_instead_of_skipping_forever() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-LamA",
        "LW-Z5000",
        "tcp://127.0.0.103:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 16),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-LamB",
        "LW-Z5000",
        "tcp://127.0.0.104:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 16),
    )
    .await;
    let p3 = add_epson(
        &env,
        "Z5000-StdC",
        "LW-Z5000",
        "tcp://127.0.0.105:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let p3_std_cap = epson_cap_colored("LW-Z5000", 5, 0);
    let p3_target = json!({
        "printer_id": p3.id,
        "target_fingerprint": p3.config.target_fingerprint(),
        "media_signature": label_printer_platform::print_profiles::media_signature(&p3).unwrap().unwrap(),
        "variant_id": "v1",
    });
    // Printer 3 (standard tape) is offline at enqueue time so only self-lam printers (p1, p2) are eligible.
    env.state
        .store
        .probe_result(
            &p3.id,
            &p3.config.target_fingerprint(),
            "offline",
            Some(p3_std_cap.clone()),
            Some("离线".into()),
        )
        .unwrap();

    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let short_png = luma_png_with_margins(200, h, 0, 0);
    let max_lam_png = luma_png_selflam_only_laminate_lead(11_811, h);
    let pages = vec![STANDARD.encode(&short_png), STANDARD.encode(&max_lam_png)];
    // `after_job` + `collate = false` keeps whole-job validation feasible on standard-tape v1
    // (page 1 is short 200+60; pages 3..=4 get pad=0), yet when pages 3..=4 are reassigned alone
    // to standard-tape p3 at runtime, page 3 becomes group start (11,811+60 > 11,811) -> unplannable.
    let job_settings = json!({
        "mode": "fast", "density": 0, "cut_mode": "after_job", "collate": false, "pre_print_cut": false
    });
    let v1_variants = json!([{
        "variant_id": "v1",
        "representative_printer_id": p3.id,
        "settings": job_settings,
        "pages_base64": pages,
    }]);

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "pages_base64": pages,
                "copies": 2,
                "settings": job_settings,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "width_and_color",
                "variants": v1_variants,
            })),
        )
        .await;
    assert_eq!(
        pst,
        StatusCode::OK,
        "self-lam preview should succeed: {prev}"
    );

    let targets = vec![
        frozen_target(&p1, &prev),
        frozen_target(&p2, &prev),
        p3_target,
    ];
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Runtime Change",
                "pages_base64": pages,
                "copies": 2,
                "settings": job_settings,
                "dispatch_mode": "pool",
                "scheduling_strategy": "width_and_color",
                "candidate_targets": targets,
                "variants": v1_variants,
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "blocker1-runtime-fail-1",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2, "expected 2 initial chunks: {created}");
    let job_a = jobs[0]["id"].as_str().unwrap().to_owned();
    let job_b = jobs[1]["id"].as_str().unwrap().to_owned();

    // Job A starts sending, Job B hits 0-page failure -> pages 3..=4 return to unassigned.
    env.state
        .store
        .transition(
            &job_a,
            &["queued"],
            "sending",
            None,
            "开始打印",
            "job.sending",
        )
        .unwrap();
    env.state
        .store
        .transition_with_outcome(
            &job_b,
            &["queued"],
            "failed",
            None,
            "临时断连",
            "job.failed",
            Some(0),
            Some(0),
        )
        .unwrap();
    let (mid_summary, _) = env.state.store.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(mid_summary.unassigned_pages, 2);

    // Self-lam printers p1 and p2 go offline after p1 completes; standard-tape p3 comes back ready.
    env.state
        .store
        .transition(
            &job_a,
            &["sending"],
            "completed",
            None,
            "完成",
            "job.completed",
        )
        .unwrap();
    for p in [&p1, &p2] {
        env.state
            .store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "offline",
                Some(epson_cap_colored("LW-Z5000", 5, 16)),
                Some("离线".into()),
            )
            .unwrap();
    }
    env.state
        .store
        .probe_result(
            &p3.id,
            &p3.config.target_fingerprint(),
            "ready",
            Some(p3_std_cap),
            None,
        )
        .unwrap();

    // Dynamic scheduler assigns pages 3..=4 to p3 (standard tape): padding 60 dots overflows
    // 11,811 -> 11,871. Must NOT stay stuck in unassigned_ranges; must record failed segment!
    env.state.store.schedule_dynamic_batches().unwrap();
    let (final_summary, batch_jobs) = env.state.store.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(
        final_summary.unassigned_pages, 0,
        "unplannable range must not remain stuck in unassigned_ranges: {final_summary:?}"
    );
    let jobs_view = env.state.store.jobs(&Page::default()).unwrap();
    assert!(
        jobs_view["waiting_batches"]
            .as_array()
            .is_none_or(|a| a.is_empty()),
        "settled batch must not stay in waiting_batches: {jobs_view}"
    );
    let failed_range_job = batch_jobs.iter().find(|j| {
        j.batch_id.as_deref() == Some(batch_id.as_str())
            && j.status == "failed"
            && j.native
                .as_ref()
                .and_then(|n| n.batch.as_ref())
                .is_some_and(|b| b.page_start == 3 && b.page_end == 4)
            && j.detail.as_deref().is_some_and(|d| d.contains("超长"))
    });
    assert!(
        failed_range_job.is_some(),
        "expected failed job for range 3..=4 with overlong reason, got: {batch_jobs:?}"
    );
}

async fn post_preview(env: &TestEnv, body: Value) -> (StatusCode, Value) {
    env.call(Method::POST, "/api/print/preview", Some(body))
        .await
}

async fn post_native_job(env: &TestEnv, body: Value) -> (StatusCode, Value) {
    env.call(Method::POST, "/api/jobs/native", Some(body)).await
}

/// Blocker 2 (audit scenario): LW-Z5000, 24 mm continuous tape, 535-dot label with ink in col 0,
/// 500 copies, `every_n = 2`.
/// - `pre_print_cut = true` -> 10,203,750 B (<= 10 MB): agent preview 200 + enqueue 201.
/// - `pre_print_cut = false` -> 10,773,750 B (> 10 MB): agent preview 400 + enqueue 400
///   ("打印数据超过 10 MB"), while direct LAN peer still previews 200 and enqueues 201.
#[tokio::test]
async fn blocker2_agent_channel_rejects_padded_job_over_10mb_in_preview_and_enqueue() {
    let env = TestEnv::new();
    let agent_p = add_epson(
        &env,
        "Z5000-Agent",
        "LW-Z5000",
        "agent://ag_precut/usb/z5000-1",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let lan_p = add_epson(
        &env,
        "Z5000-LAN",
        "LW-Z5000",
        "tcp://127.0.0.106:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page = STANDARD.encode(luma_png_with_margins(535, h, 0, 0));
    let on_s = json!({"mode":"fast","density":0,"cut_mode":"every_n","cut_every_n":2,"pre_print_cut":true});
    let off_s = json!({"mode":"fast","density":0,"cut_mode":"every_n","cut_every_n":2,"pre_print_cut":false});

    // Agent + ON -> 10,203,750 bytes -> OK.
    let (on_pst, on_prev) = post_preview(
        &env,
        json!({"printer_id":agent_p.id,"pages_base64":[page],"copies":500,"settings":on_s}),
    )
    .await;
    assert_eq!(on_pst, StatusCode::OK, "agent ON preview failed: {on_prev}");
    assert_eq!(on_prev["encoded_bytes"], json!(10_203_750));
    let (on_jst, on_job) = post_native_job(
        &env,
        json!({
            "printer_id": agent_p.id, "name": "Blocker2 Agent ON", "pages_base64": [page],
            "copies": 500, "settings": on_s, "dispatch_mode": "fixed",
            "media_signature": on_prev["media_signature"],
            "target_fingerprint": on_prev["target_fingerprint"],
            "idempotency_key": "blocker2-agent-on-1",
        }),
    )
    .await;
    assert_eq!(on_jst, StatusCode::CREATED, "agent ON enqueue: {on_job}");

    // Agent + OFF -> 10,773,750 bytes (> 10 MB) -> preview & enqueue both fail 400.
    let (off_pst, off_prev) = post_preview(
        &env,
        json!({"printer_id":agent_p.id,"pages_base64":[page],"copies":500,"settings":off_s}),
    )
    .await;
    assert_eq!(
        off_pst,
        StatusCode::BAD_REQUEST,
        "agent OFF preview: {off_prev}"
    );
    assert_eq!(off_prev["error"], json!("打印数据超过 10 MB"));
    let (off_jst, off_job) = post_native_job(
        &env,
        json!({
            "printer_id": agent_p.id, "name": "Blocker2 Agent OFF", "pages_base64": [page],
            "copies": 500, "settings": off_s, "dispatch_mode": "fixed",
            "media_signature": on_prev["media_signature"],
            "target_fingerprint": on_prev["target_fingerprint"],
            "idempotency_key": "blocker2-agent-off-1",
        }),
    )
    .await;
    assert_eq!(
        off_jst,
        StatusCode::BAD_REQUEST,
        "agent OFF enqueue: {off_job}"
    );
    assert_eq!(off_job["error"], json!("打印数据超过 10 MB"));

    // LAN direct + OFF -> 10,773,750 bytes (<= 64 MB) -> preview 200 & enqueue 201.
    let (lan_pst, lan_prev) = post_preview(
        &env,
        json!({"printer_id":lan_p.id,"pages_base64":[page],"copies":500,"settings":off_s}),
    )
    .await;
    assert_eq!(lan_pst, StatusCode::OK, "LAN OFF preview: {lan_prev}");
    assert_eq!(lan_prev["encoded_bytes"], json!(10_773_750));
    let (lan_jst, lan_job) = post_native_job(
        &env,
        json!({
            "printer_id": lan_p.id, "name": "Blocker2 LAN OFF", "pages_base64": [page],
            "copies": 500, "settings": off_s, "dispatch_mode": "fixed",
            "media_signature": lan_prev["media_signature"],
            "target_fingerprint": lan_prev["target_fingerprint"],
            "idempotency_key": "blocker2-lan-off-1",
        }),
    )
    .await;
    assert_eq!(lan_jst, StatusCode::CREATED, "LAN OFF enqueue: {lan_job}");
}

/// Blocker 2 + R3b multi-agent dynamic pool budgeting:
/// - In a dynamic pool where each segment fits the 10 MB agent cap (250 copies = 5.39 MB),
///   independent agents stay eligible and split the batch.
/// - When an indivisible cut group (`cut_every_n = 500`, 10,773,750 B) cannot fit under 10 MB,
///   mixing an agent-attached LW-Z5000 and a LAN-direct LW-Z5000 excludes the agent candidate
///   while keeping the LAN peer eligible & selected.
/// - When every agent segment still exceeds 10 MB (indivisible 500-copy group, or 2 agents × 1000
///   copies), preview & enqueue reject with "打印数据超过 10 MB".
#[tokio::test]
async fn blocker2_pool_candidate_filter_excludes_over_10mb_agent_and_keeps_lan_peer() {
    let env = TestEnv::new();
    let agent_a = add_epson(
        &env,
        "Z5000-AgentA",
        "LW-Z5000",
        "agent://ag_pool_a/usb/z5000-a",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let agent_b = add_epson(
        &env,
        "Z5000-AgentB",
        "LW-Z5000",
        "agent://ag_pool_b/usb/z5000-b",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let lan_p = add_epson(
        &env,
        "Z5000-LAN",
        "LW-Z5000",
        "tcp://127.0.0.107:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let page = STANDARD.encode(luma_png_with_margins(535, h, 0, 0));
    let page_wide = STANDARD.encode(luma_png_with_margins(700, h, 0, 0));
    let on_s = json!({"mode":"fast","density":0,"cut_mode":"every_n","cut_every_n":2,"pre_print_cut":true});
    let split_off_s = json!({"mode":"fast","density":0,"cut_mode":"every_n","cut_every_n":2,"pre_print_cut":false});
    let unsplittable_off_s = json!({"mode":"fast","density":0,"cut_mode":"every_n","cut_every_n":500,"pre_print_cut":false});

    // Mixed pool + ON -> both eligible.
    let (mix_on_st, mix_on) = post_preview(
        &env,
        json!({
            "printer_id": agent_a.id, "pages_base64": [page], "copies": 500, "settings": on_s,
            "candidate_printer_ids": [agent_a.id, lan_p.id], "scheduling_strategy": "model_and_media",
        }),
    )
    .await;
    assert_eq!(mix_on_st, StatusCode::OK, "mixed ON preview: {mix_on}");
    assert!(
        mix_on["scheduling"]["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["eligible"] == json!(true))
    );

    // Splittable 2-agent dynamic pool + OFF (250 copies/segment <= 10 MB) -> succeeds!
    let (dyn_ag_st, dyn_ag) = post_preview(
        &env,
        json!({
            "printer_id": agent_a.id, "pages_base64": [page], "copies": 500, "settings": split_off_s,
            "candidate_printer_ids": [agent_a.id, agent_b.id], "scheduling_strategy": "model_and_media",
        }),
    )
    .await;
    assert_eq!(
        dyn_ag_st,
        StatusCode::OK,
        "2-agent dynamic OFF preview: {dyn_ag}"
    );
    assert_eq!(dyn_ag["auto_distribute"], json!(true));

    // Indivisible mixed pool (every_n=500, 700 dots -> >10 MB in 1 cut group) -> agent_a excluded,
    // lan_p remains eligible & selected.
    let (mix_off_st, mix_off) = post_preview(
        &env,
        json!({
            "printer_id": agent_a.id, "pages_base64": [page_wide], "copies": 500, "settings": unsplittable_off_s,
            "candidate_printer_ids": [agent_a.id, lan_p.id], "scheduling_strategy": "model_and_media",
        }),
    )
    .await;
    assert_eq!(mix_off_st, StatusCode::OK, "mixed OFF preview: {mix_off}");
    assert_eq!(
        mix_off["scheduling"]["selected_printer_id"],
        json!(lan_p.id)
    );
    let off_cands = mix_off["scheduling"]["candidates"].as_array().unwrap();
    let agent_cand = off_cands
        .iter()
        .find(|c| c["printer_id"] == agent_a.id)
        .unwrap();
    let lan_cand = off_cands
        .iter()
        .find(|c| c["printer_id"] == lan_p.id)
        .unwrap();
    assert_eq!(agent_cand["eligible"], json!(false));
    assert!(
        agent_cand["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "打印数据超过 10 MB")
    );
    assert_eq!(lan_cand["eligible"], json!(true));
    assert_eq!(
        mix_off["scheduling"]["targets"].as_array().unwrap().len(),
        1
    );

    // Enqueue with both targets still filters out agent and assigns indivisible job to LAN.
    let (mix_jst, mix_job) = post_native_job(
        &env,
        json!({
            "printer_id": agent_a.id, "name": "Blocker2 Mixed Pool OFF", "pages_base64": [page_wide],
            "copies": 500, "settings": unsplittable_off_s, "dispatch_mode": "pool",
            "scheduling_strategy": "model_and_media",
            "candidate_targets": [frozen_target(&agent_a, &mix_on), frozen_target(&lan_p, &mix_on)],
            "media_signature": mix_off["media_signature"],
            "target_fingerprint": mix_off["target_fingerprint"],
            "idempotency_key": "blocker2-mixed-pool-off-1",
        }),
    )
    .await;
    assert_eq!(
        mix_jst,
        StatusCode::CREATED,
        "mixed pool enqueue: {mix_job}"
    );
    assert_eq!(mix_job["job"]["printer_id"], json!(lan_p.id));

    // All-agent pool over per-segment 10 MB cap (1000 copies -> 500/agent > 10 MB) -> preview & enqueue 400.
    let (all_pst, all_prev) = post_preview(
        &env,
        json!({
            "printer_id": agent_a.id, "pages_base64": [page], "copies": 1000, "settings": split_off_s,
            "candidate_printer_ids": [agent_a.id, agent_b.id], "scheduling_strategy": "model_and_media",
        }),
    )
    .await;
    assert_eq!(
        all_pst,
        StatusCode::BAD_REQUEST,
        "all-agent OFF preview: {all_prev}"
    );
    assert_eq!(all_prev["error"], json!("打印数据超过 10 MB"));
    let (all_jst, all_job) = post_native_job(
        &env,
        json!({
            "printer_id": agent_a.id, "name": "Blocker2 All Agent OFF", "pages_base64": [page],
            "copies": 1000, "settings": split_off_s, "dispatch_mode": "pool",
            "scheduling_strategy": "model_and_media",
            "candidate_targets": [frozen_target(&agent_a, &mix_on), frozen_target(&agent_b, &mix_on)],
            "media_signature": mix_on["media_signature"],
            "target_fingerprint": mix_on["target_fingerprint"],
            "idempotency_key": "blocker2-all-agent-off-1",
        }),
    )
    .await;
    assert_eq!(
        all_jst,
        StatusCode::BAD_REQUEST,
        "all-agent OFF enqueue: {all_job}"
    );
    assert_eq!(all_job["error"], json!("打印数据超过 10 MB"));
}
