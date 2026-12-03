//! End-to-end HTTP + loopback printer simulator tests verifying that "cut every N" groups stay
//! in phase across retry, switch_printer (same_payload and batch_variant, including differing N),
//! chained continuations, explicit earlier start pages, split-batch segments, and API validation.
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

const BROTHER_INV_BYTES: usize = 200; // PT-P900 series invalidate bytes

/// Parses a single Brother TCP stream into physical page cut flags (`true` = full cut after page)
/// by following `ESC @`, `ESC i A` (cut_every), `ESC i K` (chain bit), and `0x0c`/`0x1a`.
fn parse_brother_stream_cuts(stream: &[u8]) -> Vec<bool> {
    let mut cuts = Vec::new();
    let mut pos = 0usize;
    let mut seq_page = 0usize;
    while pos < stream.len() {
        if stream[pos..].starts_with(b"\x1biS") {
            pos += 3;
            continue;
        }
        if stream.len() - pos >= BROTHER_INV_BYTES + 6
            && stream[pos..pos + BROTHER_INV_BYTES].iter().all(|&b| b == 0)
            && &stream[pos + BROTHER_INV_BYTES..pos + BROTHER_INV_BYTES + 6] == b"\x1b@\x1bia\x01"
        {
            pos += BROTHER_INV_BYTES + 6;
            seq_page = 0;
            continue;
        }
        assert_eq!(&stream[pos..pos + 3], b"\x1biz", "offset {pos}");
        let width = u32::from_le_bytes(stream[pos + 7..pos + 11].try_into().unwrap()) as usize;
        assert_eq!(&stream[pos + 13..pos + 16], b"\x1biM");
        assert_eq!(&stream[pos + 17..pos + 20], b"\x1biA");
        assert_eq!(&stream[pos + 21..pos + 24], b"\x1biK");
        let auto_cut = stream[pos + 16] & 0x40 != 0;
        let cut_every = stream[pos + 20];
        let advanced = stream[pos + 24];
        let no_chain = advanced & 0x08 != 0;
        let special_no_cut = advanced & 0x10 != 0;
        let page_len = 32 + width * 73 + 1;
        let term = stream[pos + page_len - 1];
        assert!(term == 0x0c || term == 0x1a, "unexpected term {term:#x}");
        seq_page += 1;
        let seq_end = term == 0x1a;
        let delivered = !seq_end || no_chain;
        let periodic = auto_cut && cut_every > 0 && seq_page.is_multiple_of(usize::from(cut_every));
        cuts.push(!special_no_cut && delivered && (periodic || (seq_end && no_chain)));
        if seq_end {
            seq_page = 0;
        }
        pos += page_len;
    }
    cuts
}

/// Splits one Epson TCP session stream into `JOB_PREFIX .. PRINT_END` AfterJob groups and returns
/// the per-page full-cut flags (`true` on the last page of each group).
fn parse_epson_stream_cuts(stream: &[u8]) -> Vec<bool> {
    const JOB_PREFIX: &[u8] = b"\x1b{\x03@@}\x1b{\x07{\x00\x00ST\x22}";
    const PRINT_END: &[u8] = b"\x1b{\x03@@}";
    let mut cuts = Vec::new();
    let mut rest = stream;
    while !rest.is_empty() {
        assert!(rest.starts_with(JOB_PREFIX), "expected Epson JOB_PREFIX");
        let after = &rest[JOB_PREFIX.len()..];
        let end = after
            .windows(PRINT_END.len())
            .position(|w| w == PRINT_END)
            .expect("expected PrintEnd")
            + PRINT_END.len();
        let group = &rest[..JOB_PREFIX.len() + end];
        rest = &rest[JOB_PREFIX.len() + end..];
        let pages = group.windows(4).filter(|w| *w == b"\x1b{\x07L").count();
        assert!(pages >= 1, "expected at least one Epson page in group");
        assert!(
            group
                .windows(10)
                .any(|w| w == b"\x1b{\x07C\x01\x00\x01\x01F}"),
            "expected AfterJob cut command"
        );
        cuts.extend((0..pages).map(|i| i + 1 == pages));
    }
    cuts
}

