//! End-to-end tests for instant whole-copy multi-printer distribution, cut alignment, and chain_print.
use super::{Server, capabilities, frame, png};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{model::Printer, worker};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Mutex,
    task::JoinHandle,
    time::timeout,
};

#[derive(Debug, Clone)]
pub(super) struct BrotherPageRecord {
    pub width: u32,
    pub auto_cut: bool,
    pub chain: bool,
    pub cut_every: u8,
}

/// Parses each page's `(width, auto_cut, chain, cut_every)` from a recorded Brother PT-P950NW job stream.
pub(super) fn parse_brother_stream(bytes: &[u8]) -> Vec<BrotherPageRecord> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut auto_cut = false;
    let mut chain = false;
    let mut cut_every = 1u8;
    let mut width = 0u32;
    while i < bytes.len() {
        if i + 4 <= bytes.len() && bytes[i..i + 3] == [0x1b, 0x69, 0x4d] {
            auto_cut = bytes[i + 3] & 0x40 != 0;
            i += 4;
        } else if i + 4 <= bytes.len() && bytes[i..i + 3] == [0x1b, 0x69, 0x4b] {
            chain = bytes[i + 3] & 0x08 == 0;
            i += 4;
        } else if i + 4 <= bytes.len() && bytes[i..i + 3] == [0x1b, 0x69, 0x41] {
            cut_every = bytes[i + 3];
            i += 4;
        } else if i + 13 <= bytes.len() && bytes[i..i + 3] == [0x1b, 0x69, 0x7a] {
            width = u32::from_le_bytes(bytes[i + 7..i + 11].try_into().unwrap());
            i += 13;
        } else if i + 3 <= bytes.len() && bytes[i] == 0x47 {
            let len = u16::from_le_bytes([bytes[i + 1], bytes[i + 2]]) as usize;
            i += 3 + len;
        } else if bytes[i] == 0x0c || bytes[i] == 0x1a {
            out.push(BrotherPageRecord {
                width,
                auto_cut,
                chain,
                cut_every,
            });
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Computes the physical per-page full-cut vector executed by Brother hardware for one job stream.
pub(super) fn brother_job_cuts(pages: &[BrotherPageRecord]) -> Vec<bool> {
    let n = pages.len();
    pages
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let is_last = i + 1 == n;
            if is_last {
                !p.chain
            } else if !p.auto_cut {
                false
            } else if p.cut_every <= 1 {
                true
            } else {
                (i + 1) % usize::from(p.cut_every) == 0
            }
        })
        .collect()
}

/// Reusable synthetic Brother PT-P950NW TCP printer that answers probes and prints arbitrary
/// numbers of jobs until `stop` is raised.
pub(super) struct BrotherSim {
    pub endpoint: String,
    pub jobs: Arc<Mutex<Vec<Vec<BrotherPageRecord>>>>,
    stop: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

impl BrotherSim {
    pub(super) async fn spawn() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
        let jobs = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let jobs_bg = jobs.clone();
        let stop_bg = stop.clone();
        let task = tokio::spawn(async move {
            loop {
                if stop_bg.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(Ok((mut sock, _))) =
                    timeout(Duration::from_millis(50), listener.accept()).await
                else {
                    continue;
                };
                let mut query = [0u8; 3];
                if sock.read_exact(&mut query).await.is_err() {
                    continue;
                }
                assert_eq!(query, [0x1b, 0x69, 0x53]);
                if sock.write_all(&frame(0, 1, 1)).await.is_err() {
                    continue;
                }
                // Check whether the client closes (probe) or starts sending print pages.
                let mut stream = Vec::new();
                let mut buf = [0u8; 4096];
                let mut in_job = false;
                loop {
                    let n = match timeout(Duration::from_secs(5), sock.read(&mut buf)).await {
                        Ok(Ok(0)) | Err(_) => break,
                        Ok(Ok(n)) => n,
                        Ok(Err(_)) => break,
                    };
                    in_job = true;
                    stream.extend_from_slice(&buf[..n]);
                    let last = *stream.last().unwrap_or(&0);
                    if last == 0x0c || last == 0x1a {
                        if sock.write_all(&frame(1, 1, 1)).await.is_err() {
                            break;
                        }
                        if last == 0x1a {
                            break;
                        }
                    }
                }
                if in_job {
                    let parsed = parse_brother_stream(&stream);
                    if !parsed.is_empty() {
                        jobs_bg.lock().await.push(parsed);
                    }
                }
            }
        });
        Self {
            endpoint,
            jobs,
            stop,
            task,
        }
    }

