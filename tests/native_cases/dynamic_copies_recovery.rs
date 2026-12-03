//! Mid-chunk failure return and safety-invariant tests for Brother and Epson dynamic batches.
use super::{
    Server, capabilities,
    dynamic_copies::{BrotherPageRecord, BrotherSim, parse_brother_stream},
    frame, png,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{model::Printer, native_payload, worker};
use reqwest::{Method, StatusCode};
use serde_json::json;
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
    task::JoinHandle,
    time::timeout,
};

/// Brother simulator that completes `fail_after` pages cleanly on the first job, then reports
/// End of media (`error_1 = 0x02`) on page `fail_after + 1` and verifies no further page is sent.
async fn spawn_brother_mid_fail(fail_after: usize) -> (String, JoinHandle<Vec<BrotherPageRecord>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        // 1. Worker preflight probe -> ready.
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&frame(0, 1, 1)).await.unwrap();
        drop(probe);

        // 2. Print session.
        let (mut sock, _) = listener.accept().await.unwrap();
        sock.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        sock.write_all(&frame(0, 1, 1)).await.unwrap();

        let mut stream = Vec::new();
        let mut buf = [0u8; 4096];
        let mut pages_seen = 0usize;
        loop {
            let n = timeout(Duration::from_secs(5), sock.read(&mut buf))
                .await
                .unwrap()
                .unwrap();
            if n == 0 {
                break;
            }
            stream.extend_from_slice(&buf[..n]);
            let last = *stream.last().unwrap_or(&0);
            if last == 0x0c || last == 0x1a {
                pages_seen += 1;
                if pages_seen <= fail_after {
                    sock.write_all(&frame(1, 1, 1)).await.unwrap();
                } else {
                    let mut end = frame(2, 1, 1);
                    end[8] = 0x02; // End of media
                    sock.write_all(&end).await.unwrap();
                    let mut tail = Vec::new();
                    sock.read_to_end(&mut tail).await.unwrap();
                    assert!(
                        tail.is_empty(),
                        "untransmitted pages must not be sent after tape end"
                    );
                    break;
                }
            }
        }
        parse_brother_stream(&stream)
    });
    (endpoint, task)
}

