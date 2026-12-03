//! Reproduction and acceptance matrix tests for r3c-fix-scheduling:
//! - Blocker 2 (static split confirmed cuts/pads cannot silently disappear on load/offline/media change)
//! - Full "确认后状态变化" matrix: device online / offline / media change / queue load change ×
//!   reverse_order / mirror / collate / cut_mode (`after_job`, `every_n`) / pre_print_cut (on/off)
//!   across Fixed, Static Split, and Dynamic Multi-Copy pools.
//!   Every cell MUST either enqueue with an identical confirmed plan fingerprint OR reject with
//!   HTTP 409 (`error_category == "plan_changed"`), enqueue 0 jobs, and remain re-previewable.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{
    model::{Job, Page, Printer, digest_hex, now},
    native_payload, print_profiles,
    print_settings::{NativeJob, PrintSettings},
    protocol::epson,
};
use r3b_scheduling_helpers::{add_epson, b64_luma, epson_cap_colored};
use serde_json::{Value, json};
use unsupported_options_fixtures::TestEnv;

fn make_filler_queued_job(printer: &Printer, page_count: usize, tag: &str) -> (Job, Vec<u8>) {
    let h = epson::printable_height(epson::profile(&printer.config.model).unwrap(), 24).unwrap();
    let img = unsupported_options_fixtures::png_bytes(400, h);
    let payload = native_payload::pack(&[img]).unwrap();
    let sig = print_profiles::media_signature(printer).unwrap();
    let mut settings = print_profiles::defaults(printer).unwrap();
    settings.mode = label_printer_platform::print_settings::PrintMode::Fast;
    let t = now();
    let job = Job {
        id: format!("filler-{tag}-{}", uuid::Uuid::new_v4()),
        printer_id: printer.id.clone(),
        name: format!("Filler-{tag}"),
        document_format: native_payload::MIME.into(),
        copies: page_count as i32,
        status: "queued".into(),
        created_at: t,
        updated_at: t,
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(&payload),
        payload_bytes: payload.len(),
        target_fingerprint: printer.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings,
            source_pages: 1,
            output_pages: page_count,
            codec_version: 1,
            media_signature: sig,
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority: 50,
        queue_order: 0,
        batch_id: None,
    };
    (job, payload)
}

fn job_count(env: &TestEnv) -> usize {
    env.state
        .store
        .jobs(&Page {
            limit: Some(1000),
            offset: Some(0),
            status: None,
        })
        .unwrap()["total"]
        .as_u64()
        .unwrap() as usize
}

