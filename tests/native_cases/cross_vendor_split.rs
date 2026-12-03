//! End-to-end tests for cross-vendor multi-variant pools, atomic load-balanced split batches,
//! and manual recovery (retry, switch printer via batch variant, needs_rerender, abandon).
use super::{Server, capabilities, create_body, frame, png};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{model::Printer, worker};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU16, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

fn tprt_reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = request.to_vec();
    out[..4].copy_from_slice(b"tprt");
    out[20..24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn epson_info(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

fn epson_status_12mm_white(state: u8, completed_pages: u16) -> [u8; 78] {
    let mut s = [0; 78];
    s[0] = 78;
    s[1] = state;
    s[3] = 3; // 12 mm
    s[12..14].copy_from_slice(&completed_pages.to_be_bytes());
    s[17] = 1; // TC
    s[18] = 10; // RC
    s[21] = 9; // T8S = White tape / Black ink
    s
}

fn epson_12mm_settings() -> Value {
    json!({"mode": "fast", "density": 0, "cut_mode": "each_label"})
}

async fn add_epson(server: &Server, name: &str, endpoint: &str) -> Printer {
    let body = json!({
        "name": name, "manufacturer": "Epson", "model": "LW-Z5000",
        "adapter": "epson_labelworks", "endpoint": endpoint,
        "web_url": null, "media_width_mm": 12, "enabled": true
    });
    let (code, created) = server
        .call(Method::POST, "/api/printers", Some(&body))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();
    let (probe_code, probed) = server
        .call(Method::POST, &format!("/api/printers/{id}/probe"), None)
        .await;
    assert_eq!(probe_code, StatusCode::OK, "{probed}");
    server.state.store.printer(id).unwrap().unwrap()
}

/// Spawns a synthetic Epson LW-Z5000 simulator on a dynamic loopback `:9100` address that handles
/// arbitrary probes plus `expected_jobs` print sessions (each advancing `completed_pages` by
/// the page count in `job_page_counts`).
async fn spawn_epson_sim(
    job_page_counts: Vec<u16>,
) -> (
    String,
    tokio::task::JoinHandle<Vec<Vec<u8>>>,
    tokio::task::JoinHandle<()>,
) {
    let (tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let received_tcp = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU16::new(0));
    let printing_reads = Arc::new(AtomicUsize::new(0));
    let expected_jobs = job_page_counts.len();

    let tcp_received = received_tcp.clone();
    let tcp_task = tokio::spawn(async move {
        let mut blobs = Vec::with_capacity(expected_jobs);
        for _ in 0..expected_jobs {
            let (mut stream, _) = timeout(Duration::from_secs(10), tcp.accept())
                .await
                .unwrap()
                .unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            let mut signaled = false;
            loop {
                let n = stream.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                if !signaled && data.len() > 32 && data.ends_with(b"\x1b{\x03@@}") {
                    signaled = true;
                    tcp_received.fetch_add(1, Ordering::SeqCst);
                }
            }
            assert!(!data.is_empty(), "Epson TCP job payload must be non-empty");
            if !signaled {
                tcp_received.fetch_add(1, Ordering::SeqCst);
            }
            blobs.push(data);
        }
        blobs
    });

    let udp_task = tokio::spawn(async move {
        let mut released_jobs = 0usize;
        let mut current_job_pages = 0u16;
        let mut tcp_seen_before = 0usize;
        loop {
            let mut packet = [0u8; 32];
            let Ok(Ok((_, peer))) =
                timeout(Duration::from_secs(10), udp.recv_from(&mut packet)).await
            else {
                break;
            };
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = match command {
                5 => epson_info(b"EPSON LW-Z5000"),
                2 => {
                    current_job_pages = *job_page_counts.get(released_jobs).unwrap_or(&0);
                    tcp_seen_before = received_tcp.load(Ordering::SeqCst);
                    printing_reads.store(0, Ordering::SeqCst);
                    vec![3, 0, 0]
                }
                3 => {
                    released_jobs += 1;
                    vec![3, 0, 0]
                }
                4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    let cur_tcp = received_tcp.load(Ordering::SeqCst);
                    if current_job_pages > 0 && cur_tcp > tcp_seen_before {
                        let step = printing_reads.fetch_add(1, Ordering::SeqCst);
                        if step == 0 {
                            epson_status_12mm_white(1, completed.load(Ordering::SeqCst)).to_vec()
                        } else {
                            let next = completed.load(Ordering::SeqCst) + current_job_pages;
                            completed.store(next, Ordering::SeqCst);
                            current_job_pages = 0;
                            epson_status_12mm_white(0, next).to_vec()
                        }
                    } else {
                        epson_status_12mm_white(0, completed.load(Ordering::SeqCst)).to_vec()
                    }
                }
                _ => panic!("unexpected Epson UDP command {command}"),
            };
            udp.send_to(&tprt_reply(&packet, &payload), peer)
                .await
                .unwrap();
            if released_jobs >= expected_jobs {
                break;
            }
        }
    });

    (endpoint, tcp_task, udp_task)
}

#[tokio::test]
async fn multi_variant_preview_validation_and_legacy_compatibility() {
    let s = Server::start().await;
    let brother = s.printer("tcp://127.0.0.1:19501", capabilities(1, 1)).await;
    let (code, created_e) = s
        .call(
            Method::POST,
            "/api/printers",
            Some(&json!({
                "name": "Epson Validation", "manufacturer": "Epson", "model": "LW-Z5000",
                "adapter": "epson_labelworks", "endpoint": "tcp://127.0.0.60:9100",
                "web_url": null, "media_width_mm": 12, "enabled": true
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED);
    let epson = s
        .state
        .store
        .printer(created_e["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    s.set_capability(
        &epson,
        json!({
            "model": "LW-Z5000", "media_width_mm": 12, "media_width_code": 3,
            "media_type": 0, "media_type_name": "Normal", "status": 0, "error": 0,
            "error_remain": 0, "completed_pages": 0, "printing_page": 0, "job_id": 0,
            "tape_color": 9, "ribbon_color": 0, "is_big_roll": false,
            "receive_buffer_bytes": 0, "warning_code": 0,
            "raw_fields": {"TO":0,"TS":0,"T8S":9,"T8O":0,"T8T":0,"T8B":0,"TWS":0,"BR":0},
            "warnings": []
        }),
    );

    let b_page = png(57, 150, 0);
    let e_page = png(60, 120, 0);
    let bad_e_page = png(60, 150, 0); // Wrong height for Epson 12 mm (needs 120)

    // 1. model_and_media rejects extra variants with 400.
    let (code, err) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": brother.id,
                "pages_base64": [STANDARD.encode(&b_page)],
                "candidate_printer_ids": [epson.id],
                "scheduling_strategy": "model_and_media",
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": epson.id,
                    "settings": epson_12mm_settings(),
                    "pages_base64": [STANDARD.encode(&e_page)]
                }]
            })),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{err}");

    // 2. >3 extra variants (exceeds 4-group cap) rejected with 400.
    let too_many: Vec<_> = (1..=4)
        .map(|i| {
            json!({
                "variant_id": format!("v{i}"),
                "representative_printer_id": epson.id,
                "settings": epson_12mm_settings(),
                "pages_base64": [STANDARD.encode(&e_page)]
            })
        })
        .collect();
    let (code, err) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": brother.id,
                "pages_base64": [STANDARD.encode(&b_page)],
                "candidate_printer_ids": [epson.id],
                "scheduling_strategy": "width_and_color",
                "variants": too_many
            })),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{err}");

    // 3. Wrong pixel height on variant marks that variant rejected in preview while Brother stays eligible.
    let (code, prev_bad) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": brother.id,
                "pages_base64": [STANDARD.encode(&b_page)],
                "candidate_printer_ids": [epson.id],
                "scheduling_strategy": "width_and_color",
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": epson.id,
                    "settings": epson_12mm_settings(),
                    "pages_base64": [STANDARD.encode(&bad_e_page)]
                }]
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{prev_bad}");
    assert_eq!(
        prev_bad["scheduling"]["targets"].as_array().unwrap().len(),
        1
    );
    let v_bad = prev_bad["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["variant_id"] == "v1")
        .unwrap();
    assert_eq!(v_bad["eligible"], false);

    // 4. Legacy preview & submit without new fields remains backward compatible.
    let legacy_prev = s
        .preview(&brother, std::slice::from_ref(&b_page), 1, None)
        .await;
    assert!(legacy_prev.get("variants").is_none());
    assert!(legacy_prev.get("split_plan").is_none());
    let legacy_body = create_body(
        &brother,
        std::slice::from_ref(&b_page),
        1,
        &legacy_prev,
        "legacy-compat-check-01",
    );
    let (code, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&legacy_body))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    assert!(created.get("batch").is_none());
}

