//! Offline-reclaim, waiting-state, server-restart, idempotent-replay, and cancel/abandon tests
//! for instant whole-copy pool distribution.
use super::{Server, capabilities, dynamic_copies::BrotherSim, png};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{
    model::{Printer, PrinterInput},
    native_payload, print_profiles,
    print_settings::{NativeJob, PrintMode, PrintSettings},
    scheduling::{SchedulingStrategy, Target},
    store::{SplitEnqueueRequest, Store},
    worker,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

#[tokio::test]
async fn queued_job_on_offline_printer_reassigns_immediately_to_peer() {
    let s = Server::start().await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer("tcp://127.0.0.1:19520", capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    let pages = [png(57, 150, 0)];
    let (_, preview) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pa.id,
                "pages_base64": [STANDARD.encode(&pages[0])],
                "copies": 10,
                "candidate_printer_ids": [pb.id]
            })),
        )
        .await;
    let (ccode, created) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": pa.id,
                "name": "Offline Reclaim",
                "pages_base64": [STANDARD.encode(&pages[0])],
                "copies": 10,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": "dyn-offline-001",
                "dispatch_mode": "pool",
                "candidate_targets": preview["scheduling"]["targets"]
            })),
        )
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    let job_a_id = created["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["printer_id"] == pa.id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Printer A goes offline before its queued job is ever claimed -> immediately reassigned to B
    // even while B already holds its own queued job.
    s.state
        .store
        .probe_result(
            &pa.id,
            &pa.config.target_fingerprint(),
            "offline",
            None,
            Some("连接超时".into()),
        )
        .unwrap();

    let returned = s.state.store.job(&job_a_id).unwrap().unwrap();
    assert_eq!(returned.status, "canceled");
    assert_eq!(
        returned
            .native
            .as_ref()
            .and_then(|n| n.recovery.as_ref())
            .and_then(|r| r.handled_action.as_deref()),
        Some("returned")
    );

    let (_, immediate) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(
        immediate["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0,
        "returned pages must be reassigned immediately to eligible peer B"
    );
    let queued_on_b: Vec<_> = immediate["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|j| j["printer_id"] == pb.id && j["status"] == "queued")
        .collect();
    assert_eq!(queued_on_b.len(), 2);

    // B prints both queued jobs without preflight reclaiming the second one while the first sends.
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        assert_eq!(printer.id, pb.id);
        worker::execute(&s.state, &job, &printer).await.unwrap();
    }
    let b_jobs = sim_b.finish().await;
    assert_eq!(b_jobs.iter().map(Vec::len).collect::<Vec<_>>(), vec![5, 5]);

    let (_, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(detail["batch"]["completed_pages"], 10);
    assert_eq!(detail["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);
    assert_eq!(
        detail["batch"]["segments"].as_array().unwrap().len(),
        3,
        "only the original returned job and B's two completed jobs should exist"
    );

    let audits = s.state.store.audits(&Default::default()).unwrap();
    assert!(
        audits["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["action"] == "batch.chunk_returned" && a["subject"] == job_a_id),
        "audit log must record returned queued job"
    );
}

#[tokio::test]
async fn no_eligible_printer_waits_and_assigns_immediately_when_one_becomes_eligible() {
    let s = Server::start().await;
    let sim_a = BrotherSim::spawn().await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer(&sim_a.endpoint, capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    let pages = [png(57, 150, 0)];
    let (_, preview) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pa.id,
                "pages_base64": [STANDARD.encode(&pages[0])],
                "copies": 100,
                "candidate_printer_ids": [pb.id]
            })),
        )
        .await;
    let (ccode, created) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": pa.id,
                "name": "Wait For Eligible",
                "pages_base64": [STANDARD.encode(&pages[0])],
                "copies": 100,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": "dyn-wait-eligible-001",
                "dispatch_mode": "pool",
                "candidate_targets": preview["scheduling"]["targets"]
            })),
        )
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(
        created["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );

    // Claim the first job (leaving one printer sending = ineligible, the other queued), then take
    // the queued printer offline so NO printer of the batch is eligible.
    let (sending_job, sending_printer) = s.state.store.claim().unwrap().unwrap();
    let offline_printer = if sending_printer.id == pa.id {
        &pb
    } else {
        &pa
    };
    s.state
        .store
        .probe_result(
            &offline_printer.id,
            &offline_printer.config.target_fingerprint(),
            "offline",
            None,
            Some("离线".into()),
        )
        .unwrap();

    // Returned 50 pages must wait because no printer is eligible.
    let (_, waiting_detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(waiting_detail["batch"]["unassigned_pages"], 50);
    let (_, jobs_res) = s.call(Method::GET, "/api/jobs", None).await;
    let waiting = jobs_res["waiting_batches"].as_array().unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0]["batch_id"], batch_id);
    assert_eq!(waiting[0]["unassigned_pages"], 50);
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);

    // As soon as the sending printer completes its job and becomes eligible again, all 50 waiting
    // pages are assigned immediately in one step.
    worker::execute(&s.state, &sending_job, &sending_printer)
        .await
        .unwrap();
    let (_, assigned_detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(
        assigned_detail["batch"]["unassigned_pages"]
            .as_u64()
            .unwrap_or(0),
        0
    );
    let (_, jobs_after) = s.call(Method::GET, "/api/jobs", None).await;
    assert!(jobs_after.get("waiting_batches").is_none());

    // Take that printer offline too so the 50 pages wait again with BOTH printers offline, then
    // bring the first offline printer back online -> immediately assigned on ready probe.
    s.state
        .store
        .probe_result(
            &sending_printer.id,
            &sending_printer.config.target_fingerprint(),
            "offline",
            None,
            Some("离线".into()),
        )
        .unwrap();
    let (_, waiting_again) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(waiting_again["batch"]["unassigned_pages"], 50);

    s.state
        .store
        .probe_result(
            &offline_printer.id,
            &offline_printer.config.target_fingerprint(),
            "ready",
            Some(capabilities(1, 1)),
            None,
        )
        .unwrap();
    let (claimed, assigned_printer) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(assigned_printer.id, offline_printer.id);
    assert_eq!(claimed.native.as_ref().unwrap().output_pages, 50);
    worker::execute(&s.state, &claimed, &assigned_printer)
        .await
        .unwrap();

    let (_, done) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(done["batch"]["completed_pages"], 100);
    assert_eq!(done["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);

    let _ = sim_a.finish().await;
    let _ = sim_b.finish().await;
}

#[tokio::test]
async fn server_restart_mid_batch_resumes_unassigned_without_duplicating_sending_jobs() {
    let dir = std::env::temp_dir().join(format!("lpp-dyn-restart-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("store.sqlite");

    let add_ready = |store: &Store, name: &str, port: u16| -> Printer {
        let p = store
            .add_printer(PrinterInput {
                name: name.into(),
                manufacturer: "Brother".into(),
                model: "PT-P950NW".into(),
                location: "Lab".into(),
                adapter: "brother_raster".into(),
                endpoint: format!("tcp://127.0.0.1:{port}"),
                web_url: None,
                media_width_mm: Some(12),
                enabled: true,
            })
            .unwrap();
        store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "ready",
                Some(capabilities(1, 1)),
                None,
            )
            .unwrap();
        store.printer(&p.id).unwrap().unwrap()
    };

    let (batch_id, j1_id, j2_id, pc_id) = {
        let store = Store::open(&db_path).unwrap();
        let pa = add_ready(&store, "Restart A", 19531);
        let pb = add_ready(&store, "Restart B", 19532);
        let pc = add_ready(&store, "Restart C", 19533);
        store
            .probe_result(
                &pc.id,
                &pc.config.target_fingerprint(),
                "offline",
                None,
                Some("维护中".into()),
            )
            .unwrap();

        let page = png(57, 150, 0);
        let payload = native_payload::pack(std::slice::from_ref(&page)).unwrap();
        let settings = PrintSettings {
            mode: PrintMode::Standard,
            ..Default::default()
        };
        let profile = print_profiles::profile(&pa, &settings).unwrap();
        let sig = print_profiles::media_signature(&pa).unwrap().unwrap();
        let targets = vec![
            Target {
                printer_id: pa.id.clone(),
                target_fingerprint: pa.config.target_fingerprint(),
                media_signature: sig.clone(),
                variant_id: None,
            },
            Target {
                printer_id: pb.id.clone(),
                target_fingerprint: pb.config.target_fingerprint(),
                media_signature: sig.clone(),
                variant_id: None,
            },
            Target {
                printer_id: pc.id.clone(),
                target_fingerprint: pc.config.target_fingerprint(),
                media_signature: sig.clone(),
                variant_id: None,
            },
        ];
        let tpl = label_printer_platform::model::Job {
            id: uuid::Uuid::new_v4().to_string(),
            printer_id: pa.id.clone(),
            name: "Restart Batch".into(),
            document_format: native_payload::MIME.into(),
            copies: 60,
            status: "queued".into(),
            created_at: label_printer_platform::model::now(),
            updated_at: label_printer_platform::model::now(),
            remote_job_id: None,
            detail: None,
            payload_sha256: label_printer_platform::model::digest_hex(&payload),
            payload_bytes: payload.len(),
            target_fingerprint: pa.config.target_fingerprint(),
            recovery: None,
            native: Some(NativeJob {
                settings,
                source_pages: 1,
                output_pages: 60,
                codec_version: 1,
                media_signature: Some(sig),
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
        let res = store
            .enqueue_native_pool_dynamic(SplitEnqueueRequest {
                job_template: tpl,
                primary_pages: vec![page],
                primary_payload: payload,
                primary_profile: profile,
                variants: vec![],
                idempotency_key: "dyn-restart-001".into(),
                fingerprint: "fp-restart-001".into(),
                targets,
                strategy: SchedulingStrategy::ModelAndMedia,
                split: false,
                expected_plan_fingerprint: None,
            })
            .unwrap()
            .unwrap();
        let bid = res.batch.unwrap().batch_id;
        // Both online printers take 30 pages each at submission; claim both into `sending`.
        let (c1, _) = store.claim().unwrap().unwrap();
        let (c2, _) = store.claim().unwrap().unwrap();
        assert!(store.claim().unwrap().is_none());
        // Second job (31..=60) fails after transmitting 20 pages while first (1..=30) is still
        // sending and C is offline -> 51..=60 waits in unassigned_ranges across the crash.
        let (sending_first, failing_second) = if c1
            .native
            .as_ref()
            .unwrap()
            .batch
            .as_ref()
            .unwrap()
            .page_start
            == 1
        {
            (c1, c2)
        } else {
            (c2, c1)
        };
        store
            .transition_with_outcome(
                &failing_second.id,
                &["sending"],
                "needs_review",
                None,
                "缺纸",
                "job.uncertain",
                Some(20),
                Some(20),
            )
            .unwrap();
        (bid, sending_first.id, failing_second.id, pc.id)
    };

    // Re-open Store from disk (simulates crash + restart).
    let reopened = Store::open(&db_path).unwrap();
    assert_eq!(
        reopened.job(&j1_id).unwrap().unwrap().status,
        "needs_review"
    );
    assert_eq!(
        reopened.job(&j2_id).unwrap().unwrap().status,
        "needs_review"
    );
    let (before_sum, _) = reopened.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(
        before_sum.unassigned_pages, 10,
        "sending job quarantined on restart must NOT be returned"
    );

    // Bring printer C back online -> C automatically takes only 51..=60 with zero duplicates.
    let pc = reopened.printer(&pc_id).unwrap().unwrap();
    reopened
        .probe_result(
            &pc.id,
            &pc.config.target_fingerprint(),
            "ready",
            Some(capabilities(1, 1)),
            None,
        )
        .unwrap();
    let (c3, p3) = reopened.claim().unwrap().unwrap();
    assert_eq!(p3.id, pc_id);
    let seg3 = c3.native.as_ref().unwrap().batch.as_ref().unwrap();
    assert_eq!((seg3.page_start, seg3.page_end), (51, 60));
    assert!(reopened.claim().unwrap().is_none());

    let (after_sum, _) = reopened.batch_detail(&batch_id).unwrap().unwrap();
    assert_eq!(after_sum.unassigned_pages, 0);
    assert_eq!(after_sum.segments.len(), 3);

    drop(reopened);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn replay_returns_same_batch_and_cancel_or_abandon_stops_remainder_with_no_orphans() {
    let s = Server::start().await;
    let pa = s.printer("tcp://127.0.0.1:19540", capabilities(1, 1)).await;
    let pb = s.printer("tcp://127.0.0.1:19541", capabilities(1, 1)).await;
    let page = [png(57, 150, 0)];

    let preview_and_body = |key: &str, preview: &Value| {
        json!({
            "printer_id": pa.id,
            "name": format!("Stop Test {key}"),
            "pages_base64": [STANDARD.encode(&page[0])],
            "copies": 100,
            "settings": preview["effective_settings"],
            "media_signature": preview["media_signature"],
            "target_fingerprint": preview["target_fingerprint"],
            "idempotency_key": key,
            "dispatch_mode": "pool",
            "candidate_targets": preview["scheduling"]["targets"]
        })
    };
    let (_, prev) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pa.id,
                "pages_base64": [STANDARD.encode(&page[0])],
                "copies": 100,
                "candidate_printer_ids": [pb.id]
            })),
        )
        .await;

    // 1. Replay returns the exact same batch and jobs; batch cancel stops queued jobs + remainder.
    let body1 = preview_and_body("dyn-cancel-batch-001", &prev);
    let (c1, created1) = s.call(Method::POST, "/api/jobs/native", Some(&body1)).await;
    assert_eq!(c1, StatusCode::CREATED, "{created1}");
    let batch1 = created1["batch"]["batch_id"].as_str().unwrap().to_owned();
    let (rc1, replay1) = s.call(Method::POST, "/api/jobs/native", Some(&body1)).await;
    assert_eq!(rc1, StatusCode::OK, "{replay1}");
    assert_eq!(replay1["created"], false);
    assert_eq!(replay1["batch"]["batch_id"], batch1);
    assert_eq!(replay1["jobs"].as_array().unwrap().len(), 2);

    let (cc, canceled1) = s
        .call(Method::POST, &format!("/api/batches/{batch1}/cancel"), None)
        .await;
    assert_eq!(cc, StatusCode::OK, "{canceled1}");
    assert_eq!(
        canceled1["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    assert_eq!(canceled1["batch"]["canceled"], true);
    assert!(
        canceled1["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|j| j["status"] == "canceled")
    );
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);
    assert!(s.state.store.claim().unwrap().is_none());
    // Canceling a second time is idempotent.
    assert_eq!(
        s.call(Method::POST, &format!("/api/batches/{batch1}/cancel"), None)
            .await
            .0,
        StatusCode::OK
    );

    // 2. Canceling a queued job of a batch that has waiting unassigned pages drops the remainder.
    let seed_prev = s.preview(&pa, &page, 1, None).await;
    let seed_body = super::create_body(&pa, &page, 1, &seed_prev, "dyn-cancel-seed-a");
    let (scode, seed_created) = s
        .call(Method::POST, "/api/jobs/native", Some(&seed_body))
        .await;
    assert_eq!(scode, StatusCode::CREATED, "{seed_created}");
    let seed_id = seed_created["job"]["id"].as_str().unwrap().to_owned();

    let body2 = preview_and_body("dyn-cancel-job-001", &prev);
    let (c2, created2) = s.call(Method::POST, "/api/jobs/native", Some(&body2)).await;
    assert_eq!(c2, StatusCode::CREATED, "{created2}");
    let batch2 = created2["batch"]["batch_id"].as_str().unwrap().to_owned();
    let j2_a = created2["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["printer_id"] == pa.id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Claim the seed job on A (`sending`), then take B offline so B's job waits unassigned while
    // A's batch job stays queued behind the seed job.
    let (claimed_seed, _) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(claimed_seed.id, seed_id);
    s.state
        .store
        .probe_result(
            &pb.id,
            &pb.config.target_fingerprint(),
            "offline",
            None,
            Some("离线".into()),
        )
        .unwrap();
    let (_, b2_wait) = s
        .call(Method::GET, &format!("/api/batches/{batch2}"), None)
        .await;
    assert!(b2_wait["batch"]["unassigned_pages"].as_u64().unwrap_or(0) > 0);
    assert_eq!(
        s.call(Method::POST, &format!("/api/jobs/{j2_a}/cancel"), None)
            .await
            .0,
        StatusCode::OK
    );
    let (_, b2_after) = s
        .call(Method::GET, &format!("/api/batches/{batch2}"), None)
        .await;
    assert_eq!(
        b2_after["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    assert_eq!(b2_after["batch"]["canceled"], true);
    s.state
        .store
        .transition(
            &seed_id,
            &["sending"],
            "completed",
            None,
            "done",
            "test.done",
        )
        .unwrap();
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);
    assert!(s.state.store.claim().unwrap().is_none());

    // 3. Abandoning the last remaining job of a batch drops its unassigned remainder.
    // Printer B is still offline; submitting 100 copies assigns all 100 to A. When A fails after
    // transmitting 5 pages, 6..=100 (95 pages) return and wait with no eligible printer.
    let body3 = preview_and_body("dyn-abandon-001", &prev);
    let (c3, created3) = s.call(Method::POST, "/api/jobs/native", Some(&body3)).await;
    assert_eq!(c3, StatusCode::CREATED, "{created3}");
    let batch3 = created3["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(created3["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(
        created3["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    let j3 = created3["jobs"][0]["id"].as_str().unwrap();
    let (claimed3, _) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(claimed3.id, j3);
    s.state
        .store
        .transition_with_outcome(
            j3,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "test.fail",
            Some(5),
            Some(5),
        )
        .unwrap();
    let (_, b3_wait) = s
        .call(Method::GET, &format!("/api/batches/{batch3}"), None)
        .await;
    assert_eq!(b3_wait["batch"]["unassigned_pages"], 95);

    let (ac, ab_res) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{j3}/recover"),
            Some(&json!({
                "action": "abandon",
                "confirmed_pages": 5,
                "idempotency_key": "dyn-abandon-exec-001"
            })),
        )
        .await;
    assert_eq!(ac, StatusCode::OK, "{ab_res}");
    assert_eq!(ab_res["batch"]["batch_id"], batch3);
    assert_eq!(ab_res["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);
    assert_eq!(ab_res["batch"]["canceled"], true);
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);
    assert!(s.state.store.claim().unwrap().is_none());
}