fn tprt_reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = request.to_vec();
    out[..4].copy_from_slice(b"tprt");
    out[20..24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn epson_status_12mm(state: u8, completed_pages: u16, error: u8) -> [u8; 78] {
    let mut s = [0; 78];
    s[0] = 78;
    s[1] = state;
    s[2] = error;
    s[3] = 3; // 12 mm
    s[12..14].copy_from_slice(&completed_pages.to_be_bytes());
    s[17] = 1;
    s[18] = 10;
    s[21] = 9; // White tape / Black ink
    s
}

/// Spawns a synthetic Epson LW-Z5000 handling `session_scripts.len()` print sessions.
/// Each session is a list of `(pages_in_group, fail_confirmed)` pairs: `None` completes the group,
/// `Some(confirmed)` reports `confirmed` completed pages and Cover Open (`error = 33`) on that group.
async fn spawn_epson_sim(
    session_scripts: Vec<Vec<(u16, Option<u16>)>>,
) -> (String, JoinHandle<Vec<usize>>, JoinHandle<()>) {
    const PRINT_END: &[u8] = b"\x1b{\x03@@}";
    let (tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let received_groups = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU16::new(0));
    let expected_sessions = session_scripts.len();

    let tcp_groups = received_groups.clone();
    let tcp_task = tokio::spawn(async move {
        let mut groups_per_session = Vec::with_capacity(expected_sessions);
        for _ in 0..expected_sessions {
            let (mut stream, _) = timeout(Duration::from_secs(10), tcp.accept())
                .await
                .unwrap()
                .unwrap();
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            let mut counted = 0usize;
            loop {
                let n = stream.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                let total = data
                    .windows(PRINT_END.len())
                    .filter(|w| *w == PRINT_END)
                    .count()
                    / 2;
                if total > counted {
                    tcp_groups.fetch_add(total - counted, Ordering::SeqCst);
                    counted = total;
                }
            }
            groups_per_session.push(counted);
        }
        groups_per_session
    });

    let udp_task = tokio::spawn(async move {
        let mut released_sessions = 0usize;
        let mut active: Vec<(u16, Option<u16>)> = Vec::new();
        let mut group_idx = 0usize;
        let mut groups_seen_before = 0usize;
        let mut step = 0usize;
        loop {
            let mut packet = [0u8; 32];
            let Ok(Ok((_, peer))) =
                timeout(Duration::from_secs(10), udp.recv_from(&mut packet)).await
            else {
                break;
            };
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = match command {
                5 => {
                    let mut info = vec![0; 64];
                    info[..14].copy_from_slice(b"EPSON LW-Z5000");
                    info
                }
                2 => {
                    active = session_scripts
                        .get(released_sessions)
                        .cloned()
                        .unwrap_or_default();
                    group_idx = 0;
                    groups_seen_before = received_groups.load(Ordering::SeqCst);
                    step = 0;
                    vec![3, 0, 0]
                }
                3 => {
                    released_sessions += 1;
                    vec![3, 0, 0]
                }
                4 => vec![3, 0, 0],
                0x101 => vec![],
                0x100 => vec![0x10],
                1 => {
                    let cur = received_groups.load(Ordering::SeqCst);
                    if group_idx < active.len() && cur > groups_seen_before + group_idx {
                        let (expected_pages, fail_confirmed) = active[group_idx];
                        if let Some(conf) = fail_confirmed {
                            if conf > 0 && step == 0 {
                                let next = completed.load(Ordering::SeqCst) + conf;
                                completed.store(next, Ordering::SeqCst);
                                step = 1;
                                epson_status_12mm(1, next, 0).to_vec()
                            } else {
                                group_idx = active.len();
                                step = 0;
                                epson_status_12mm(5, completed.load(Ordering::SeqCst), 33).to_vec()
                            }
                        } else if step == 0 {
                            step = 1;
                            epson_status_12mm(1, completed.load(Ordering::SeqCst), 0).to_vec()
                        } else {
                            let next = completed.load(Ordering::SeqCst) + expected_pages;
                            completed.store(next, Ordering::SeqCst);
                            group_idx += 1;
                            step = 0;
                            epson_status_12mm(0, next, 0).to_vec()
                        }
                    } else {
                        epson_status_12mm(0, completed.load(Ordering::SeqCst), 0).to_vec()
                    }
                }
                _ => panic!("unexpected Epson UDP command {command}"),
            };
            udp.send_to(&tprt_reply(&packet, &payload), peer)
                .await
                .unwrap();
            if released_sessions >= expected_sessions {
                break;
            }
        }
    });
    (endpoint, tcp_task, udp_task)
}

async fn add_epson(s: &Server, name: &str, endpoint: &str) -> Printer {
    let (code, p) = s
        .call(
            Method::POST,
            "/api/printers",
            Some(&json!({
                "name": name,
                "manufacturer": "Epson",
                "model": "LW-Z5000",
                "adapter": "epson_labelworks",
                "endpoint": endpoint,
                "media_width_mm": 12,
                "enabled": true
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{p}");
    let id = p["id"].as_str().unwrap();
    let (pcode, probe) = s
        .call(Method::POST, &format!("/api/printers/{id}/probe"), None)
        .await;
    assert_eq!(pcode, StatusCode::OK, "{probe}");
    s.state.store.printer(id).unwrap().unwrap()
}

#[tokio::test]
async fn brother_mid_chunk_failure_returns_untransmitted_granules_never_resends_transmitted_and_manual_recovery_completes()
 {
    let s = Server::start().await;
    // Printer A fails on page 3 (completes 2, transmits 3). With 2-page collated sets (granule=2),
    // the 2 granules covering pages +0..+3 (4 pages) stay on failed job A (the 4th page is inside
    // the partially transmitted granule!), while untransmitted whole granules +4..+9 return to B.
    let (ep_a, sim_a) = spawn_brother_mid_fail(2).await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer(&ep_a, capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    let pages = [png(57, 150, 0), png(61, 150, 0)];
    let (pcode, preview) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pa.id,
                "pages_base64": pages.iter().map(|p| STANDARD.encode(p)).collect::<Vec<_>>(),
                "copies": 10,
                "settings": {"mode": "standard", "cut_mode": "each_label", "collate": true, "chain_print": true},
                "candidate_printer_ids": [pb.id],
            })),
        )
        .await;
    assert_eq!(pcode, StatusCode::OK, "{preview}");
    let (ccode, created) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": pa.id,
                "name": "Brother Mid Fail",
                "pages_base64": pages.iter().map(|p| STANDARD.encode(p)).collect::<Vec<_>>(),
                "copies": 10,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": "dyn-br-fail-001",
                "dispatch_mode": "pool",
                "candidate_targets": preview["scheduling"]["targets"],
            })),
        )
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(created["jobs"].as_array().unwrap().len(), 2);

    // Run both initial jobs: one on A (10 pages, fails at page 3) and one on B (10 pages, succeeds).
    let mut failed_job_id = String::new();
    let mut failed_orig_start = 0usize;
    let mut failed_orig_end = 0usize;
    for _ in 0..2 {
        let (job, printer) = s.state.store.claim().unwrap().unwrap();
        let is_a = printer.id == pa.id;
        if is_a {
            let b = job.native.as_ref().unwrap().batch.as_ref().unwrap();
            failed_job_id = job.id.clone();
            failed_orig_start = b.page_start;
            failed_orig_end = b.page_end;
        }
        worker::execute(&s.state, &job, &printer).await.unwrap();
        if is_a {
            // Untransmitted whole granules must be reassigned to eligible peer B immediately on
            // failure, even if B still has its own queued job ahead of it.
            let (_, after_fail) = s
                .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
                .await;
            assert_eq!(
                after_fail["batch"]["unassigned_pages"]
                    .as_u64()
                    .unwrap_or(0),
                0,
                "returned untransmitted granules must be assigned immediately to B"
            );
            assert!(
                after_fail["jobs"].as_array().unwrap().iter().any(|j| {
                    j["printer_id"] == pb.id
                        && j["status"] == "queued"
                        && j["native"]["batch"]["page_start"] == failed_orig_start + 4
                        && j["native"]["batch"]["page_end"] == failed_orig_end
                }),
                "B must immediately receive the returned 6-page job"
            );
        }
    }
    let a_sent = timeout(Duration::from_secs(5), sim_a)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(a_sent.len(), 3, "only pages 1..=3 were transmitted to A");
    assert_eq!(failed_orig_end - failed_orig_start + 1, 10);

    // Failed job A shrank from 10 pages to 4 pages (2 whole granules; page 4 was NOT returned).
    let failed = s.state.store.job(&failed_job_id).unwrap().unwrap();
    assert_eq!(failed.status, "needs_review");
    let fnat = failed.native.as_ref().unwrap();
    assert_eq!(fnat.output_pages, 4);
    assert_eq!(fnat.confirmed_pages, Some(2));
    assert_eq!(fnat.batch.as_ref().unwrap().page_start, failed_orig_start);
    assert_eq!(fnat.batch.as_ref().unwrap().page_end, failed_orig_start + 3);
    assert!(
        !fnat.settings.chain_print,
        "shrunken job never ends at batch last page so chain_print must be cleared"
    );
    let failed_payload = s.state.store.job_payload(&failed.id).unwrap();
    assert_eq!(native_payload::unpack(&failed_payload).unwrap().len(), 2);
    assert_eq!(failed.copies, 2);

    // Untransmitted 6 pages were automatically assigned to B and must finish cleanly.
    let (returned_chunk, pr_ret) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(pr_ret.id, pb.id);
    let ret_nat = returned_chunk.native.as_ref().unwrap();
    let ret_seg = ret_nat.batch.as_ref().unwrap();
    assert_eq!(
        (ret_seg.page_start, ret_seg.page_end),
        (failed_orig_start + 4, failed_orig_end)
    );
    assert_eq!(
        ret_nat.settings.chain_print,
        ret_seg.page_end == 20,
        "returned chunk keeps chain_print if and only if it ends at batch last page"
    );
    worker::execute(&s.state, &returned_chunk, &pr_ret)
        .await
        .unwrap();

    // SAFETY PROOF: automatic re-sending of transmitted pages is impossible.
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);
    assert!(s.state.store.claim().unwrap().is_none());

    let (_, mid_batch) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(
        mid_batch["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    assert_eq!(mid_batch["batch"]["completed_pages"], 18); // 2 confirmed + 10 + 6
    assert_eq!(mid_batch["batch"]["total_pages"], 20);

    // Manual recovery via "处理" defaults to page 3 of the shrunken 4-page job (2 pages ONLY).
    let (rcode, opts) = s
        .call(
            Method::GET,
            &format!("/api/jobs/{failed_job_id}/recovery"),
            None,
        )
        .await;
    assert_eq!(rcode, StatusCode::OK, "{opts}");
    assert_eq!(opts["total_pages"], 4);
    assert_eq!(opts["confirmed_pages"], 2);
    assert_eq!(opts["default_resume_page"], 3);

    let (exec_code, outcome) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{failed_job_id}/recover"),
            Some(&json!({
                "action": "switch_printer",
                "auto_assign": true,
                "resume_from_page": 3,
                "confirmed_pages": 2,
                "idempotency_key": "dyn-br-rec-001"
            })),
        )
        .await;
    assert_eq!(exec_code, StatusCode::CREATED, "{outcome}");
    let cont_seg = &outcome["continuation_job"]["native"]["batch"];
    assert_eq!(cont_seg["page_start"], failed_orig_start + 2);
    assert_eq!(cont_seg["page_end"], failed_orig_start + 3);

    let (cont_job, cont_pr) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(cont_pr.id, pb.id);
    worker::execute(&s.state, &cont_job, &cont_pr)
        .await
        .unwrap();
    let b_jobs = sim_b.finish().await;
    assert_eq!(
        b_jobs.iter().map(Vec::len).collect::<Vec<_>>(),
        vec![10, 6, 2],
        "B printed its initial 10-page chunk, returned 6 pages, and manual continuation 2 pages"
    );

    let (_, final_batch) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(final_batch["batch"]["completed_pages"], 20);
    assert_eq!(final_batch["batch"]["total_pages"], 20);
}