/// Simulates a Brother P950NW TCP endpoint handling `sessions` print connections (`Some(k)` fails
/// with End-of-media on page `k + 1`, `None` completes all pages). Status-only probes are skipped.
fn spawn_brother_recorder(
    listener: TcpListener,
    sessions: Vec<Option<usize>>,
) -> tokio::task::JoinHandle<Vec<Vec<u8>>> {
    tokio::spawn(async move {
        let mut captures = Vec::with_capacity(sessions.len());
        let mut idx = 0usize;
        while idx < sessions.len() {
            let (mut stream, _) = timeout(Duration::from_secs(10), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut req = [0u8; 3];
            stream.read_exact(&mut req).await.unwrap();
            assert_eq!(req, [0x1b, 0x69, 0x53]);
            stream.write_all(&frame(0, 1, 1)).await.unwrap();

            let mut captured = Vec::new();
            let mut buf = [0u8; 8192];
            let first_n = stream.read(&mut buf).await.unwrap();
            if first_n == 0 {
                continue;
            }
            captured.extend_from_slice(&buf[..first_n]);
            let fail_after = sessions[idx];
            idx += 1;

            let mut parsed_pos = 0usize;
            let mut page_num = 0usize;
            let mut failed = false;
            loop {
                while parsed_pos < captured.len() {
                    if captured.len() - parsed_pos >= BROTHER_INV_BYTES + 6
                        && captured[parsed_pos..parsed_pos + BROTHER_INV_BYTES]
                            .iter()
                            .all(|&b| b == 0)
                        && &captured
                            [parsed_pos + BROTHER_INV_BYTES..parsed_pos + BROTHER_INV_BYTES + 6]
                            == b"\x1b@\x1bia\x01"
                    {
                        parsed_pos += BROTHER_INV_BYTES + 6;
                        continue;
                    }
                    if captured.len() - parsed_pos < 32 {
                        break;
                    }
                    assert_eq!(&captured[parsed_pos..parsed_pos + 3], b"\x1biz");
                    let width = u32::from_le_bytes(
                        captured[parsed_pos + 7..parsed_pos + 11]
                            .try_into()
                            .unwrap(),
                    ) as usize;
                    let page_len = 32 + width * 73 + 1;
                    if captured.len() - parsed_pos < page_len {
                        break;
                    }
                    parsed_pos += page_len;
                    page_num += 1;
                    if fail_after.is_some_and(|limit| page_num > limit) {
                        let mut err = frame(2, 1, 1);
                        err[8] = 0x02; // End of media
                        stream.write_all(&err).await.unwrap();
                        failed = true;
                        break;
                    }
                    stream.write_all(&frame(1, 1, 1)).await.unwrap();
                }
                if failed {
                    break;
                }
                let n = stream.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                captured.extend_from_slice(&buf[..n]);
            }
            captures.push(captured);
        }
        captures
    })
}

fn tprt_reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = request.to_vec();
    out[..4].copy_from_slice(b"tprt");
    out[20..24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn epson_status_12mm(state: u8, completed_pages: u16) -> [u8; 78] {
    let mut s = [0; 78];
    s[0] = 78;
    s[1] = state;
    s[3] = 3; // 12 mm
    s[12..14].copy_from_slice(&completed_pages.to_be_bytes());
    s[17] = 1;
    s[18] = 10;
    s[21] = 9; // White tape / Black ink
    s
}

/// Spawns an Epson LW-Z5000 simulator handling `session_groups.len()` print sessions. Within each
/// session, `print_owned` writes all AfterJob groups over one TCP connection, each ending in
/// `PRINT_END` (`\x1b{\x03@@}`), and waits for UDP status completion between groups.
async fn spawn_epson_grouped_sim(
    session_groups: Vec<Vec<u16>>,
) -> (
    String,
    tokio::task::JoinHandle<Vec<Vec<u8>>>,
    tokio::task::JoinHandle<()>,
) {
    const PRINT_END: &[u8] = b"\x1b{\x03@@}";
    let (tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let received_groups = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU16::new(0));
    let expected_sessions = session_groups.len();

    let tcp_groups = received_groups.clone();
    let tcp_task = tokio::spawn(async move {
        let mut sessions_out = Vec::with_capacity(expected_sessions);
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
                // Each group starts with JOB_PREFIX (which begins with PRINT_END) and ends with
                // PRINT_END, so every 2 occurrences marks one completed group on the wire.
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
            sessions_out.push(data);
        }
        sessions_out
    });

    let udp_task = tokio::spawn(async move {
        let mut released_sessions = 0usize;
        let mut active_groups: Vec<u16> = Vec::new();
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
                    active_groups = session_groups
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
                    if group_idx < active_groups.len() && cur > groups_seen_before + group_idx {
                        if step == 0 {
                            step = 1;
                            epson_status_12mm(1, completed.load(Ordering::SeqCst)).to_vec()
                        } else {
                            let next = completed.load(Ordering::SeqCst) + active_groups[group_idx];
                            completed.store(next, Ordering::SeqCst);
                            group_idx += 1;
                            step = 0;
                            epson_status_12mm(0, next).to_vec()
                        }
                    } else {
                        epson_status_12mm(0, completed.load(Ordering::SeqCst)).to_vec()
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

async fn add_epson(server: &Server, name: &str, endpoint: &str) -> Printer {
    let (code, created) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&json!({
                "name": name, "manufacturer": "Epson", "model": "LW-Z5000",
                "adapter": "epson_labelworks", "endpoint": endpoint,
                "web_url": null, "media_width_mm": 12, "enabled": true
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();
    let (pcode, probed) = server
        .call(Method::POST, &format!("/api/printers/{id}/probe"), None)
        .await;
    assert_eq!(pcode, StatusCode::OK, "{probed}");
    server.state.store.printer(id).unwrap().unwrap()
}

async fn run_next(s: &Server) -> String {
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    let id = job.id.clone();
    worker::execute(&s.state, &job, &printer).await.unwrap();
    id
}

async fn recover_created(s: &Server, job_id: &str, body: Value) -> Value {
    let (code, res) = s
        .call(
            Method::POST,
            &format!("/api/jobs/{job_id}/recover"),
            Some(&body),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{res}");
    res
}

#[tokio::test]
async fn brother_every_n_retry_chained_continuation_and_explicit_start_stay_in_phase() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    // Sessions: orig(10p, fail@4), cont1(6p, F=2, fail@1), cont2(5p, F=1, ok),
    // orig2(7p, fail@4), explicit-start-3(5p, F=1, ok).
    let sim = spawn_brother_recorder(listener, vec![Some(4), Some(1), None, Some(4), None]);

    let s = Server::start().await;
    let p = s.printer(&endpoint, capabilities(1, 1)).await;
    let page = png(57, 150, 0);
    let every3 = json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3});

    let prev = s
        .preview(&p, std::slice::from_ref(&page), 10, Some(every3.clone()))
        .await;
    let orig_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
    assert_eq!(
        orig_cuts,
        vec![
            false, false, true, false, false, true, false, false, true, true
        ]
    );
    let body = create_body(
        &p,
        std::slice::from_ref(&page),
        10,
        &prev,
        "cut-phase-b-orig-1",
    );
    let (_, created) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    let orig_id = created["job"]["id"].as_str().unwrap().to_owned();

    assert_eq!(run_next(&s).await, orig_id);
    let orig_after = s.state.store.job(&orig_id).unwrap().unwrap();
    assert_eq!(orig_after.status, "needs_review");
    assert_eq!(orig_after.native.as_ref().unwrap().confirmed_pages, Some(4));

    s.set_capability(&p, capabilities(1, 1));
    let cont1 = recover_created(
        &s,
        &orig_id,
        json!({"action":"retry","resume_from_page":5,"confirmed_pages":4,"idempotency_key":"cut-phase-b-cont-1"}),
    )
    .await;
    assert_eq!(
        cont1["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        2
    );
    let cont1_id = cont1["continuation_job"]["id"].as_str().unwrap().to_owned();

    assert_eq!(run_next(&s).await, cont1_id);
    let cont1_after = s.state.store.job(&cont1_id).unwrap().unwrap();
    assert_eq!(cont1_after.status, "needs_review");
    assert_eq!(
        cont1_after.native.as_ref().unwrap().confirmed_pages,
        Some(1)
    );

    // Continuation of continuation: cont1 (F=2) resumed from page 2 (= orig 6) -> F=1.
    s.set_capability(&p, capabilities(1, 1));
    let cont2 = recover_created(
        &s,
        &cont1_id,
        json!({"action":"retry","resume_from_page":2,"confirmed_pages":1,"idempotency_key":"cut-phase-b-cont-2"}),
    )
    .await;
    assert_eq!(
        cont2["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        1
    );
    let cont2_id = cont2["continuation_job"]["id"].as_str().unwrap().to_owned();

    assert_eq!(run_next(&s).await, cont2_id);
    assert_eq!(
        s.state.store.job(&cont2_id).unwrap().unwrap().status,
        "completed"
    );

    // Saved PrintPreference must not inherit cut_first_group_n from a continuation.
    let (_, caps) = s
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", p.id),
            None,
        )
        .await;
    assert!(
        caps["last_used_settings"]
            .get("cut_first_group_n")
            .is_none(),
        "{caps}"
    );

    // Explicit earlier start page: 7-page job interrupted after 4, reprinted from page 3 -> F=1.
    let prev2 = s
        .preview(&p, std::slice::from_ref(&page), 7, Some(every3))
        .await;
    let orig2_cuts: Vec<bool> = serde_json::from_value(prev2["cut_after"].clone()).unwrap();
    let body2 = create_body(
        &p,
        std::slice::from_ref(&page),
        7,
        &prev2,
        "cut-phase-b-orig-2",
    );
    let (_, created2) = s.call(Method::POST, "/api/jobs/native", Some(&body2)).await;
    let orig2_id = created2["job"]["id"].as_str().unwrap().to_owned();
    assert_eq!(run_next(&s).await, orig2_id);
    s.set_capability(&p, capabilities(1, 1));
    let cont3 = recover_created(
        &s,
        &orig2_id,
        json!({"action":"retry","resume_from_page":3,"confirmed_pages":2,"idempotency_key":"cut-phase-b-explicit-3"}),
    )
    .await;
    assert_eq!(
        cont3["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        1
    );
    run_next(&s).await;

    let captures = timeout(Duration::from_secs(5), sim).await.unwrap().unwrap();
    assert_eq!(captures.len(), 5);
    assert_eq!(parse_brother_stream_cuts(&captures[2]), orig_cuts[5..]);
    assert_eq!(parse_brother_stream_cuts(&captures[4]), orig2_cuts[2..]);
}

#[tokio::test]
async fn switch_printer_same_payload_and_split_batch_variant_with_differing_n_stay_in_phase() {
    let b1_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b1_ep = format!("tcp://{}", b1_listener.local_addr().unwrap());
    let b2_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b2_ep = format!("tcp://{}", b2_listener.local_addr().unwrap());
    let b1_sim = spawn_brother_recorder(b1_listener, vec![Some(4)]);
    let b2_sim = spawn_brother_recorder(b2_listener, vec![None]);

    let s = Server::start().await;
    let b1 = s.printer(&b1_ep, capabilities(1, 1)).await;
    let b2 = s.printer(&b2_ep, capabilities(1, 1)).await;
    let b_page = png(57, 150, 0);
    let prev = s
        .preview(
            &b1,
            std::slice::from_ref(&b_page),
            10,
            Some(json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3})),
        )
        .await;
    let orig_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
    let body = create_body(
        &b1,
        std::slice::from_ref(&b_page),
        10,
        &prev,
        "sw-same-orig",
    );
    let (_, created) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    let jid = created["job"]["id"].as_str().unwrap().to_owned();
    run_next(&s).await;

    let sw = recover_created(
        &s,
        &jid,
        json!({"action":"switch_printer","target_printer_id":b2.id,"resume_from_page":5,"confirmed_pages":4,"idempotency_key":"sw-same-cont"}),
    )
    .await;
    assert_eq!(
        sw["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        2
    );
    run_next(&s).await;
    let _ = timeout(Duration::from_secs(5), b1_sim)
        .await
        .unwrap()
        .unwrap();
    let b2_caps = timeout(Duration::from_secs(5), b2_sim)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(parse_brother_stream_cuts(&b2_caps[0]), orig_cuts[4..]);

    // Cross-vendor split batch (Brother N=3, Epson N=2), 12 pages -> Brother 1..=6, Epson 7..=12.
    // Brother fails after page 1; switch remaining 5 pages (2..=6) to Epson (N=2) -> F=1, groups [1, 2, 2].
    let b3_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b3_ep = format!("tcp://{}", b3_listener.local_addr().unwrap());
    let b3_sim = spawn_brother_recorder(b3_listener, vec![Some(1)]);
    let (e_ep, e_tcp, e_udp) = spawn_epson_grouped_sim(vec![vec![2, 2, 2], vec![1, 2, 2]]).await;

    let b3 = s.printer(&b3_ep, capabilities(1, 1)).await;
    let epson = add_epson(&s, "Epson Cut Phase Z5000", &e_ep).await;
    let b_pages_12 = vec![STANDARD.encode(&b_page); 12];
    let e_pages_12 = vec![STANDARD.encode(png(60, 120, 0)); 12];
    let (pcode, split_prev) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": b3.id,
                "pages_base64": b_pages_12,
                "copies": 1,
                "settings": {"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3},
                "candidate_printer_ids": [epson.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": epson.id,
                    "settings": {"mode": "fast", "density": 0, "cut_mode": "every_n", "cut_every_n": 2},
                    "pages_base64": e_pages_12
                }]
            })),
        )
        .await;
    assert_eq!(pcode, StatusCode::OK, "{split_prev}");
    let (ccode, created_split) = s
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(&json!({
                "printer_id": b3.id,
                "name": "split-diff-n",
                "pages_base64": b_pages_12,
                "copies": 1,
                "settings": split_prev["effective_settings"],
                "idempotency_key": "split-diff-n-001",
                "media_signature": split_prev["media_signature"],
                "target_fingerprint": split_prev["target_fingerprint"],
                "dispatch_mode": "pool",
                "candidate_targets": split_prev["scheduling"]["targets"],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": epson.id,
                    "settings": split_prev["variants"][1]["effective_settings"],
                    "pages_base64": e_pages_12
                }]
            })),
        )
        .await;
    assert_eq!(ccode, StatusCode::CREATED, "{created_split}");
    let b3_job_id = created_split["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["printer_id"] == b3.id)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    run_next(&s).await;
    run_next(&s).await;
    let _ = timeout(Duration::from_secs(5), b3_sim)
        .await
        .unwrap()
        .unwrap();

    // Switching from Brother N=3 (cuts at 3, 6) to Epson N=2 (cuts at 2, 4, 6) changes cut
    // boundaries, so recovery requires explicit `confirm_cut_changes: true`.
    let sw2 = recover_created(
        &s,
        &b3_job_id,
        json!({"action":"switch_printer","target_printer_id":epson.id,"resume_from_page":2,"confirmed_pages":1,"confirm_cut_changes":true,"idempotency_key":"split-diff-n-sw-1"}),
    )
    .await;
    assert_eq!(
        sw2["continuation_job"]["native"]["settings"]["cut_every_n"],
        2
    );
    assert_eq!(
        sw2["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        1
    );
    run_next(&s).await;

    let e_sessions = timeout(Duration::from_secs(5), e_tcp)
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(5), e_udp)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(e_sessions.len(), 2);
    assert_eq!(
        parse_epson_stream_cuts(&e_sessions[0]),
        vec![false, true, false, true, false, true]
    );
    assert_eq!(
        parse_epson_stream_cuts(&e_sessions[1]),
        vec![true, false, true, false, true]
    );
}

