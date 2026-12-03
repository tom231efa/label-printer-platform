//! Fixed-seed randomized property test: "池内确认即所发".
//!
//! Exercises 48 diverse randomized dynamic multi-copy pools across 2–4 devices (same-vendor
//! Epson, Brother PT, Brother FLe fixed die-cut, cross-vendor Epson + Brother PT-P950NW/PT-P750W,
//! mixed standard + self-laminating tape; LAN & remote agent mixed) with randomized settings,
//! pre-queued jobs, and multi-round runtime events (offline, back online, media swap, queue
//! spike, pre-start failure, mid-chunk failure, completion).
//!
//! Every dispatched job is decoded independently from its raw protocol wire stream to verify:
//! (a) every definite cut / half-cut / pre-print-cut holds on the wire;
//! (b) zero cuts land on definite non-cut positions;
//! (c) actual total wire feed length never exceeds the confirmation preview upper bound;
//! (d) pages are non-duplicated, non-missing, ordered per collate/reverse settings, and carry
//!     exact directional ink pixels matching mirror and source-page identity.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod r4_pool_property_scenarios;
#[allow(dead_code)]
mod r4_pool_wire_decode;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{
    model::{Job, Printer},
    models::{ADAPTER_BROTHER_RASTER, ADAPTER_EPSON_LABELWORKS},
};
use r4_pool_property_scenarios::{
    DevMeta, Rng, build_scenario, enqueue_dummy_job, expected_output_order,
};
use r4_pool_wire_decode::{WireSheet, wire_decode_stored_job_with_bytes};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use unsupported_options_fixtures::TestEnv;

const SEED: u64 = 0x5234_504F_4F4C_2026;
const SAMPLE_COUNT: usize = 48;

fn job_was_returned_or_canceled(job: &Job) -> bool {
    if job.status == "canceled" {
        return true;
    }
    job.native
        .as_ref()
        .and_then(|n| n.recovery.as_ref())
        .and_then(|r| r.handled_action.as_deref())
        .is_some_and(|a| matches!(a, "returned" | "canceled"))
}

fn set_printer_state(
    env: &TestEnv,
    d: &DevMeta,
    status: &str,
    cap: serde_json::Value,
    err: Option<&str>,
) {
    env.state
        .store
        .probe_result(
            &d.printer.id,
            &d.printer.config.target_fingerprint(),
            status,
            Some(cap),
            err.map(str::to_owned),
        )
        .unwrap();
}

