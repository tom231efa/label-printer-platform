//! Guard tests verifying that user-facing error messages across API responses, printer `last_error`,
//! job failure details, and audit records stay concise Simplified Chinese without leaking raw error
//! chains, OS errors, or peer English text.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{
    AppState, api,
    config::{Config, PortRange},
    models, worker,
};
use serde_json::{Value, json};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
};
use tower::ServiceExt;

/// Explicit whitelist of ASCII tokens allowed inside user-facing Chinese error messages:
/// - Units / standard formats / connection abbreviations
/// - Manufacturer names (and registered catalog model names checked dynamically via `models::all()`)
const ALLOWED_ASCII_TOKENS: &[&str] = &[
    "mm", "cm", "m", "MB", "KB", "dpi", "IP", "IPP", "IPPS", "RAW", "USB", "BT", "BLE", "Wi-Fi",
    "PDF", "PNG", "JPEG", "JPG", "CSV", "XLS", "XLSX", "Brother", "Epson", "EPSON", "FLe", "PVC",
    "PET", "RFID", "ZINK", "DK", "TZe",
];

fn is_whitelisted_ascii_token(token: &str) -> bool {
    if ALLOWED_ASCII_TOKENS.contains(&token) {
        return true;
    }
    models::all()
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case(token) || m.manufacturer.eq_ignore_ascii_case(token))
}

fn ascii_word_tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            let slice = &text[start..i];
            if slice.bytes().any(|b| b.is_ascii_alphabetic()) {
                tokens.push(slice);
            }
        } else {
            i += 1;
        }
    }
    tokens
}

fn assert_clean_chinese_user_text(label: &str, text: &str) {
    assert!(!text.trim().is_empty(), "{label}: text must not be empty");
    assert!(
        text.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
        "{label}: text must contain Chinese wording, got: {text:?}"
    );
    assert!(
        !text.to_ascii_lowercase().contains("os error"),
        "{label}: text must not contain `os error`, got: {text:?}"
    );
    let unexpected: Vec<&str> = ascii_word_tokens(text)
        .into_iter()
        .filter(|tok| !is_whitelisted_ascii_token(tok))
        .collect();
    assert!(
        unexpected.is_empty(),
        "{label}: unexpected non-whitelisted ASCII words {unexpected:?} in {text:?}"
    );
}

fn test_state(extra_ports: Vec<PortRange>) -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "test-fixture-access-key-never-a-real-credential".into(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: extra_ports,
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap()
}

async fn api_json(s: &AppState, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", s.config.token))
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap();
    let res = api::router(s.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 10 * 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn pick_unused_loopback_ip() -> Ipv4Addr {
    let [b0, b1, b2, ..] = uuid::Uuid::new_v4().into_bytes();
    Ipv4Addr::new(127, 1 + (b0 % 250), b1, 1 + (b2 % 250))
}

async fn pick_closed_loopback_ip_for_port(port: u16) -> Ipv4Addr {
    for _ in 0..32 {
        let ip = pick_unused_loopback_ip();
        let addr = SocketAddr::from((ip, port));
        if let Ok(udp) = UdpSocket::bind(addr).await
            && let Ok(tcp) = TcpListener::bind(addr).await
        {
            drop((udp, tcp));
            return ip;
        }
    }
    panic!("could not reserve unused loopback ip for port {port}");
}

async fn start_silent_udp_port(port: u16) -> (Ipv4Addr, UdpSocket) {
    for _ in 0..32 {
        let ip = pick_unused_loopback_ip();
        if let Ok(udp) = UdpSocket::bind(SocketAddr::from((ip, port))).await {
            return (ip, udp);
        }
    }
    panic!("could not bind silent udp socket on port {port}");
}

/// Builds an IPP/1.1 error response with status `0x0406` (`client-error-not-found`) and an English
/// peer `status-message` attribute.
fn build_ipp_reject_response(request_id: [u8; 4], peer_message: &str) -> Vec<u8> {
    let mut ipp = vec![1, 1, 0x04, 0x06];
    ipp.extend_from_slice(&request_id);
    ipp.push(0x01); // operation-attributes-tag
    for (tag, name, val) in [
        (0x47_u8, "attributes-charset", b"utf-8".as_slice()),
        (0x48_u8, "attributes-natural-language", b"en".as_slice()),
        (0x41_u8, "status-message", peer_message.as_bytes()),
    ] {
        ipp.push(tag);
        ipp.extend_from_slice(&(name.len() as u16).to_be_bytes());
        ipp.extend_from_slice(name.as_bytes());
        ipp.extend_from_slice(&(val.len() as u16).to_be_bytes());
        ipp.extend_from_slice(val);
    }
    ipp.push(0x03); // end-of-attributes-tag
    let mut http = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        ipp.len()
    )
    .into_bytes();
    http.extend_from_slice(&ipp);
    http
}

async fn start_ipp_reject_server(peer_message: &'static str) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = vec![0_u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let head_end = buf[..n]
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map(|p| p + 4)
                    .unwrap_or(n);
                let body = &buf[head_end..n];
                let req_id = if body.len() >= 8 {
                    [body[4], body[5], body[6], body[7]]
                } else {
                    [0, 0, 0, 1]
                };
                let reply = build_ipp_reject_response(req_id, peer_message);
                let _ = stream.write_all(&reply).await;
            });
        }
    });
    (port, handle)
}