fn interrupt_claimed(s: &Server, job_id: &str, confirmed: usize) {
    assert_eq!(s.state.store.claim().unwrap().unwrap().0.id, job_id);
    s.state
        .store
        .transition_with_confirmed(
            job_id,
            &["sending"],
            "needs_review",
            None,
            "打印中断",
            "test.mid",
            Some(confirmed),
        )
        .unwrap();
}

#[tokio::test]
async fn epson_every_n_retry_and_chained_continuation_preserve_group_boundaries() {
    let (e_ep, e_tcp, e_udp) = spawn_epson_grouped_sim(vec![vec![2, 3, 1], vec![1, 3, 1]]).await;
    let s = Server::start().await;
    let epson = add_epson(&s, "Epson Retry Phase Z5000", &e_ep).await;
    let page = png(60, 120, 0);
    let every3 = json!({"mode": "fast", "density": 0, "cut_mode": "every_n", "cut_every_n": 3});

    let prev = s
        .preview(&epson, std::slice::from_ref(&page), 10, Some(every3))
        .await;
    let orig_cuts: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();

    // Job 1: interrupt after 4, retry from 5 -> F=2 -> Epson receives groups [2, 3, 1].
    let body1 = create_body(
        &epson,
        std::slice::from_ref(&page),
        10,
        &prev,
        "ep-phase-orig-1",
    );
    let (_, cr1) = s.call(Method::POST, "/api/jobs/native", Some(&body1)).await;
    let id1 = cr1["job"]["id"].as_str().unwrap().to_owned();
    interrupt_claimed(&s, &id1, 4);
    let c1 = recover_created(
        &s,
        &id1,
        json!({"action":"retry","resume_from_page":5,"confirmed_pages":4,"idempotency_key":"ep-phase-cont-1"}),
    )
    .await;
    assert_eq!(
        c1["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        2
    );
    run_next(&s).await;

    // Job 2: interrupt after 4 -> cont1b (F=2) interrupted after 1 -> cont2 (F=1) -> groups [1, 3, 1].
    let body2 = create_body(
        &epson,
        std::slice::from_ref(&page),
        10,
        &prev,
        "ep-phase-orig-2",
    );
    let (_, cr2) = s.call(Method::POST, "/api/jobs/native", Some(&body2)).await;
    let id2 = cr2["job"]["id"].as_str().unwrap().to_owned();
    interrupt_claimed(&s, &id2, 4);
    let c1b = recover_created(
        &s,
        &id2,
        json!({"action":"retry","resume_from_page":5,"confirmed_pages":4,"idempotency_key":"ep-phase-cont-1b"}),
    )
    .await;
    let id1b = c1b["continuation_job"]["id"].as_str().unwrap().to_owned();
    interrupt_claimed(&s, &id1b, 1);
    let c2 = recover_created(
        &s,
        &id1b,
        json!({"action":"retry","resume_from_page":2,"confirmed_pages":1,"idempotency_key":"ep-phase-cont-2"}),
    )
    .await;
    assert_eq!(
        c2["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        1
    );
    run_next(&s).await;

    let sessions = timeout(Duration::from_secs(5), e_tcp)
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(5), e_udp)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(parse_epson_stream_cuts(&sessions[0]), orig_cuts[4..]);
    assert_eq!(parse_epson_stream_cuts(&sessions[1]), orig_cuts[5..]);
}

#[tokio::test]
async fn public_api_rejects_invalid_cut_first_group_n() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:19591", capabilities(1, 1)).await;
    let page = png(57, 150, 0);
    for bad_settings in [
        json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3, "cut_first_group_n": 0}),
        json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3, "cut_first_group_n": 3}),
        json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3, "cut_first_group_n": 5}),
        json!({"mode": "standard", "cut_mode": "every_n", "cut_every_n": 1, "cut_first_group_n": 1}),
        json!({"mode": "standard", "cut_mode": "each_label", "cut_first_group_n": 1}),
        json!({"mode": "standard", "cut_mode": "after_job", "cut_first_group_n": 1}),
    ] {
        let (code, body) = s
            .call(
                Method::POST,
                "/api/print/preview",
                Some(&json!({
                    "printer_id": p.id,
                    "pages_base64": [STANDARD.encode(&page)],
                    "copies": 5,
                    "settings": bad_settings,
                })),
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{bad_settings} -> {body}");
    }

    let (ok_code, ok_prev) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": p.id,
                "pages_base64": [STANDARD.encode(&page)],
                "copies": 6,
                "settings": {"mode": "standard", "cut_mode": "every_n", "cut_every_n": 3, "cut_first_group_n": 2},
            })),
        )
        .await;
    assert_eq!(ok_code, StatusCode::OK, "{ok_prev}");
    assert_eq!(
        ok_prev["cut_after"],
        json!([false, true, false, false, true, true])
    );
    assert_eq!(ok_prev["effective_settings"]["cut_first_group_n"], 2);
}