async fn preview_and_build_split_submit(
    s: &Server,
    brother: &Printer,
    epson: &Printer,
    key: &str,
    source_ref: Option<Value>,
) -> (Value, Value) {
    let b_pages: Vec<Vec<u8>> = (0..6).map(|_| png(57, 150, 0)).collect();
    let e_pages: Vec<Vec<u8>> = (0..6).map(|_| png(60, 120, 0)).collect();
    let b_b64: Vec<String> = b_pages.iter().map(|p| STANDARD.encode(p)).collect();
    let e_b64: Vec<String> = e_pages.iter().map(|p| STANDARD.encode(p)).collect();
    let (code, preview) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": brother.id,
                "pages_base64": b_b64,
                "copies": 1,
                "candidate_printer_ids": [epson.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": epson.id,
                    "settings": epson_12mm_settings(),
                    "pages_base64": e_b64
                }]
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{preview}");
    let epson_effective = preview["variants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["variant_id"] == "v1")
        .unwrap()["effective_settings"]
        .clone();
    let mut submit = create_body(brother, &b_pages, 1, &preview, key);
    submit["dispatch_mode"] = json!("pool");
    submit["scheduling_strategy"] = json!("width_and_color");
    submit["candidate_targets"] = preview["scheduling"]["targets"].clone();
    submit["split"] = json!(true);
    submit["variants"] = json!([{
        "variant_id": "v1",
        "representative_printer_id": epson.id,
        "settings": epson_effective,
        "pages_base64": e_b64
    }]);
    if let Some(src) = source_ref {
        submit["source_ref"] = src;
    }
    (preview, submit)
}