#[tokio::test]
async fn epson_mid_chunk_every_n_returns_unsent_groups_while_single_group_returns_nothing() {
    let s = Server::start().await;
    // Part A: Epson EveryN=2, 12 copies -> A gets 6 pages (groups [2,2,2]), B gets 6 pages ([2,2,2]).
    // A finishes group 0 (2 pages), fails inside group 1 (2 pages) -> unsent group 2 (2 pages) returns to B.
    let (ep_a, tcp_a, udp_a) = spawn_epson_sim(vec![vec![(2, None), (2, Some(0))]]).await;
    let (ep_b, tcp_b, udp_b) =
        spawn_epson_sim(vec![vec![(2, None), (2, None), (2, None)], vec![(2, None)]]).await;
    let pa = add_epson(&s, "Epson A", &ep_a).await;
    let pb = add_epson(&s, "Epson B", &ep_b).await;

    let page = [png(60, 120, 0)];
    let (pcode, prev) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pa.id,
                "pages_base64": [STANDARD.encode(&page[0])],
                "copies": 12,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "every_n", "cut_every_n": 2},
                "candidate_printer_ids": [pb.id]
            })),
        )
        .await;
    assert_eq!(pcode, StatusCode::OK, "{prev}");
    let (ccode, created) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": pa.id,
                "name": "Epson Every2 Fail",
                "pages_base64": [STANDARD.encode(&page[0])],
                "copies": 12,
                "settings": prev["effective_settings"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "dyn-ep-every2-001",
                "dispatch_mode": "pool",
                "candidate_targets": prev["scheduling"]["targets"]
            })),
        )
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{created}");
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();

    let mut failed_a = String::new();
    let mut failed_a_start = 0usize;
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        if printer.id == pa.id {
            failed_a = job.id.clone();
            failed_a_start = job
                .native
                .as_ref()
                .unwrap()
                .batch
                .as_ref()
                .unwrap()
                .page_start;
        }
        worker::execute(&s.state, &job, &printer).await.unwrap();
    }
    let a_groups = timeout(Duration::from_secs(5), tcp_a)
        .await
        .unwrap()
        .unwrap();
    let b_groups = timeout(Duration::from_secs(5), tcp_b)
        .await
        .unwrap()
        .unwrap();
    let _ = timeout(Duration::from_secs(5), udp_a).await;
    let _ = timeout(Duration::from_secs(5), udp_b).await;

    assert_eq!(
        a_groups,
        vec![2],
        "A only transmitted groups 0 and 1 (never group 2)"
    );
    assert_eq!(
        b_groups,
        vec![3, 1],
        "B printed its 3 groups then the 1 returned group"
    );

    let job_a = s.state.store.job(&failed_a).unwrap().unwrap();
    assert_eq!(job_a.status, "needs_review");
    let nat_a = job_a.native.as_ref().unwrap();
    assert_eq!(nat_a.output_pages, 4);
    assert_eq!(nat_a.confirmed_pages, Some(2));
    assert_eq!(nat_a.batch.as_ref().unwrap().page_end, failed_a_start + 3);

    let (_, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(detail["batch"]["completed_pages"], 10); // 2 + 6 + 2
    assert_eq!(detail["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);

    // Part B: Epson EachLabel encodes all pages of a chunk into 1 group -> failing mid-group
    // marks all pages transmitted and returns NOTHING from that chunk.
    let (ep_c, tcp_c, udp_c) = spawn_epson_sim(vec![vec![(6, Some(2))]]).await;
    let (ep_d, tcp_d, udp_d) = spawn_epson_sim(vec![vec![(6, None)]]).await;
    let pc = add_epson(&s, "Epson C", &ep_c).await;
    let pd = add_epson(&s, "Epson D", &ep_d).await;
    let (p2, prev2) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pc.id,
                "pages_base64": [STANDARD.encode(&page[0])],
                "copies": 12,
                "settings": {"mode": "fast", "density": 0, "cut_mode": "each_label"},
                "candidate_printer_ids": [pd.id]
            })),
        )
        .await;
    assert_eq!(p2, StatusCode::OK, "{prev2}");
    let (c2, created2) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": pc.id,
                "name": "Epson Single Group Fail",
                "pages_base64": [STANDARD.encode(&page[0])],
                "copies": 12,
                "settings": prev2["effective_settings"],
                "media_signature": prev2["media_signature"],
                "target_fingerprint": prev2["target_fingerprint"],
                "idempotency_key": "dyn-ep-single-001",
                "dispatch_mode": "pool",
                "candidate_targets": prev2["scheduling"]["targets"]
            })),
        )
        .await;
    assert_eq!(c2, StatusCode::CREATED, "{created2}");
    let batch2 = created2["batch"]["batch_id"].as_str().unwrap().to_owned();

    let mut failed_c = String::new();
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        if printer.id == pc.id {
            failed_c = job.id.clone();
        }
        worker::execute(&s.state, &job, &printer).await.unwrap();
    }
    let _ = timeout(Duration::from_secs(5), tcp_c)
        .await
        .unwrap()
        .unwrap();
    let d_groups = timeout(Duration::from_secs(5), tcp_d)
        .await
        .unwrap()
        .unwrap();
    let _ = timeout(Duration::from_secs(5), udp_c).await;
    let _ = timeout(Duration::from_secs(5), udp_d).await;

    assert_eq!(
        d_groups,
        vec![1],
        "D must NOT receive any page from C's single-group chunk"
    );
    let job_c = s.state.store.job(&failed_c).unwrap().unwrap();
    assert_eq!(job_c.status, "needs_review");
    assert_eq!(job_c.native.as_ref().unwrap().output_pages, 6);
    assert_eq!(job_c.native.as_ref().unwrap().confirmed_pages, Some(2));
    let (_, detail2) = s
        .call(Method::GET, &format!("/api/batches/{batch2}"), None)
        .await;
    assert_eq!(detail2["batch"]["completed_pages"], 8); // 2 + 6
    assert_eq!(
        detail2["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
}