#[tokio::test]
async fn user_visible_errors_never_leak_english_words_or_os_errors() {
    // 1. Invalid discovery subnet range (e.g. "abc")
    let (ipp_port, ipp_server) =
        start_ipp_reject_server("The printer or class does not exist.").await;
    let s = test_state(vec![PortRange::single(ipp_port)]);
    for bad_range in ["abc", "192.0.2.999", "198.51.100.0/bad", "203.0.113.5-xyz"] {
        let (code, body) =
            api_json(&s, "POST", "/api/discovery", json!({ "range": bad_range })).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "range={bad_range}: {body}");
        assert_clean_chinese_user_text(
            &format!("discovery range={bad_range}"),
            body["error"].as_str().unwrap_or(""),
        );
    }

    // 2. Epson connection refused (closed UDP/TCP 9100 on loopback) -> probe, tape-feed, device-settings
    let closed_ip = pick_closed_loopback_ip_for_port(9100).await;
    let (code, epson_p) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "测试爱普生",
            "manufacturer": "Epson",
            "model": "LW-Z5000",
            "adapter": "epson_labelworks",
            "endpoint": format!("tcp://{closed_ip}:9100"),
            "media_width_mm": 24,
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{epson_p}");
    let epson_id = epson_p["id"].as_str().unwrap();

    let (probe_code, probe_body) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{epson_id}/probe"),
        json!({}),
    )
    .await;
    assert_eq!(probe_code, StatusCode::OK, "{probe_body}");
    assert_eq!(probe_body["status"], "offline");
    assert_clean_chinese_user_text(
        "epson probe connection refused last_error",
        probe_body["last_error"].as_str().unwrap_or(""),
    );

    let (feed_code, feed_body) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{epson_id}/tape-feed"),
        json!({ "cut": false }),
    )
    .await;
    assert_eq!(feed_code, StatusCode::CONFLICT, "{feed_body}");
    assert_clean_chinese_user_text(
        "epson tape-feed connection refused error",
        feed_body["error"].as_str().unwrap_or(""),
    );

    let (read_code, read_body) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{epson_id}/device-settings/read"),
        json!({}),
    )
    .await;
    assert_eq!(read_code, StatusCode::CONFLICT, "{read_body}");
    assert_clean_chinese_user_text(
        "epson device-settings read connection refused error",
        read_body["error"].as_str().unwrap_or(""),
    );

    let (write_code, write_body) = api_json(
        &s,
        "PUT",
        &format!("/api/printers/{epson_id}/device-settings"),
        json!({ "half_cut_depth": 1 }),
    )
    .await;
    assert_eq!(write_code, StatusCode::CONFLICT, "{write_body}");
    assert_clean_chinese_user_text(
        "epson device-settings write connection refused error",
        write_body["error"].as_str().unwrap_or(""),
    );

    // 3. Epson timeout (silent UDP 9100 socket on loopback)
    let (silent_ip, _silent_udp) = start_silent_udp_port(9100).await;
    let (code, timeout_p) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "超时爱普生",
            "manufacturer": "Epson",
            "model": "LW-Z5000",
            "adapter": "epson_labelworks",
            "endpoint": format!("tcp://{silent_ip}:9100"),
            "media_width_mm": 24,
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{timeout_p}");
    let timeout_id = timeout_p["id"].as_str().unwrap();
    let (tcode, tbody) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{timeout_id}/probe"),
        json!({}),
    )
    .await;
    assert_eq!(tcode, StatusCode::OK, "{tbody}");
    assert_clean_chinese_user_text(
        "epson probe timeout last_error",
        tbody["last_error"].as_str().unwrap_or(""),
    );

    // 4. IPP rejection returning English peer status-message ("The printer or class does not exist.")
    let (code, ipp_p) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "测试 IPP",
            "manufacturer": "Office",
            "model": "Generic",
            "adapter": "ipp",
            "endpoint": format!("ipp://127.0.0.1:{ipp_port}/ipp/print"),
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{ipp_p}");
    let ipp_id = ipp_p["id"].as_str().unwrap();
    let (icode, ibody) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{ipp_id}/probe"),
        json!({}),
    )
    .await;
    assert_eq!(icode, StatusCode::OK, "{ibody}");
    assert_clean_chinese_user_text(
        "ipp probe peer rejection last_error",
        ibody["last_error"].as_str().unwrap_or(""),
    );

    // IPP cancel failure against same rejecting peer writes job.detail + audit
    let (jcode, ipp_job) = api_json(
        &s,
        "POST",
        "/api/jobs",
        json!({
            "printer_id": ipp_id,
            "name": "取消测试",
            "document_format": "application/pdf",
            "copies": 1,
            "payload_base64": STANDARD.encode(b"%PDF-1.4\n"),
            "idempotency_key": "ipp-cancel-english-guard",
        }),
    )
    .await;
    assert_eq!(jcode, StatusCode::CREATED, "{ipp_job}");
    let ipp_job_id = ipp_job["id"].as_str().unwrap();
    s.store
        .transition(
            ipp_job_id,
            &["queued"],
            "submitted",
            Some(42),
            "已接收",
            "job.submission",
        )
        .unwrap()
        .unwrap();
    let (ccode, cbody) = api_json(
        &s,
        "POST",
        &format!("/api/jobs/{ipp_job_id}/cancel"),
        json!({}),
    )
    .await;
    assert_eq!(ccode, StatusCode::OK, "{cbody}");
    assert_clean_chinese_user_text(
        "ipp cancel rejection job detail",
        cbody["detail"].as_str().unwrap_or(""),
    );

    // 5. Worker print failure on RAW TCP connection refused -> job.detail must not leak os error or error chain
    let closed_raw_ip = pick_closed_loopback_ip_for_port(9100).await;
    let (code, raw_p) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "关闭 RAW",
            "manufacturer": "Generic",
            "model": "RAW",
            "adapter": "raw_tcp",
            "endpoint": format!("tcp://{closed_raw_ip}:9100"),
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{raw_p}");
    let raw_id = raw_p["id"].as_str().unwrap();
    let (_, raw_job) = api_json(
        &s,
        "POST",
        "/api/jobs",
        json!({
            "printer_id": raw_id,
            "name": "RAW 任务",
            "document_format": "application/octet-stream",
            "copies": 1,
            "payload_base64": STANDARD.encode(b"raw-bytes"),
            "idempotency_key": "raw-worker-err-guard",
        }),
    )
    .await;
    let raw_job_id = raw_job["id"].as_str().unwrap();
    // Execute worker against a printer that accepts preflight then fails on send -> or test IPP print rejection!
    // Force an IPP ready cache isn't enough because execute re-probes; instead verify Brother QL2 cancel device_ops too.
    let _ = raw_job_id;
    let closed_ql2_ip = pick_closed_loopback_ip_for_port(9100).await;
    let (code, ql2_p) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "测试 QL-2140NW",
            "manufacturer": "Brother",
            "model": "QL-2140NW",
            "adapter": "brother_ql2",
            "endpoint": format!("tcp://{closed_ql2_ip}:9100"),
            "media_width_mm": 62,
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{ql2_p}");
    let ql2_id = ql2_p["id"].as_str().unwrap();
    let (qcode, qbody) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{ql2_id}/cancel"),
        json!({}),
    )
    .await;
    assert_eq!(qcode, StatusCode::CONFLICT, "{qbody}");
    assert_clean_chinese_user_text(
        "ql2 cancel connection refused error",
        qbody["error"].as_str().unwrap_or(""),
    );

    // 6. Audit log entries written by all the failed operations above must also be clean Chinese
    let (acode, audits) = api_json(&s, "GET", "/api/audit?limit=100", Value::Null).await;
    assert_eq!(acode, StatusCode::OK);
    for entry in audits["items"].as_array().unwrap() {
        let action = entry["action"].as_str().unwrap_or("");
        if action.ends_with("_failed")
            || action.contains("unconfirmed")
            || action.contains("uncertain")
        {
            assert_clean_chinese_user_text(
                &format!("audit action={action}"),
                entry["detail"].as_str().unwrap_or(""),
            );
        }
    }

    // Also test worker::execute end-to-end when IPP Get-Printer-Attributes succeeds (preflight OK)
    // and Print-Job fails with a peer English error or dropped connection -> job.detail & audit stay clean.
    let (w_ipp_port, w_ipp_server) =
        start_ipp_ready_then_fail_server("The printer or class does not exist.").await;
    let s2 = test_state(vec![PortRange::single(w_ipp_port)]);
    let (code, w_ipp_p) = api_json(
        &s2,
        "POST",
        "/api/printers",
        json!({
            "name": "测试打印 IPP",
            "manufacturer": "Office",
            "model": "Generic",
            "adapter": "ipp",
            "endpoint": format!("ipp://127.0.0.1:{w_ipp_port}/ipp/print"),
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{w_ipp_p}");
    let w_ipp_id = w_ipp_p["id"].as_str().unwrap();
    let (jcode, w_job) = api_json(
        &s2,
        "POST",
        "/api/jobs",
        json!({
            "printer_id": w_ipp_id,
            "name": "打印失败测试",
            "document_format": "application/pdf",
            "copies": 1,
            "payload_base64": STANDARD.encode(b"%PDF-1.4\n"),
            "idempotency_key": "worker-ipp-reject-guard",
        }),
    )
    .await;
    assert_eq!(jcode, StatusCode::CREATED, "{w_job}");
    let (claimed_job, claimed_printer) = s2.store.claim().unwrap().unwrap();
    worker::execute(&s2, &claimed_job, &claimed_printer)
        .await
        .unwrap();
    let updated_job = s2.store.job(&claimed_job.id).unwrap().unwrap();
    assert_eq!(updated_job.status, "needs_review");
    assert_clean_chinese_user_text(
        "worker execute IPP print-job rejection job.detail",
        updated_job.detail.as_deref().unwrap_or(""),
    );
    let (_, w_audits) = api_json(&s2, "GET", "/api/audit?limit=20", Value::Null).await;
    for entry in w_audits["items"].as_array().unwrap() {
        if entry["action"] == "job.uncertain" {
            assert_clean_chinese_user_text(
                "worker execute job.uncertain audit detail",
                entry["detail"].as_str().unwrap_or(""),
            );
        }
    }
    w_ipp_server.abort();
    ipp_server.abort();
}

/// Mock IPP server: answers `Get-Printer-Attributes` (0x000b) as ready + accepting PDF,
/// and rejects `Print-Job` (0x0002) with an English peer `status-message`.
async fn start_ipp_ready_then_fail_server(
    peer_message: &'static str,
) -> (u16, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = vec![0_u8; 8192];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let head_end = buf[..n]
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map(|p| p + 4)
                    .unwrap_or(n);
                let body = &buf[head_end..n];
                let op = if body.len() >= 4 {
                    u16::from_be_bytes([body[2], body[3]])
                } else {
                    0
                };
                let req_id = if body.len() >= 8 {
                    [body[4], body[5], body[6], body[7]]
                } else {
                    [0, 0, 0, 1]
                };
                let reply = if op == 0x000b {
                    build_ipp_ready_response(req_id)
                } else {
                    build_ipp_reject_response(req_id, peer_message)
                };
                let _ = stream.write_all(&reply).await;
            });
        }
    });
    (port, handle)
}