fn spawn_brother_sim(
    listener: TcpListener,
    tape_end_on_page2: bool,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&frame(0, 1, 1)).await.unwrap();
        drop(probe);

        let (mut print, _) = listener.accept().await.unwrap();
        print.read_exact(&mut query).await.unwrap();
        print.write_all(&frame(0, 1, 1)).await.unwrap();
        let mut p1 = vec![0u8; 206 + 33 + 57 * 73];
        print.read_exact(&mut p1).await.unwrap();
        assert_eq!(p1.last(), Some(&0x0c));
        print.write_all(&frame(1, 1, 1)).await.unwrap();
        let mut p2 = vec![0u8; 33 + 57 * 73];
        print.read_exact(&mut p2).await.unwrap();
        assert_eq!(p2.last(), Some(&0x0c));
        if tape_end_on_page2 {
            let mut tape_end = frame(2, 1, 1);
            tape_end[8] = 0x02;
            print.write_all(&tape_end).await.unwrap();
        } else {
            print.write_all(&frame(1, 1, 1)).await.unwrap();
            let mut p3 = vec![0u8; 33 + 57 * 73];
            print.read_exact(&mut p3).await.unwrap();
            assert_eq!(p3.last(), Some(&0x1a));
            print.write_all(&frame(1, 1, 1)).await.unwrap();
        }
    })
}

async fn run_claimed_jobs(s: &Server, count: usize) {
    for _ in 0..count {
        let (job, printer) = s.state.store.claim().unwrap().unwrap();
        timeout(
            Duration::from_secs(15),
            worker::execute(&s.state, &job, &printer),
        )
        .await
        .unwrap()
        .unwrap();
    }
}