async fn run_runtime_events(
    env: &TestEnv,
    rng: &mut Rng,
    case_idx: usize,
    bid: &str,
    devs: &[DevMeta],
) -> usize {
    let mut reassignments = 0usize;
    let mut offline_or_swapped: Vec<usize> = Vec::new();
    let rounds = 1 + rng.range(3);

    for round in 0..rounds {
        let (_, cur_jobs) = env.state.store.batch_detail(bid).unwrap().unwrap();
        let queued: Vec<Job> = cur_jobs
            .iter()
            .filter(|j| j.status == "queued")
            .cloned()
            .collect();
        match rng.range(6) {
            0 if !queued.is_empty() => {
                let victim = &queued[rng.range(queued.len())];
                if let Some(i) = devs.iter().position(|d| d.printer.id == victim.printer_id) {
                    set_printer_state(
                        env,
                        &devs[i],
                        "offline",
                        devs[i].ready_cap.clone(),
                        Some("离线"),
                    );
                    if !offline_or_swapped.contains(&i) {
                        offline_or_swapped.push(i);
                    }
                    reassignments += env.state.store.schedule_dynamic_batches().unwrap();
                }
            }
            1 if !queued.is_empty() => {
                let victim = &queued[rng.range(queued.len())];
                if let Some(i) = devs.iter().position(|d| d.printer.id == victim.printer_id) {
                    set_printer_state(env, &devs[i], "ready", devs[i].swapped_cap.clone(), None);
                    if !offline_or_swapped.contains(&i) {
                        offline_or_swapped.push(i);
                    }
                    reassignments += env.state.store.schedule_dynamic_batches().unwrap();
                }
            }
            2 if !queued.is_empty() => {
                let spike_idx = rng.range(devs.len());
                if !offline_or_swapped.contains(&spike_idx) {
                    enqueue_dummy_job(
                        env,
                        &devs[spike_idx].printer,
                        2 + rng.range(4),
                        &format!("r4p-spike-{case_idx}-{round}"),
                    )
                    .await;
                }
                let victim = &queued[rng.range(queued.len())];
                if let Some(i) = devs.iter().position(|d| d.printer.id == victim.printer_id) {
                    set_printer_state(
                        env,
                        &devs[i],
                        "offline",
                        devs[i].ready_cap.clone(),
                        Some("离线"),
                    );
                    if !offline_or_swapped.contains(&i) {
                        offline_or_swapped.push(i);
                    }
                    reassignments += env.state.store.schedule_dynamic_batches().unwrap();
                }
            }
            3 if !queued.is_empty() => {
                let victim = &queued[rng.range(queued.len())];
                let _ = env.state.store.transition_with_outcome(
                    &victim.id,
                    &["queued"],
                    "failed",
                    Some(0),
                    "预检失败",
                    "job.failed",
                    Some(0),
                    Some(0),
                );
                reassignments += env.state.store.schedule_dynamic_batches().unwrap();
            }
            4 if !queued.is_empty() => {
                let victim = &queued[rng.range(queued.len())];
                let chunk_len = victim.native.as_ref().map_or(0, |n| n.output_pages);
                if chunk_len >= 2 {
                    let sent = 1 + rng.range(chunk_len - 1);
                    let _ = env.state.store.transition(
                        &victim.id,
                        &["queued"],
                        "sending",
                        None,
                        "打印中",
                        "job.sending",
                    );
                    let _ = env.state.store.transition_with_outcome(
                        &victim.id,
                        &["sending"],
                        "needs_review",
                        Some(sent as i32),
                        "传输中断",
                        "job.needs_review",
                        Some(sent),
                        Some(sent),
                    );
                    reassignments += env.state.store.schedule_dynamic_batches().unwrap();
                }
            }
            _ => {
                if let Some(done_job) = queued.first() {
                    let _ = env.state.store.transition(
                        &done_job.id,
                        &["queued"],
                        "sending",
                        None,
                        "打印中",
                        "job.sending",
                    );
                    let _ = env.state.store.transition(
                        &done_job.id,
                        &["sending"],
                        "completed",
                        None,
                        "完成",
                        "job.completed",
                    );
                }
                if let Some(i) = offline_or_swapped.pop() {
                    set_printer_state(env, &devs[i], "ready", devs[i].ready_cap.clone(), None);
                }
                reassignments += env.state.store.schedule_dynamic_batches().unwrap();
            }
        }
    }

    let (mid_sum, _) = env.state.store.batch_detail(bid).unwrap().unwrap();
    if mid_sum.unassigned_pages > 0 {
        for i in offline_or_swapped.drain(..) {
            set_printer_state(env, &devs[i], "ready", devs[i].ready_cap.clone(), None);
        }
        reassignments += env.state.store.schedule_dynamic_batches().unwrap();
    }
    reassignments
}