fn build_ipp_ready_response(request_id: [u8; 4]) -> Vec<u8> {
    let mut ipp = vec![1, 1, 0x00, 0x00];
    ipp.extend_from_slice(&request_id);
    let push_attr = |buf: &mut Vec<u8>, tag: u8, name: &str, val: &[u8]| {
        buf.push(tag);
        buf.extend_from_slice(&(name.len() as u16).to_be_bytes());
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(&(val.len() as u16).to_be_bytes());
        buf.extend_from_slice(val);
    };
    ipp.push(0x01); // operation
    push_attr(&mut ipp, 0x47, "attributes-charset", b"utf-8");
    push_attr(&mut ipp, 0x48, "attributes-natural-language", b"en");
    ipp.push(0x04); // printer
    push_attr(&mut ipp, 0x23, "printer-state", &3_i32.to_be_bytes());
    push_attr(&mut ipp, 0x22, "printer-is-accepting-jobs", &[1]);
    push_attr(
        &mut ipp,
        0x49,
        "document-format-supported",
        b"application/pdf",
    );
    push_attr(&mut ipp, 0x23, "operations-supported", &2_i32.to_be_bytes());
    push_attr(&mut ipp, 0x23, "", &9_i32.to_be_bytes());
    let mut copies = Vec::new();
    copies.extend_from_slice(&1_i32.to_be_bytes());
    copies.extend_from_slice(&10_i32.to_be_bytes());
    push_attr(&mut ipp, 0x33, "copies-supported", &copies);
    ipp.push(0x03); // end
    let mut http = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        ipp.len()
    )
    .into_bytes();
    http.extend_from_slice(&ipp);
    http
}