    pub(super) async fn finish(self) -> Vec<Vec<BrotherPageRecord>> {
        self.stop.store(true, Ordering::SeqCst);
        let _ = timeout(Duration::from_secs(2), self.task).await;
        self.jobs.lock().await.clone()
    }
}

async fn submit_pool_dynamic(
    s: &Server,
    primary: &Printer,
    peers: &[&Printer],
    pages: &[Vec<u8>],
    copies: u16,
    settings: Option<Value>,
    key: &str,
) -> (Value, Value) {
    let mut prev_req = json!({
        "printer_id": primary.id,
        "pages_base64": pages.iter().map(|p| STANDARD.encode(p)).collect::<Vec<_>>(),
        "copies": copies,
        "candidate_printer_ids": peers.iter().map(|p| &p.id).collect::<Vec<_>>(),
    });
    if let Some(ref st) = settings {
        prev_req["settings"] = st.clone();
    }
    let (pcode, preview) = s
        .call(Method::POST, "/api/print/preview", Some(&prev_req))
        .await;
    assert_eq!(pcode, StatusCode::OK, "{preview}");

    let sub_req = json!({
        "printer_id": primary.id,
        "name": format!("Dynamic {key}"),
        "pages_base64": pages.iter().map(|p| STANDARD.encode(p)).collect::<Vec<_>>(),
        "copies": copies,
        "settings": preview["effective_settings"],
        "media_signature": preview["media_signature"],
        "target_fingerprint": preview["target_fingerprint"],
        "idempotency_key": key,
        "dispatch_mode": "pool",
        "candidate_targets": preview["scheduling"]["targets"],
    });
    let (ccode, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&sub_req))
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{created}");
    (preview, created)
}