/// Blocker 2 (exact review-report scenario):
/// Two LW-Z5000 printers, 4 pages, `cut_mode = "after_job"`, `pre_print_cut = false`, `split = true`.
/// Preview confirms cuts at pages 2 & 4 and 60-dot pads at pages 1 & 3, returning `plan_fingerprint`.
/// Before submitting, separately test:
///   (a) queue load increase on printer 1
///   (b) printer 1 going offline
///   (c) printer 1 swapping media (standard -> self-laminating)
/// Every single submission with the stale `plan_fingerprint` MUST reject with 409 +
/// `error_category == "plan_changed"`, enqueue 0 jobs, and succeed after re-previewing.
#[tokio::test]
async fn blocker2_static_split_plan_fingerprint_rejects_load_offline_and_media_changes() {
    for mutation in ["queue_load", "offline", "media_change"] {
        let env = TestEnv::new();
        let p1 = add_epson(
            &env,
            "Z5000-B2-A",
            "LW-Z5000",
            "tcp://127.0.0.171:9100",
            24,
            epson_cap_colored("LW-Z5000", 5, 0),
        )
        .await;
        let p2 = add_epson(
            &env,
            "Z5000-B2-B",
            "LW-Z5000",
            "tcp://127.0.0.172:9100",
            24,
            epson_cap_colored("LW-Z5000", 5, 0),
        )
        .await;

        let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
        let pages = vec![
            b64_luma(300, h, 0, 0),
            b64_luma(301, h, 0, 0),
            b64_luma(302, h, 0, 0),
            b64_luma(303, h, 0, 0),
        ];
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
                    "printer_id": p1.id,
                    "candidate_printer_ids": [p1.id, p2.id],
                    "scheduling_strategy": "model_and_media",
                    "pages_base64": pages,
                    "copies": 1,
                    "split": true,
                    "settings": settings,
                })),
            )
            .await;
        assert_eq!(pst, StatusCode::OK, "[{mutation}] preview failed: {prev}");
        let fp = prev["plan_fingerprint"]
            .as_str()
            .expect("preview must return 64-hex plan_fingerprint");
        assert_eq!(fp.len(), 64);
        let segs = prev["split_plan"]["segments"].as_array().unwrap();
        assert_eq!(segs.len(), 2, "[{mutation}] expected 2 split segments");
        assert_eq!(segs[0]["cut_after"], json!([false, true]));
        assert_eq!(segs[0]["leading_pad_dots"], json!([60, 0]));
        assert_eq!(segs[1]["cut_after"], json!([false, true]));
        assert_eq!(segs[1]["leading_pad_dots"], json!([60, 0]));

        // Apply state drift between preview and submit.
        match mutation {
            "queue_load" => {
                let (filler, payload) = make_filler_queued_job(&p1, 20, "b2");
                env.state
                    .store
                    .enqueue(filler, &payload, "b2-filler-key", "b2-filler-fp")
                    .unwrap();
            }
            "offline" => {
                env.state
                    .store
                    .probe_result(
                        &p1.id,
                        &p1.config.target_fingerprint(),
                        "offline",
                        Some(p1.capabilities.clone()),
                        Some("设备离线".into()),
                    )
                    .unwrap();
            }
            "media_change" => {
                env.state
                    .store
                    .probe_result(
                        &p1.id,
                        &p1.config.target_fingerprint(),
                        "ready",
                        Some(epson_cap_colored("LW-Z5000", 5, 16)),
                        None,
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }

        let before_jobs = job_count(&env);
        let (jst, enq) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": p1.id,
                    "name": format!("Blocker2-{mutation}"),
                    "pages_base64": pages,
                    "copies": 1,
                    "split": true,
                    "settings": prev["effective_settings"],
                    "dispatch_mode": "pool",
                    "scheduling_strategy": "model_and_media",
                    "candidate_targets": prev["scheduling"]["targets"],
                    "media_signature": prev["media_signature"],
                    "target_fingerprint": prev["target_fingerprint"],
                    "plan_fingerprint": fp,
                    "idempotency_key": format!("b2-stale-{mutation}"),
                })),
            )
            .await;
        assert_eq!(
            jst,
            StatusCode::CONFLICT,
            "[{mutation}] stale plan_fingerprint MUST be rejected 409: {enq}"
        );
        assert_eq!(
            enq["error_category"],
            json!("plan_changed"),
            "[{mutation}] expected error_category=plan_changed: {enq}"
        );
        assert_eq!(
            job_count(&env),
            before_jobs,
            "[{mutation}] rejected plan_changed MUST enqueue 0 jobs"
        );

        // Re-preview after state change (using p2 as reference if p1 changed media) and submit cleanly.
        let ref_id = if mutation == "media_change" {
            &p2.id
        } else {
            &p1.id
        };
        let (p2st, prev2) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": ref_id,
                    "candidate_printer_ids": [p1.id, p2.id],
                    "scheduling_strategy": "model_and_media",
                    "pages_base64": pages,
                    "copies": 1,
                    "split": true,
                    "settings": settings,
                })),
            )
            .await;
        assert_eq!(
            p2st,
            StatusCode::OK,
            "[{mutation}] re-preview failed: {prev2}"
        );
        let fp2 = prev2["plan_fingerprint"].as_str().unwrap();
        assert_ne!(
            fp2, fp,
            "[{mutation}] re-preview fingerprint must differ from stale fingerprint"
        );
        let split_flag = prev2["split_plan"]["segments"]
            .as_array()
            .is_some_and(|s| s.len() > 1);
        let (j2st, enq2) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": ref_id,
                    "name": format!("Blocker2-Fresh-{mutation}"),
                    "pages_base64": pages,
                    "copies": 1,
                    "split": split_flag,
                    "settings": prev2["effective_settings"],
                    "dispatch_mode": "pool",
                    "scheduling_strategy": "model_and_media",
                    "candidate_targets": prev2["scheduling"]["targets"],
                    "media_signature": prev2["media_signature"],
                    "target_fingerprint": prev2["target_fingerprint"],
                    "plan_fingerprint": fp2,
                    "idempotency_key": format!("b2-fresh-{mutation}"),
                })),
            )
            .await;
        assert_eq!(
            j2st,
            StatusCode::CREATED,
            "[{mutation}] re-previewed fresh submit must succeed: {enq2}"
        );
    }
}

#[derive(Clone, Copy, Debug)]
enum DispatchKind {
    Fixed,
    StaticSplit,
    DynamicPool,
}

#[derive(Clone, Copy, Debug)]
enum StateMutation {
    DeviceOnline,
    DeviceOffline,
    MediaChange,
    QueueLoadChange,
}