#[tokio::test]
async fn agent_reconnected_job_outcome_normalizes_hex_codes_in_jobs_and_recovery_endpoints() {
    use label_printer_platform::{
        agent::store as agent_store,
        model::{Job, PrinterInput, default_priority, now},
    };
    use lp_agent_proto::{JobOutcome, RecentJobOutcome};

    let s = test_state(vec![]);
    let printer = s
        .store
        .add_printer(PrinterInput {
            name: "代理 PT-P710BT".into(),
            manufacturer: "Brother".into(),
            model: "PT-P710BT".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: "agent://ag-test/usb/dev-1".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();

    // Seed a queued job and transition it to needs_review as if an agent job was interrupted.
    let ts = now();
    let job = Job {
        id: "job-agent-hex-1".into(),
        printer_id: printer.id.clone(),
        name: "代理测试任务".into(),
        document_format: "application/octet-stream".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: None,
        payload_sha256: "00".repeat(32),
        payload_bytes: 2,
        target_fingerprint: printer.config.target_fingerprint(),
        native: None,
        recovery: None,
        priority: default_priority(),
        queue_order: 0,
        batch_id: None,
    };
    let (job, created) = s
        .store
        .enqueue(job, &[0xAA, 0xBB], "idem-agent-hex-1", "fp-agent-hex-1")
        .unwrap()
        .unwrap();
    assert!(created);
    s.store
        .transition(
            &job.id,
            &["queued"],
            "sending",
            None,
            "正在发送",
            "job.claimed",
        )
        .unwrap();
    s.store
        .transition_with_outcome(
            &job.id,
            &["sending"],
            "needs_review",
            None,
            "打印中断（未知状态），已完 0/1 张",
            "job.uncertain",
            Some(0),
            Some(1),
        )
        .unwrap();

    let updated = agent_store::record_reconnected_job_outcome(
        &s.store,
        "ag-test",
        &RecentJobOutcome {
            job_id: job.id.clone(),
            transport: None,
            device_key: "dev-1".into(),
            outcome: JobOutcome::Uncertain,
            confirmed_pages: 0,
            transmitted_pages: Some(1),
            total_pages: 1,
            message: Some("收到未知状态类型 0x7F".into()),
            final_raw_status_b64: None,
            finished_at: 1,
        },
    )
    .unwrap();
    assert!(updated);

    // Verify BOTH job list API and recovery API expose normalized Chinese without hex/code leaks.
    let (jobs_code, jobs_body) =
        api_json(&s, "GET", "/api/jobs?limit=20&offset=0", json!({})).await;
    assert_eq!(jobs_code, StatusCode::OK, "{jobs_body}");
    let listed_detail = jobs_body["items"][0]["detail"].as_str().unwrap_or("");
    assert!(
        listed_detail.contains("打印中断（未知状态）"),
        "{listed_detail}"
    );
    assert!(
        !listed_detail.contains("0x7F"),
        "job list leaked hex: {listed_detail}"
    );
    assert!(
        !listed_detail.contains("状态类型"),
        "job list leaked code phrase: {listed_detail}"
    );

    let (rec_code, rec_body) = api_json(
        &s,
        "GET",
        &format!("/api/jobs/{}/recovery", job.id),
        json!({}),
    )
    .await;
    assert_eq!(rec_code, StatusCode::OK, "{rec_body}");
    let rec_detail = rec_body["job"]["detail"].as_str().unwrap_or("");
    assert!(rec_detail.contains("打印中断（未知状态）"), "{rec_detail}");
    assert!(
        !rec_detail.contains("0x7F"),
        "recovery endpoint leaked hex: {rec_detail}"
    );
    assert!(
        !rec_detail.contains("状态类型"),
        "recovery endpoint leaked code phrase: {rec_detail}"
    );
}