#[tokio::test]
async fn cross_vendor_brother_epson_split_batch_prints_six_pages_end_to_end_via_loopback() {
    let brother_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let brother_endpoint = format!("tcp://{}", brother_listener.local_addr().unwrap());
    let (epson_ep, epson_tcp, epson_udp) = spawn_epson_sim(vec![3]).await;

    let s = Server::start().await;
    let brother = s.printer(&brother_endpoint, capabilities(1, 1)).await;
    let epson = add_epson(&s, "Epson Split Z5000", &epson_ep).await;

    let (preview, submit) =
        preview_and_build_split_submit(&s, &brother, &epson, "cross-vendor-split-001", None).await;
    assert_eq!(
        preview["scheduling"]["targets"].as_array().unwrap().len(),
        2
    );
    assert_eq!(preview["variants"].as_array().unwrap().len(), 2);
    let split_segments = preview["split_plan"]["segments"].as_array().unwrap();
    assert_eq!(split_segments.len(), 2);
    assert_eq!(split_segments[0]["page_start"], 1);
    assert_eq!(split_segments[0]["page_end"], 3);
    assert_eq!(split_segments[1]["page_start"], 4);
    assert_eq!(split_segments[1]["page_end"], 6);

    let mut reordered = submit.clone();
    reordered["variants"][0]["settings"]["reverse_order"] = json!(true);
    let (code, _) = s
        .call(Method::POST, "/api/jobs/native", Some(&reordered))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    let (code, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&submit))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    assert_eq!(created["created"], true);
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(created["batch"]["total_pages"], 6);
    assert_eq!(created["batch"]["completed_pages"], 0);

    // Idempotent replay succeeds even if Brother tape changes afterward.
    s.set_capability(&brother, capabilities(1, 6));
    let (replay_code, replay) = s
        .call(Method::POST, "/api/jobs/native", Some(&submit))
        .await;
    assert_eq!(replay_code, StatusCode::OK, "{replay}");
    assert_eq!(replay["created"], false);
    assert_eq!(replay["jobs"].as_array().unwrap().len(), 2);
    // Restore Brother white tape for execution.
    s.set_capability(&brother, capabilities(1, 1));

    let brother_sim = spawn_brother_sim(brother_listener, false);
    run_claimed_jobs(&s, 2).await;
    timeout(Duration::from_secs(5), brother_sim)
        .await
        .unwrap()
        .unwrap();
    let epson_blobs = timeout(Duration::from_secs(5), epson_tcp)
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(5), epson_udp)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(epson_blobs.len(), 1);
    assert!(epson_blobs[0].ends_with(b"\x1b{\x03@@}"));

    let (code, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(code, StatusCode::OK, "{detail}");
    assert_eq!(detail["batch"]["total_pages"], 6);
    assert_eq!(detail["batch"]["completed_pages"], 6);
    assert!(
        detail["batch"]["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|seg| seg["status"] == "completed")
    );
    let (jcode, job_list) = s.call(Method::GET, "/api/jobs", None).await;
    assert_eq!(jcode, StatusCode::OK);
    assert_eq!(job_list["batches"][&batch_id]["completed_pages"], 6);
}

#[tokio::test]
async fn manual_recovery_handles_switch_via_batch_variant_needs_rerender_retry_and_abandon() {
    let brother_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let brother_endpoint = format!("tcp://{}", brother_listener.local_addr().unwrap());
    // Epson handles: 1st job = 3 pages (its own split segment 4-6), 2nd job = 2 pages (switched continuation 2-3).
    let (epson_ep, epson_tcp, epson_udp) = spawn_epson_sim(vec![3, 2]).await;

    let s = Server::start().await;
    let brother = s.printer(&brother_endpoint, capabilities(1, 1)).await;
    let epson = add_epson(&s, "Epson Recovery Z5000", &epson_ep).await;

    // 3rd ready printer with different raster config (180 dpi PT-P750W) NOT uploaded in the batch.
    let (p750_code, p750_created) = s
        .call(
            Method::POST,
            "/api/printers",
            Some(&json!({
                "name": "Brother P750W 180dpi", "manufacturer": "Brother", "model": "PT-P750W",
                "adapter": "brother_raster", "endpoint": "tcp://127.0.0.1:19510",
                "web_url": null, "media_width_mm": 12, "enabled": true
            })),
        )
        .await;
    assert_eq!(p750_code, StatusCode::CREATED);
    let p750 = s
        .state
        .store
        .printer(p750_created["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let mut p750_cap = capabilities(1, 1);
    p750_cap["model_code"] = json!(0x68);
    s.set_capability(&p750, p750_cap);

    let (_, submit) = preview_and_build_split_submit(
        &s,
        &brother,
        &epson,
        "recovery-split-001",
        Some(json!({"draft_id": "draft-123", "source_kind": "editor"})),
    )
    .await;
    let (code, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&submit))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    let brother_job = created["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["printer_id"] == brother.id)
        .unwrap();
    let brother_job_id = brother_job["id"].as_str().unwrap().to_owned();
    let brother_seg_start = brother_job["native"]["batch"]["page_start"]
        .as_u64()
        .unwrap();
    let brother_seg_end = brother_job["native"]["batch"]["page_end"].as_u64().unwrap();

    // Brother completes page 1 then reports End-of-media (0x02) on page 2 -> needs_review (1/3).
    let brother_sim = spawn_brother_sim(brother_listener, true);
    run_claimed_jobs(&s, 2).await;
    timeout(Duration::from_secs(5), brother_sim)
        .await
        .unwrap()
        .unwrap();

    // Inspect recovery options for failed Brother segment.
    let (code, rec) = s
        .call(
            Method::GET,
            &format!("/api/jobs/{brother_job_id}/recovery"),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert_eq!(rec["total_pages"], 3);
    assert_eq!(rec["confirmed_pages"], 1);
    assert_eq!(rec["default_resume_page"], 2);
    assert_eq!(rec["original_printer"]["can_retry"], false);
    assert_eq!(rec["batch"]["completed_pages"], 4); // 1 on Brother + 3 on Epson
    assert_eq!(rec["source_ref"]["draft_id"], "draft-123");

    let epson_cand = rec["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == epson.id)
        .unwrap();
    assert_eq!(epson_cand["eligible"], true);
    assert_eq!(epson_cand["reuse_mode"], "batch_variant");
    assert_eq!(epson_cand["variant_id"], "v1");

    let p750_cand = rec["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == p750.id)
        .unwrap();
    assert_eq!(p750_cand["eligible"], false);
    assert_eq!(p750_cand["reuse_mode"], "needs_rerender");
    assert_eq!(p750_cand["needs_rerender"], true);

    // Attempting switch_printer to PT-P750W (needs_rerender) is rejected with 409.
    let (bad_sw, _) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{brother_job_id}/recover"),
            Some(&json!({
                "action": "switch_printer",
                "target_printer_id": p750.id,
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "switch-p750-rejected"
            })),
        )
        .await;
    assert_eq!(bad_sw, StatusCode::CONFLICT);

    // Switch remaining pages (2-3) onto Epson using stored batch variant!
    let switch_body = json!({
        "action": "switch_printer",
        "target_printer_id": epson.id,
        "target_fingerprint": epson_cand["target_fingerprint"],
        "media_signature": epson_cand["media_signature"],
        "resume_from_page": 2,
        "confirmed_pages": 1,
        "note": "切至 Epson 续打剩余 2 张",
        "idempotency_key": "switch-epson-001"
    });
    let (sw_code, switched) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{brother_job_id}/recover"),
            Some(&switch_body),
        )
        .await;
    assert_eq!(sw_code, StatusCode::CREATED, "{switched}");
    assert_eq!(switched["created"], true);
    assert_eq!(
        switched["original_job"]["native"]["recovery"]["handled_action"],
        "switch_printer"
    );
    assert_eq!(switched["continuation_job"]["printer_id"], epson.id);
    assert_eq!(switched["continuation_job"]["native"]["output_pages"], 2);
    assert_eq!(
        switched["continuation_job"]["native"]["batch"]["page_start"],
        brother_seg_start + 1
    );
    assert_eq!(
        switched["continuation_job"]["native"]["batch"]["page_end"],
        brother_seg_end
    );

    // Replay switch_printer with same key -> 200 OK, created: false.
    let (rep_code, rep) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{brother_job_id}/recover"),
            Some(&switch_body),
        )
        .await;
    assert_eq!(rep_code, StatusCode::OK, "{rep}");
    assert_eq!(rep["created"], false);
    assert_eq!(
        rep["continuation_job"]["id"],
        switched["continuation_job"]["id"]
    );

    // Execute continuation job on Epson simulator -> batch reaches 6/6!
    let (cont_job, cont_printer) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(cont_printer.id, epson.id);
    timeout(
        Duration::from_secs(15),
        worker::execute(&s.state, &cont_job, &cont_printer),
    )
    .await
    .unwrap()
    .unwrap();
    let epson_blobs = timeout(Duration::from_secs(5), epson_tcp)
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(5), epson_udp)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(epson_blobs.len(), 2);

    let (_, final_batch) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(final_batch["batch"]["completed_pages"], 6);
    assert_eq!(final_batch["batch"]["total_pages"], 6);

    // Test retry and abandon on standalone failed/needs_review jobs on Brother (restored to ready).
    s.set_capability(&brother, capabilities(1, 1));
    let two_pages = vec![png(57, 150, 0), png(57, 150, 0)];
    let prev2 = s.preview(&brother, &two_pages, 1, None).await;
    let body_retry = create_body(&brother, &two_pages, 1, &prev2, "retry-src-001");
    let (_, created_r) = s
        .call(Method::POST, "/api/jobs/native", Some(&body_retry))
        .await;
    let retry_id = created_r["job"]["id"].as_str().unwrap().to_owned();
    assert_eq!(s.state.store.claim().unwrap().unwrap().0.id, retry_id);
    s.state
        .store
        .transition_with_confirmed(
            &retry_id,
            &["sending"],
            "failed",
            None,
            "舱盖未关",
            "test.prestart",
            Some(0),
        )
        .unwrap();
    let (rcode, retried) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{retry_id}/recover"),
            Some(&json!({
                "action": "retry",
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "retry-cont-001"
            })),
        )
        .await;
    assert_eq!(rcode, StatusCode::CREATED, "{retried}");
    assert_eq!(retried["continuation_job"]["printer_id"], brother.id);
    assert_eq!(retried["continuation_job"]["native"]["output_pages"], 1);
    let cont_retry_id = retried["continuation_job"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Transition the continuation job to needs_review and abandon it; verify idempotent replay too.
    assert_eq!(s.state.store.claim().unwrap().unwrap().0.id, cont_retry_id);
    s.state
        .store
        .transition_with_confirmed(
            &cont_retry_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "test.mid",
            Some(0),
        )
        .unwrap();
    let abandon_body = json!({
        "action": "abandon",
        "confirmed_pages": 0,
        "note": "人工放弃",
        "idempotency_key": "abandon-job-001"
    });
    let (acode, abandoned) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{cont_retry_id}/recover"),
            Some(&abandon_body),
        )
        .await;
    assert_eq!(acode, StatusCode::OK, "{abandoned}");
    assert_eq!(
        abandoned["original_job"]["native"]["recovery"]["handled_action"],
        "abandon"
    );
    let (acode2, _) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{cont_retry_id}/recover"),
            Some(&abandon_body),
        )
        .await;
    assert_eq!(acode2, StatusCode::OK);

    // Verify audit log captured split, switch, retry, and abandon events.
    let (_, audits) = s.call(Method::GET, "/api/audit?limit=100", None).await;
    let actions: Vec<&str> = audits["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["action"].as_str())
        .collect();
    assert!(actions.contains(&"batch.split_queued"), "{actions:?}");
    assert!(actions.contains(&"job.recovery_switch"), "{actions:?}");
    assert!(actions.contains(&"job.recovery_retry"), "{actions:?}");
    assert!(actions.contains(&"job.recovery_abandoned"), "{actions:?}");
}