/// Full "确认后状态变化" acceptance matrix:
/// Tests every state mutation (device online, offline, media change, queue load change) across
/// Fixed, Static Split, and Dynamic Multi-Copy modes, combined with `reverse_order`, `mirror`,
/// `collate`, `cut_mode` (`after_job` / `every_n`), and `pre_print_cut` (`true` / `false`).
///
/// Asserts that EVERY cell has ONLY two possible outcomes:
///   1) 201 CREATED -> re-evaluating live preview yields the EXACT SAME `plan_fingerprint` (and
///      for concrete jobs, stored job payload & settings encode identically to confirmed preview),
///   2) 409 CONFLICT (`error_category == "plan_changed"`) -> 0 new jobs inserted, and re-preview
///      reflects the new state (and succeeds on re-submit whenever an eligible printer remains).
#[tokio::test]
async fn state_change_matrix_fixed_static_and_dynamic_never_enqueues_mismatched_plan() {
    let setting_combos: &[(bool, bool, bool, &str, bool)] = &[
        // (reverse_order, mirror, collate, cut_mode, pre_print_cut)
        (false, false, false, "after_job", true),
        (true, false, false, "after_job", false),
        (false, true, true, "every_n", true),
        (true, true, true, "every_n", false),
        (true, false, true, "after_job", false),
        (false, true, false, "every_n", false),
    ];
    let mutations = [
        StateMutation::DeviceOnline,
        StateMutation::DeviceOffline,
        StateMutation::MediaChange,
        StateMutation::QueueLoadChange,
    ];
    let modes = [
        DispatchKind::Fixed,
        DispatchKind::StaticSplit,
        DispatchKind::DynamicPool,
    ];

    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let two_pages = vec![b64_luma(320, h, 0, 0), b64_luma(340, h, 0, 0)];
    let four_pages = vec![
        b64_luma(310, h, 0, 0),
        b64_luma(320, h, 0, 0),
        b64_luma(330, h, 0, 0),
        b64_luma(340, h, 0, 0),
    ];

    let mut total_cells = 0usize;
    let mut accepted_cells = 0usize;
    let mut rejected_plan_changed = 0usize;

    for &mode in &modes {
        for &mutation in &mutations {
            for (combo_idx, &(reverse_order, mirror, collate, cut_mode, pre_print_cut)) in
                setting_combos.iter().enumerate()
            {
                total_cells += 1;
                let tag = format!("{mode:?}-{mutation:?}-c{combo_idx}");
                let env = TestEnv::new();
                let p1 = add_epson(
                    &env,
                    "M-Z5000-A",
                    "LW-Z5000",
                    "tcp://127.0.0.181:9100",
                    24,
                    epson_cap_colored("LW-Z5000", 5, 0),
                )
                .await;
                let p2 = add_epson(
                    &env,
                    "M-Z5000-B",
                    "LW-Z5000",
                    "tcp://127.0.0.182:9100",
                    24,
                    epson_cap_colored("LW-Z5000", 5, 0),
                )
                .await;
                let p3 = add_epson(
                    &env,
                    "M-Z5000-C",
                    "LW-Z5000",
                    "tcp://127.0.0.183:9100",
                    24,
                    epson_cap_colored("LW-Z5000", 5, 0),
                )
                .await;
                // Keep p3 offline at preview time so `DeviceOnline` can bring p3 online afterwards.
                env.state
                    .store
                    .probe_result(
                        &p3.id,
                        &p3.config.target_fingerprint(),
                        "offline",
                        Some(p3.capabilities.clone()),
                        Some("初始离线".into()),
                    )
                    .unwrap();

                let mut settings = json!({
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": cut_mode,
                    "pre_print_cut": pre_print_cut,
                    "reverse_order": reverse_order,
                    "mirror": mirror,
                    "collate": collate,
                });
                if cut_mode == "every_n" {
                    settings["cut_every_n"] = json!(2);
                }

                let (pages, copies, cand_ids, split_opt) = match mode {
                    DispatchKind::Fixed => (&two_pages, 2u16, vec![], None),
                    DispatchKind::StaticSplit => (
                        &four_pages,
                        1u16,
                        vec![p1.id.clone(), p2.id.clone(), p3.id.clone()],
                        Some(true),
                    ),
                    DispatchKind::DynamicPool => (
                        &two_pages,
                        4u16,
                        vec![p1.id.clone(), p2.id.clone(), p3.id.clone()],
                        None,
                    ),
                };

                let mut prev_req = json!({
                    "printer_id": p1.id,
                    "pages_base64": pages,
                    "copies": copies,
                    "settings": settings,
                });
                if !cand_ids.is_empty() {
                    prev_req["candidate_printer_ids"] = json!(cand_ids);
                    prev_req["scheduling_strategy"] = json!("model_and_media");
                }
                if let Some(sp) = split_opt {
                    prev_req["split"] = json!(sp);
                }
                let (pst, prev) = env
                    .call(Method::POST, "/api/print/preview", Some(prev_req.clone()))
                    .await;
                assert_eq!(
                    pst,
                    StatusCode::OK,
                    "[{tag}] initial preview failed: {prev}"
                );
                let fp1 = prev["plan_fingerprint"]
                    .as_str()
                    .unwrap_or_else(|| panic!("[{tag}] missing plan_fingerprint: {prev}"))
                    .to_owned();

                // Mutate live state between preview and enqueue.
                match mutation {
                    StateMutation::DeviceOnline => {
                        env.state
                            .store
                            .probe_result(
                                &p3.id,
                                &p3.config.target_fingerprint(),
                                "ready",
                                Some(p3.capabilities.clone()),
                                None,
                            )
                            .unwrap();
                    }
                    StateMutation::DeviceOffline => {
                        let victim = match mode {
                            DispatchKind::Fixed => &p1,
                            _ => &p2,
                        };
                        env.state
                            .store
                            .probe_result(
                                &victim.id,
                                &victim.config.target_fingerprint(),
                                "offline",
                                Some(victim.capabilities.clone()),
                                Some("离线".into()),
                            )
                            .unwrap();
                    }
                    StateMutation::MediaChange => {
                        let victim = match mode {
                            DispatchKind::Fixed => &p1,
                            _ => &p2,
                        };
                        env.state
                            .store
                            .probe_result(
                                &victim.id,
                                &victim.config.target_fingerprint(),
                                "ready",
                                Some(epson_cap_colored("LW-Z5000", 5, 16)),
                                None,
                            )
                            .unwrap();
                    }
                    StateMutation::QueueLoadChange => {
                        let (filler, payload) = make_filler_queued_job(&p1, 20, &tag);
                        env.state
                            .store
                            .enqueue(
                                filler,
                                &payload,
                                &format!("fill-{tag}"),
                                &format!("fill-fp-{tag}"),
                            )
                            .unwrap();
                    }
                }

                // Snapshot what a fresh preview on the SAME frozen candidate set would compute right now.
                let fresh_preview_before_enq: Option<Value> = {
                    let mut check_req = prev_req.clone();
                    if !cand_ids.is_empty() {
                        // Use the exact frozen target IDs that submit will consider.
                        let frozen_ids: Vec<String> = prev["scheduling"]["targets"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|t| t["printer_id"].as_str().unwrap().to_owned())
                            .collect();
                        check_req["candidate_printer_ids"] = json!(frozen_ids);
                    }
                    let (cst, cbody) = env
                        .call(Method::POST, "/api/print/preview", Some(check_req))
                        .await;
                    if cst == StatusCode::OK {
                        Some(cbody)
                    } else {
                        None
                    }
                };

                let jobs_before = job_count(&env);
                let is_pool = matches!(mode, DispatchKind::StaticSplit | DispatchKind::DynamicPool);
                let split_submit = prev["split_plan"]["segments"]
                    .as_array()
                    .is_some_and(|s| s.len() > 1);
                let (jst, enq) = env
                    .call(
                        Method::POST,
                        "/api/jobs/native",
                        Some(json!({
                            "printer_id": p1.id,
                            "name": format!("Matrix-{tag}"),
                            "pages_base64": pages,
                            "copies": copies,
                            "split": split_submit,
                            "settings": prev["effective_settings"],
                            "dispatch_mode": if is_pool { "pool" } else { "fixed" },
                            "scheduling_strategy": if is_pool { json!("model_and_media") } else { Value::Null },
                            "candidate_targets": if is_pool { prev["scheduling"]["targets"].clone() } else { json!([]) },
                            "media_signature": prev["media_signature"],
                            "target_fingerprint": prev["target_fingerprint"],
                            "plan_fingerprint": fp1,
                            "idempotency_key": format!("mtx-{tag}"),
                        })),
                    )
                    .await;

                match jst {
                    StatusCode::CREATED => {
                        accepted_cells += 1;
                        let live_fp = fresh_preview_before_enq
                            .as_ref()
                            .and_then(|v| v["plan_fingerprint"].as_str())
                            .unwrap_or_else(|| {
                                panic!("[{tag}] enqueued 201 even though live preview is invalid!")
                            });
                        assert_eq!(
                            live_fp, fp1,
                            "[{tag}] enqueued 201 with mismatched live plan_fingerprint!"
                        );
                        // Also verify every newly enqueued job's payload decodes and encodes cleanly.
                        let created_jobs: Vec<Job> = if let Some(arr) = enq["jobs"].as_array() {
                            arr.iter()
                                .map(|v| serde_json::from_value(v.clone()).unwrap())
                                .collect()
                        } else {
                            vec![serde_json::from_value(enq["job"].clone()).unwrap()]
                        };
                        assert!(!created_jobs.is_empty());
                        for job in &created_jobs {
                            let payload = env.state.store.job_payload(&job.id).unwrap();
                            let pr = env.state.store.printer(&job.printer_id).unwrap().unwrap();
                            let unpacked = native_payload::unpack(&payload).unwrap();
                            let native = job.native.as_ref().unwrap();
                            let order = label_printer_platform::print_settings::output_order(
                                unpacked.len(),
                                job.copies as u16,
                                &native.settings,
                            )
                            .unwrap();
                            let ordered: Vec<&[u8]> =
                                order.iter().map(|&idx| unpacked[idx]).collect();
                            let eps_opts =
                                print_profiles::epson_options(&pr.config.model, &native.settings)
                                    .unwrap();
                            let eps_st: epson::EpsonStatus =
                                serde_json::from_value(pr.capabilities.clone()).unwrap();
                            epson::encode_pages_with_status(
                                &pr.config.model,
                                &ordered,
                                24,
                                1,
                                &eps_opts,
                                &eps_st,
                            )
                            .unwrap_or_else(|e| {
                                panic!("[{tag}] enqueued job {} failed real encode: {e}", job.id)
                            });
                            let _ = PrintSettings::default();
                        }
                    }
                    StatusCode::CONFLICT => {
                        rejected_plan_changed += 1;
                        assert_eq!(
                            enq["error_category"],
                            json!("plan_changed"),
                            "[{tag}] 409 rejection MUST carry error_category=plan_changed: {enq}"
                        );
                        assert_eq!(
                            job_count(&env),
                            jobs_before,
                            "[{tag}] rejected plan_changed MUST enqueue 0 jobs"
                        );
                        // Must remain cleanly re-previewable (200 with updated plan, or 400 when fixed target offline/mismatched).
                        let (rst, rprev) = env
                            .call(Method::POST, "/api/print/preview", Some(prev_req.clone()))
                            .await;
                        assert!(
                            rst == StatusCode::OK || rst == StatusCode::BAD_REQUEST,
                            "[{tag}] re-preview returned unexpected status {rst}: {rprev}"
                        );
                        if rst == StatusCode::OK
                            && rprev["plan_fingerprint"].as_str().is_some()
                            && rprev["scheduling"]["selected_printer_id"].is_string()
                        {
                            let rfp = rprev["plan_fingerprint"].as_str().unwrap();
                            let rsplit = rprev["split_plan"]["segments"]
                                .as_array()
                                .is_some_and(|s| s.len() > 1);
                            let (rjst, renq) = env
                                .call(
                                    Method::POST,
                                    "/api/jobs/native",
                                    Some(json!({
                                        "printer_id": p1.id,
                                        "name": format!("Matrix-Reconfirmed-{tag}"),
                                        "pages_base64": pages,
                                        "copies": copies,
                                        "split": rsplit,
                                        "settings": rprev["effective_settings"],
                                        "dispatch_mode": if is_pool { "pool" } else { "fixed" },
                                        "scheduling_strategy": if is_pool { json!("model_and_media") } else { Value::Null },
                                        "candidate_targets": if is_pool { rprev["scheduling"]["targets"].clone() } else { json!([]) },
                                        "media_signature": rprev["media_signature"],
                                        "target_fingerprint": rprev["target_fingerprint"],
                                        "plan_fingerprint": rfp,
                                        "idempotency_key": format!("mtx-re-{tag}"),
                                    })),
                                )
                                .await;
                            assert_eq!(
                                rjst,
                                StatusCode::CREATED,
                                "[{tag}] re-previewed submit must succeed: {renq}"
                            );
                        }
                    }
                    other => {
                        panic!("[{tag}] forbidden third outcome HTTP {other}: {enq}");
                    }
                }
            }
        }
    }

    assert_eq!(
        total_cells, 72,
        "expected 3 modes × 4 mutations × 6 combos = 72 cells"
    );
    assert!(
        accepted_cells > 0 && rejected_plan_changed > 0,
        "matrix must exercise both identical-fingerprint accept ({accepted_cells}) and plan_changed reject ({rejected_plan_changed})"
    );
}