#[tokio::test]
async fn two_idle_printers_100_copies_fully_assigned_at_submission() {
    let s = Server::start().await;
    let sim_a = BrotherSim::spawn().await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer(&sim_a.endpoint, capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    let pages = vec![png(57, 150, 0)];
    let (preview, created) =
        submit_pool_dynamic(&s, &pa, &[&pb], &pages, 100, None, "dyn-100-copies-001").await;

    // Preview reports auto_distribute with no static split_plan or split flag.
    assert_eq!(preview["auto_distribute"], true);
    assert!(preview.get("split_plan").is_none());
    assert!(preview.get("split").is_none());

    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(created["batch"]["dynamic"], true);
    assert_eq!(created["batch"]["total_pages"], 100);
    assert_eq!(
        created["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );

    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    let mut ranges: Vec<(usize, usize)> = jobs
        .iter()
        .map(|j| {
            let b = &j["native"]["batch"];
            (
                b["page_start"].as_u64().unwrap() as usize,
                b["page_end"].as_u64().unwrap() as usize,
            )
        })
        .collect();
    ranges.sort();
    assert_eq!(ranges, vec![(1, 50), (51, 100)]);

    // Nothing waits in GET /api/jobs.
    let (jcode, jobs_res) = s.call(Method::GET, "/api/jobs", None).await;
    assert_eq!(jcode, StatusCode::OK);
    assert!(jobs_res.get("waiting_batches").is_none());

    // Drain both jobs via worker::execute.
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        worker::execute(&s.state, &job, &printer).await.unwrap();
    }

    let (bcode, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(bcode, StatusCode::OK);
    assert_eq!(detail["batch"]["completed_pages"], 100);
    assert_eq!(detail["batch"]["total_pages"], 100);
    assert_eq!(detail["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);
    assert_eq!(detail["batch"]["segments"].as_array().unwrap().len(), 2);

    let a_jobs = sim_a.finish().await;
    let b_jobs = sim_b.finish().await;
    assert_eq!(a_jobs.iter().map(Vec::len).collect::<Vec<_>>(), vec![50]);
    assert_eq!(b_jobs.iter().map(Vec::len).collect::<Vec<_>>(), vec![50]);
}

#[tokio::test]
async fn unequal_queue_depths_balance_at_submission_and_keep_queued_work_behind_sending_job() {
    let s = Server::start().await;
    let sim_a = BrotherSim::spawn().await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer(&sim_a.endpoint, capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    let pages = vec![png(57, 150, 0)];
    // Seed 30 queued pages on printer B so A (0) is lighter than B (30).
    let prev_b = s.preview(&pb, &pages, 30, None).await;
    let load_b = super::create_body(&pb, &pages, 30, &prev_b, "seed-b-30-pages");
    let (lcode, load_created) = s
        .call(Method::POST, "/api/jobs/native", Some(&load_b))
        .await;
    assert_eq!(lcode, StatusCode::CREATED, "{load_created}");
    let seed_job_id = load_created["job"]["id"].as_str().unwrap().to_owned();

    // Submit 100 copies across [A(0), B(30)] -> water-filling assigns 65 to A and 35 to B.
    let (_, created) =
        submit_pool_dynamic(&s, &pa, &[&pb], &pages, 100, None, "dyn-unequal-100-001").await;
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(
        created["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    let jobs = created["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2);
    let job_a = jobs.iter().find(|j| j["printer_id"] == pa.id).unwrap();
    let job_b = jobs.iter().find(|j| j["printer_id"] == pb.id).unwrap();
    let job_b_id = job_b["id"].as_str().unwrap().to_owned();
    assert_eq!(job_a["native"]["batch"]["page_start"], 1);
    assert_eq!(job_a["native"]["batch"]["page_end"], 65);
    assert_eq!(job_a["native"]["output_pages"], 65);
    assert_eq!(job_b["native"]["batch"]["page_start"], 66);
    assert_eq!(job_b["native"]["batch"]["page_end"], 100);
    assert_eq!(job_b["native"]["output_pages"], 35);

    // Small 10-copy batch when A holds 65 queued pages and B holds 65 -> wait: check heavily skewed case first!
    // Claim B's seed 30-page job (`sending`) and A's 65-page job (`sending`) so B now has a queued
    // batch job behind an active in-flight print. Running the scheduler must NOT reclaim B's job.
    let (c1, _) = s.state.store.claim().unwrap().unwrap();
    let (c2, _) = s.state.store.claim().unwrap().unwrap();
    assert!(c1.id == seed_job_id || c2.id == seed_job_id);
    assert_eq!(s.state.store.schedule_dynamic_batches().unwrap(), 0);
    let queued_b = s.state.store.job(&job_b_id).unwrap().unwrap();
    assert_eq!(
        queued_b.status, "queued",
        "queued batch job behind a healthy sending job must stay queued"
    );

    // Finish both sending jobs and then B's queued 35-page job.
    for job in [c1, c2] {
        let pr = s.state.store.printer(&job.printer_id).unwrap().unwrap();
        worker::execute(&s.state, &job, &pr).await.unwrap();
    }
    let (rem_job, rem_pr) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(rem_job.id, job_b_id);
    worker::execute(&s.state, &rem_job, &rem_pr).await.unwrap();
    assert!(s.state.store.claim().unwrap().is_none());

    let (_, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(detail["batch"]["completed_pages"], 100);
    assert_eq!(detail["batch"]["segments"].as_array().unwrap().len(), 2);

    // Heavily skewed queue: seed 40 pages on B, submit 10 copies -> only idle A is used, B gets nothing.
    let prev_b2 = s.preview(&pb, &pages, 40, None).await;
    let load_b2 = super::create_body(&pb, &pages, 40, &prev_b2, "seed-b-40-pages");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&load_b2))
            .await
            .0,
        StatusCode::CREATED
    );
    let (_, skewed) =
        submit_pool_dynamic(&s, &pa, &[&pb], &pages, 10, None, "dyn-skewed-10-001").await;
    assert_eq!(skewed["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);
    let sk_jobs = skewed["jobs"].as_array().unwrap();
    assert_eq!(sk_jobs.len(), 1);
    assert_eq!(sk_jobs[0]["printer_id"], pa.id);
    assert_eq!(sk_jobs[0]["native"]["batch"]["page_start"], 1);
    assert_eq!(sk_jobs[0]["native"]["batch"]["page_end"], 10);

    let _ = sim_a.finish().await;
    let _ = sim_b.finish().await;
}

#[tokio::test]
async fn collated_sets_with_non_dividing_cut_every_n_align_to_granule_and_match_single_printer_cuts()
 {
    let s = Server::start().await;
    let sim_a = BrotherSim::spawn().await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer(&sim_a.endpoint, capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    // 5 distinct widths x 12 collated sets = 60 pages, cut every 2 -> granule = lcm(5, 2) = 10.
    let widths = [57u32, 61, 65, 69, 73];
    let pages: Vec<Vec<u8>> = widths.iter().map(|&w| png(w, 150, 0)).collect();
    let settings = json!({
        "mode": "standard",
        "cut_mode": "every_n",
        "cut_every_n": 2,
        "collate": true
    });
    let (preview, created) = submit_pool_dynamic(
        &s,
        &pa,
        &[&pb],
        &pages,
        12,
        Some(settings),
        "dyn-12x5-every2-001",
    )
    .await;
    assert_eq!(preview["auto_distribute"], true);
    let single_cuts: Vec<bool> = preview["cut_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_bool().unwrap())
        .collect();
    assert_eq!(single_cuts.len(), 60);

    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(
        created["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );
    assert_eq!(created["jobs"].as_array().unwrap().len(), 2);

    // Drain every job sequentially through worker::execute, recording each job's wire output.
    let mut by_start: Vec<(usize, Vec<BrotherPageRecord>)> = Vec::new();
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        let page_start = job
            .native
            .as_ref()
            .unwrap()
            .batch
            .as_ref()
            .unwrap()
            .page_start;
        let before = if printer.id == pa.id {
            sim_a.jobs.lock().await.len()
        } else {
            sim_b.jobs.lock().await.len()
        };
        worker::execute(&s.state, &job, &printer).await.unwrap();
        let rec = if printer.id == pa.id {
            sim_a.jobs.lock().await[before].clone()
        } else {
            sim_b.jobs.lock().await[before].clone()
        };
        by_start.push((page_start, rec));
    }
    let _ = sim_a.finish().await;
    let _ = sim_b.finish().await;

    let (_, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(detail["batch"]["completed_pages"], 60);
    assert_eq!(detail["batch"]["unassigned_pages"].as_u64().unwrap_or(0), 0);

    by_start.sort_by_key(|(start, _)| *start);
    assert_eq!(
        by_start
            .iter()
            .map(|(s, r)| (*s, s + r.len() - 1))
            .collect::<Vec<_>>(),
        vec![(1, 30), (31, 60)],
        "every boundary must fall on a multiple of granule = lcm(5, 2) = 10"
    );

    let mut wire_widths = Vec::new();
    let mut wire_cuts = Vec::new();
    for (_, rec) in &by_start {
        wire_widths.extend(rec.iter().map(|p| p.width));
        wire_cuts.extend(brother_job_cuts(rec));
    }
    let expected_widths: Vec<u32> = (0..12).flat_map(|_| widths).collect();
    assert_eq!(wire_widths, expected_widths);
    assert_eq!(
        wire_cuts, single_cuts,
        "cut plans of granule-aligned jobs match single-printer plan"
    );

    // Also verify after_job: job cuts match single-printer plan except for the extra cut at job ends.
    let sim_c = BrotherSim::spawn().await;
    let sim_d = BrotherSim::spawn().await;
    let pc = s.printer(&sim_c.endpoint, capabilities(1, 1)).await;
    let pd = s.printer(&sim_d.endpoint, capabilities(1, 1)).await;
    let pages2 = vec![png(57, 150, 0), png(61, 150, 0)];
    let (prev_aj, _) = submit_pool_dynamic(
        &s,
        &pc,
        &[&pd],
        &pages2,
        4,
        Some(json!({"mode": "standard", "cut_mode": "after_job", "collate": true})),
        "dyn-after-job-001",
    )
    .await;
    let single_aj: Vec<bool> = prev_aj["cut_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_bool().unwrap())
        .collect();
    assert_eq!(
        single_aj,
        vec![false, false, false, false, false, false, false, true]
    );
    let mut aj_by_start: Vec<(usize, Vec<BrotherPageRecord>)> = Vec::new();
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        let page_start = job
            .native
            .as_ref()
            .unwrap()
            .batch
            .as_ref()
            .unwrap()
            .page_start;
        let before = if printer.id == pc.id {
            sim_c.jobs.lock().await.len()
        } else {
            sim_d.jobs.lock().await.len()
        };
        worker::execute(&s.state, &job, &printer).await.unwrap();
        let rec = if printer.id == pc.id {
            sim_c.jobs.lock().await[before].clone()
        } else {
            sim_d.jobs.lock().await[before].clone()
        };
        aj_by_start.push((page_start, rec));
    }
    let _ = sim_c.finish().await;
    let _ = sim_d.finish().await;
    aj_by_start.sort_by_key(|(start, _)| *start);
    let mut aj_wire_cuts = Vec::new();
    for (_, rec) in &aj_by_start {
        aj_wire_cuts.extend(brother_job_cuts(rec));
    }
    assert_eq!(
        aj_wire_cuts,
        vec![false, false, false, true, false, false, false, true],
        "after_job segments match single-printer plan except the extra end-of-job cut at page 4"
    );
}

#[tokio::test]
async fn chain_print_kept_only_on_job_containing_batch_last_page() {
    let s = Server::start().await;
    let sim_a = BrotherSim::spawn().await;
    let sim_b = BrotherSim::spawn().await;
    let pa = s.printer(&sim_a.endpoint, capabilities(1, 1)).await;
    let pb = s.printer(&sim_b.endpoint, capabilities(1, 1)).await;

    let pages = vec![png(57, 150, 0)];
    let settings = json!({
        "mode": "standard",
        "cut_mode": "each_label",
        "chain_print": true
    });
    let (_, created) = submit_pool_dynamic(
        &s,
        &pa,
        &[&pb],
        &pages,
        60,
        Some(settings),
        "dyn-chain-last-only-001",
    )
    .await;
    let batch_id = created["batch"]["batch_id"].as_str().unwrap().to_owned();
    assert_eq!(
        created["batch"]["unassigned_pages"].as_u64().unwrap_or(0),
        0
    );

    let mut seg_chain: Vec<(usize, usize, bool, bool)> = Vec::new();
    while let Some((job, printer)) = s.state.store.claim().unwrap() {
        let b = job.native.as_ref().unwrap().batch.as_ref().unwrap().clone();
        let setting_chain = job.native.as_ref().unwrap().settings.chain_print;
        let before = if printer.id == pa.id {
            sim_a.jobs.lock().await.len()
        } else {
            sim_b.jobs.lock().await.len()
        };
        worker::execute(&s.state, &job, &printer).await.unwrap();
        let rec = if printer.id == pa.id {
            sim_a.jobs.lock().await[before].clone()
        } else {
            sim_b.jobs.lock().await[before].clone()
        };
        let wire_chain = rec.last().unwrap().chain;
        seg_chain.push((b.page_start, b.page_end, setting_chain, wire_chain));
    }
    let _ = sim_a.finish().await;
    let _ = sim_b.finish().await;

    let (_, detail) = s
        .call(Method::GET, &format!("/api/batches/{batch_id}"), None)
        .await;
    assert_eq!(detail["batch"]["completed_pages"], 60);

    seg_chain.sort_by_key(|c| c.0);
    assert_eq!(seg_chain.len(), 2);
    for (start, end, setting_chain, wire_chain) in seg_chain {
        let is_last = end == 60;
        assert_eq!(
            setting_chain, is_last,
            "job {start}..={end} setting chain_print"
        );
        assert_eq!(wire_chain, is_last, "job {start}..={end} wire chain bit");
    }
}

#[tokio::test]
async fn copies_one_keeps_static_split_and_fixed_or_single_granule_stays_one_job() {
    let s = Server::start().await;
    let pa = s.printer("tcp://127.0.0.1:19510", capabilities(1, 1)).await;
    let pb = s.printer("tcp://127.0.0.1:19511", capabilities(1, 1)).await;

    // 1. Pool job with copies=1 and 4 pages keeps static split.
    let pages4 = [
        png(57, 150, 0),
        png(58, 150, 0),
        png(59, 150, 0),
        png(60, 150, 0),
    ];
    let (pcode, sp_prev) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": pa.id,
                "pages_base64": pages4.iter().map(|p| STANDARD.encode(p)).collect::<Vec<_>>(),
                "copies": 1,
                "candidate_printer_ids": [pb.id],
                "split": true
            })),
        )
        .await;
    assert_eq!(pcode, StatusCode::OK, "{sp_prev}");
    assert!(sp_prev.get("auto_distribute").is_none());
    assert_eq!(sp_prev["split_plan"]["split_active"], true);
    let (ccode, sp_created) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": pa.id,
                "name": "static-split-c1",
                "pages_base64": pages4.iter().map(|p| STANDARD.encode(p)).collect::<Vec<_>>(),
                "copies": 1,
                "settings": sp_prev["effective_settings"],
                "media_signature": sp_prev["media_signature"],
                "target_fingerprint": sp_prev["target_fingerprint"],
                "idempotency_key": "static-c1-001",
                "dispatch_mode": "pool",
                "candidate_targets": sp_prev["scheduling"]["targets"],
                "split": true
            })),
        )
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{sp_created}");
    assert_eq!(sp_created["jobs"].as_array().unwrap().len(), 2);
    assert!(sp_created["batch"].get("dynamic").is_none());

    // 2. Fixed single-printer multi-copy job stays one job.
    let one_page = vec![png(57, 150, 0)];
    let fx_prev = s.preview(&pa, &one_page, 10, None).await;
    assert!(fx_prev.get("auto_distribute").is_none());
    let fx_body = super::create_body(&pa, &one_page, 10, &fx_prev, "fixed-10c-001");
    let (fcode, fx_created) = s
        .call(Method::POST, "/api/jobs/native", Some(&fx_body))
        .await;
    assert_eq!(fcode, StatusCode::CREATED, "{fx_created}");
    assert!(fx_created.get("batch").is_none());
    assert_eq!(fx_created["job"]["copies"], 10);

    // 3. Pool multi-copy job whose total_pages <= one granule collapses to one job.
    // 5 source pages x 2 copies collated with cut_every_n=2 -> total=10 == lcm(5, 2).
    let pages5: Vec<Vec<u8>> = (0..5).map(|i| png(57 + i, 150, 0)).collect();
    let (sg_prev, sg_created) = submit_pool_dynamic(
        &s,
        &pa,
        &[&pb],
        &pages5,
        2,
        Some(json!({"mode":"standard","cut_mode":"every_n","cut_every_n":2,"collate":true})),
        "single-granule-001",
    )
    .await;
    assert_eq!(sg_prev["auto_distribute"], false);
    assert!(sg_created.get("batch").is_none());
    assert_eq!(sg_created["job"]["copies"], 2);
    assert_eq!(sg_created["job"]["native"]["output_pages"], 10);
}