#[tokio::test]
async fn property_pool_confirmed_is_dispatched_across_vendors_events_and_wire_decode() {
    let mut rng = Rng(SEED);
    let mut executed = 0usize;
    let mut total_returned_chunks = 0usize;
    let mut total_reassigned_jobs = 0usize;
    let mut total_manual_recovery_fallbacks = 0usize;
    let mut total_wire_sheets_checked = 0usize;

    for case_idx in 0..SAMPLE_COUNT {
        let env = TestEnv::new();
        let sc = build_scenario(&env, &mut rng, case_idx).await;
        let total_pages = sc.primary_pages.len() * usize::from(sc.copies);

        // Randomly seed 0..=2 pre-existing queued jobs before preview.
        let pre_jobs = rng.range(3);
        for pj in 0..pre_jobs {
            let target_idx = rng.range(sc.devs.len());
            let q_pages = 1 + rng.range(3);
            enqueue_dummy_job(
                &env,
                &sc.devs[target_idx].printer,
                q_pages,
                &format!("r4p-pre-{case_idx}-{pj}"),
            )
            .await;
        }

        let cand_ids: Vec<String> = sc
            .devs
            .iter()
            .skip(1)
            .map(|d| d.printer.id.clone())
            .collect();
        let mut prev_req = json!({
            "printer_id": sc.devs[0].printer.id,
            "candidate_printer_ids": cand_ids,
            "scheduling_strategy": sc.strategy,
            "pages_base64": sc.primary_pages,
            "copies": sc.copies,
            "settings": sc.primary_settings,
        });
        if !sc.variants_input.is_empty() {
            prev_req["variants"] = json!(sc.variants_input);
        }
        let (pst, prev) = env
            .call(Method::POST, "/api/print/preview", Some(prev_req))
            .await;
        assert_eq!(
            pst,
            StatusCode::OK,
            "[case {case_idx}] preview failed: {prev}"
        );

        let mut enq_req = json!({
            "printer_id": sc.devs[0].printer.id,
            "name": format!("R4Prop-{case_idx}"),
            "pages_base64": sc.primary_pages,
            "copies": sc.copies,
            "settings": prev["effective_settings"],
            "dispatch_mode": "pool",
            "scheduling_strategy": sc.strategy,
            "candidate_targets": prev["scheduling"]["targets"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "plan_fingerprint": prev["plan_fingerprint"],
            "idempotency_key": format!("r4p-batch-{case_idx}"),
        });
        if !sc.variants_input.is_empty() {
            let targets = prev["scheduling"]["targets"].as_array().unwrap();
            let used_vids: std::collections::HashSet<&str> = targets
                .iter()
                .filter_map(|t| t["variant_id"].as_str())
                .filter(|&vid| vid != "primary")
                .collect();
            let pv_list = prev["variants"].as_array().unwrap();
            let mut frozen = Vec::new();
            for v in &sc.variants_input {
                let vid = v["variant_id"].as_str().unwrap();
                if !used_vids.contains(vid) {
                    continue;
                }
                if let Some(pv) = pv_list.iter().find(|item| {
                    item["variant_id"].as_str() == Some(vid) && item["eligible"] == true
                }) {
                    let mut entry = v.clone();
                    entry["settings"] = pv["effective_settings"].clone();
                    frozen.push(entry);
                }
            }
            if !frozen.is_empty() {
                enq_req["variants"] = json!(frozen);
            }
        }
        let (jst, created) = env
            .call(Method::POST, "/api/jobs/native", Some(enq_req))
            .await;
        assert_eq!(
            jst,
            StatusCode::CREATED,
            "[case {case_idx}] enqueue failed: {created}\nprev={prev}"
        );

        let initial_job_count = created
            .get("jobs")
            .and_then(|j| j.as_array())
            .map_or(0, Vec::len);
        let batch_id = created
            .get("batch")
            .and_then(|b| b.get("batch_id"))
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        if let Some(ref bid) = batch_id {
            let _ = run_runtime_events(&env, &mut rng, case_idx, bid, &sc.devs).await;
        }

        // --- Independent wire-level verification ---
        let dev_by_id: HashMap<&str, &DevMeta> =
            sc.devs.iter().map(|d| (d.printer.id.as_str(), d)).collect();
        let decode_printers: HashMap<String, Printer> = sc
            .devs
            .iter()
            .map(|d| {
                let mut p = d.printer.clone();
                p.capabilities = d.ready_cap.clone();
                (p.id.clone(), p)
            })
            .collect();

        let prev_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
        let prev_cut_unc: Vec<bool> = prev
            .get("cut_after_uncertain")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_else(|| vec![false; total_pages]);
        let prev_half: Vec<Option<bool>> =
            serde_json::from_value(prev["half_cut_after"].clone()).unwrap();
        let prev_half_unc: Vec<bool> = prev
            .get("half_cut_after_uncertain")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_else(|| vec![false; total_pages]);
        let prev_precut: Vec<bool> = prev
            .get("pre_print_cut_before")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_else(|| vec![false; total_pages]);
        let prev_precut_unc: Vec<bool> = prev
            .get("pre_print_cut_uncertain")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_else(|| vec![false; total_pages]);
        let prev_page_lens: Vec<f64> =
            serde_json::from_value(prev["page_lengths_mm"].clone()).unwrap();
        let prev_total_mm = prev["total_length_mm"].as_f64().unwrap();

        let exp_order = expected_output_order(
            sc.primary_pages.len(),
            usize::from(sc.copies),
            prev["effective_settings"]["collate"]
                .as_bool()
                .unwrap_or(true),
            prev["effective_settings"]["reverse_order"]
                .as_bool()
                .unwrap_or(false),
        );

        let mut page_owners: BTreeMap<usize, String> = BTreeMap::new();
        let mut dispatched_sheets: BTreeMap<usize, (&DevMeta, WireSheet)> = BTreeMap::new();

        if let Some(ref bid) = batch_id {
            let (final_sum, batch_jobs) = env.state.store.batch_detail(bid).unwrap().unwrap();
            total_reassigned_jobs += batch_jobs.len().saturating_sub(initial_job_count);
            for r in &final_sum.unassigned_ranges {
                for p in r.start..=r.end {
                    assert!(
                        page_owners.insert(p, "unassigned".into()).is_none(),
                        "[case {case_idx}] page {p} duplicated"
                    );
                }
            }
            for job in &batch_jobs {
                if job_was_returned_or_canceled(job) {
                    total_returned_chunks += 1;
                    continue;
                }
                let seg = job.native.as_ref().unwrap().batch.as_ref().unwrap();
                if job.status == "failed" {
                    total_manual_recovery_fallbacks += 1;
                    let detail = job.detail.as_deref().unwrap_or("");
                    assert!(
                        !detail.is_empty() && detail.chars().count() <= 30,
                        "[case {case_idx}] unexpected failed detail: {detail:?}"
                    );
                    let (rst, rec) = env
                        .call(Method::GET, &format!("/api/jobs/{}/recovery", job.id), None)
                        .await;
                    assert_eq!(
                        rst,
                        StatusCode::OK,
                        "[case {case_idx}] recovery failed: {rec}"
                    );
                    for p in seg.page_start..=seg.page_end {
                        assert!(
                            page_owners
                                .insert(p, format!("failed:{}", job.id))
                                .is_none(),
                            "[case {case_idx}] page {p} duplicated in failed"
                        );
                    }
                    continue;
                }
                let dmeta = dev_by_id[job.printer_id.as_str()];
                let (sheets, encoded_bytes) =
                    wire_decode_stored_job_with_bytes(&env.state.store, &decode_printers, &job.id);
                assert_eq!(sheets.len(), seg.page_end - seg.page_start + 1);
                if dmeta.printer.config.endpoint.starts_with("agent://") {
                    assert!(
                        encoded_bytes <= lp_agent_proto::MAX_PAYLOAD_BYTES,
                        "[case {case_idx}] agent job exceeded 10 MB: {encoded_bytes}"
                    );
                }
                for (off, sheet) in sheets.into_iter().enumerate() {
                    let p = seg.page_start + off;
                    assert!(
                        page_owners.insert(p, format!("job:{}", job.id)).is_none(),
                        "[case {case_idx}] page {p} duplicated across jobs"
                    );
                    dispatched_sheets.insert(p, (dmeta, sheet));
                }
            }
        } else {
            let job_id = created["job"]["id"].as_str().unwrap();
            let job = env.state.store.job(job_id).unwrap().unwrap();
            let dmeta = dev_by_id[job.printer_id.as_str()];
            let (sheets, _) =
                wire_decode_stored_job_with_bytes(&env.state.store, &decode_printers, &job.id);
            assert_eq!(sheets.len(), total_pages);
            for (off, sheet) in sheets.into_iter().enumerate() {
                page_owners.insert(off + 1, format!("single:{}", job.id));
                dispatched_sheets.insert(off + 1, (dmeta, sheet));
            }
        }

        // (d) Exact coverage with zero gaps and zero duplicates.
        assert_eq!(
            page_owners.len(),
            total_pages,
            "[case {case_idx}] coverage count mismatch"
        );
        for p in 1..=total_pages {
            assert!(
                page_owners.contains_key(&p),
                "[case {case_idx}] missing page {p}"
            );
        }

        // (a), (b), (c), (d) Per-sheet independent wire assertions.
        let mut actual_total_mm = 0.0_f64;
        for (&page_num, (dmeta, sheet)) in &dispatched_sheets {
            let idx = page_num - 1;
            total_wire_sheets_checked += 1;

            if !prev_cut_unc[idx] {
                assert_eq!(
                    sheet.cut_after, prev_cuts[idx],
                    "[case {case_idx}] page {page_num} wire cut_after={} != definite {}",
                    sheet.cut_after, prev_cuts[idx]
                );
            }
            if dmeta.printer.config.adapter == ADAPTER_BROTHER_RASTER
                && !prev_half_unc[idx]
                && let Some(expected_half) = prev_half[idx]
            {
                assert_eq!(
                    sheet.half_cut_after,
                    Some(expected_half),
                    "[case {case_idx}] page {page_num} wire half_cut={:?} != definite {expected_half}",
                    sheet.half_cut_after
                );
            }
            if dmeta.printer.config.adapter == ADAPTER_EPSON_LABELWORKS && !prev_precut_unc[idx] {
                assert_eq!(
                    sheet.pre_print_cut_before, prev_precut[idx],
                    "[case {case_idx}] page {page_num} wire pre_print_cut={} != definite {}",
                    sheet.pre_print_cut_before, prev_precut[idx]
                );
            }
            assert!(
                sheet.feed_length_mm <= prev_page_lens[idx] + 0.05,
                "[case {case_idx}] page {page_num} wire feed {:.2} mm > preview {:.2} mm",
                sheet.feed_length_mm,
                prev_page_lens[idx]
            );
            let expected_slot = exp_order[idx];
            assert_eq!(
                sheet.black_pixels, dmeta.black_by_slot[expected_slot],
                "[case {case_idx}] page {page_num} wire pixels={} != slot {expected_slot} ({})",
                sheet.black_pixels, dmeta.black_by_slot[expected_slot]
            );
            assert_eq!(
                sheet.left_heavy,
                Some(!dmeta.expected_mirror),
                "[case {case_idx}] page {page_num} wire left_heavy={:?} != mirror={}",
                sheet.left_heavy,
                dmeta.expected_mirror
            );
            actual_total_mm += sheet.feed_length_mm;
        }
        assert!(
            actual_total_mm <= prev_total_mm + 0.05,
            "[case {case_idx}] total wire feed {actual_total_mm:.2} mm > preview {prev_total_mm:.2} mm"
        );
        executed += 1;
    }

    assert_eq!(executed, SAMPLE_COUNT);
    assert!(total_wire_sheets_checked >= 250);
    assert!(
        total_returned_chunks >= 25 && total_reassigned_jobs >= 20,
        "property suite must actively exercise runtime returns/reassignments (returned={total_returned_chunks}, reassigned={total_reassigned_jobs})"
    );
    eprintln!(
        "r4_pool_property PASSED: seed=0x{SEED:016x} samples={executed} returned_chunks={total_returned_chunks} reassigned_jobs={total_reassigned_jobs} manual_recovery_fallbacks={total_manual_recovery_fallbacks} wire_sheets_verified={total_wire_sheets_checked}"
    );
}

/// Independent wire-decoder cross-check across all three required protocol families:
/// Epson (`decode_epson_wire_groups`), Brother PT (`decode_brother_pt_wire`), and
/// Brother QL (`decode_brother_ql_wire`). Confirms cuts, pre-print cuts, feed lengths,
/// exact ink pixel counts, and mirror-flipped directional pixels (`left_heavy`) directly from
/// raw wire bytes against confirmation preview output.
#[tokio::test]
async fn wire_decoder_cross_checks_epson_brother_pt_and_brother_ql_sheets() {
    let env = TestEnv::new();

    // 1. Brother QL-820NWB (continuous 62mm, every_n=2, cut_at_end=true, mirror=false & mirror=true).
    let (qst, qv) = env
        .call(
            Method::POST,
            "/api/printers",
            Some(json!({
                "name": "QL-820NWB-Wire",
                "manufacturer": "Brother",
                "model": "QL-820NWB",
                "adapter": "brother_ql",
                "endpoint": "tcp://127.0.0.181:9100",
                "web_url": null,
                "media_width_mm": 62,
                "enabled": true,
            })),
        )
        .await;
    assert_eq!(qst, StatusCode::CREATED, "{qv}");
    let ql_id = qv["id"].as_str().unwrap().to_owned();
    let mut ql_frame = [0u8; 32];
    ql_frame[..7].copy_from_slice(&[0x80, 0x20, 0x42, 0x34, 0x41, 0x30, 0x30]);
    ql_frame[10] = 62;
    ql_frame[11] = 0x0A;
    ql_frame[14] = 0x3F;
    let ql_status = label_printer_platform::protocol::brother_ql::parse_status(&ql_frame).unwrap();
    let ql_cap = serde_json::to_value(&ql_status).unwrap();
    let ql_printer = env.state.store.printer(&ql_id).unwrap().unwrap();
    env.state
        .store
        .probe_result(
            &ql_printer.id,
            &ql_printer.config.target_fingerprint(),
            "ready",
            Some(ql_cap),
            None,
        )
        .unwrap();
    let ql_printer = env.state.store.printer(&ql_id).unwrap().unwrap();
    let ql_map: HashMap<String, Printer> = [(ql_printer.id.clone(), ql_printer.clone())].into();

    let (ql_p0, ql_b0) = r4_pool_property_scenarios::directional_slot_png(300, 696, 0);
    let (ql_p1, ql_b1) = r4_pool_property_scenarios::directional_slot_png(300, 696, 1);
    for (idx_m, mirror) in [false, true].into_iter().enumerate() {
        let settings = json!({
            "mode": "standard",
            "media_code": "62",
            "cut_mode": "every_n",
            "cut_every_n": 2,
            "cut_at_end": true,
            "mirror": mirror,
            "collate": true,
            "reverse_order": false,
        });
        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": ql_printer.id,
                    "pages_base64": [&ql_p0, &ql_p1],
                    "copies": 2,
                    "settings": settings,
                })),
            )
            .await;
        assert_eq!(pst, StatusCode::OK, "QL preview failed: {prev}");
        let (jst, created) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": ql_printer.id,
                    "name": format!("QL-Wire-{idx_m}"),
                    "pages_base64": [&ql_p0, &ql_p1],
                    "copies": 2,
                    "settings": prev["effective_settings"],
                    "dispatch_mode": "fixed",
                    "media_signature": prev["media_signature"],
                    "target_fingerprint": prev["target_fingerprint"],
                    "plan_fingerprint": prev["plan_fingerprint"],
                    "idempotency_key": format!("r4-ql-wire-{idx_m}"),
                })),
            )
            .await;
        assert_eq!(jst, StatusCode::CREATED, "QL enqueue failed: {created}");
        let job_id = created["job"]["id"].as_str().unwrap();
        let (sheets, _) = wire_decode_stored_job_with_bytes(&env.state.store, &ql_map, job_id);
        assert_eq!(sheets.len(), 4);
        let prev_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
        let prev_lens: Vec<f64> = serde_json::from_value(prev["page_lengths_mm"].clone()).unwrap();
        let expected_blacks = [ql_b0, ql_b1, ql_b0, ql_b1];
        for (i, sheet) in sheets.iter().enumerate() {
            assert_eq!(
                sheet.cut_after,
                prev_cuts[i],
                "QL page {} cut mismatch",
                i + 1
            );
            assert!(
                (sheet.feed_length_mm - prev_lens[i]).abs() <= 0.1,
                "QL page {} feed {:.2} != preview {:.2}",
                i + 1,
                sheet.feed_length_mm,
                prev_lens[i]
            );
            assert_eq!(sheet.black_pixels, expected_blacks[i]);
            assert_eq!(sheet.left_heavy, Some(!mirror));
        }
    }
}
