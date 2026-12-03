//! R3c regression tests verifying that direct IPP HTTP status codes (e.g. 503) and agent
//! failures never leak raw status codes across device status, job list, job detail, and recovery APIs.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{
    AppState,
    agent::store as agent_store,
    api,
    config::{Config, PortRange},
    model::{Job, PrinterInput, default_priority, now},
    models, worker,
};
use lp_agent_proto::{JobOutcome, RecentJobOutcome};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tower::ServiceExt;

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

fn assert_clean_chinese_user_text(label: &str, text: &str) {
    assert!(!text.trim().is_empty(), "{label}: text must not be empty");
    assert!(
        text.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
        "{label}: text must contain Chinese wording, got: {text:?}"
    );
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
            let tok = &text[start..i];
            if tok.bytes().any(|b| b.is_ascii_alphabetic()) {
                assert!(
                    is_whitelisted_ascii_token(tok),
                    "{label}: unexpected ASCII token {tok:?} in {text:?}"
                );
            }
        } else {
            i += 1;
        }
    }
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
    ipp.push(0x01);
    push_attr(&mut ipp, 0x47, "attributes-charset", b"utf-8");
    push_attr(&mut ipp, 0x48, "attributes-natural-language", b"en");
    ipp.push(0x04);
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
    ipp.push(0x03);
    let mut http = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        ipp.len()
    )
    .into_bytes();
    http.extend_from_slice(&ipp);
    http
}

async fn start_http_status_ipp_server(
    ready_for_attrs: bool,
    status_line: &'static str,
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
                let reply = if ready_for_attrs && op == 0x000b {
                    build_ipp_ready_response(req_id)
                } else {
                    format!(
                        "HTTP/1.1 {status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .into_bytes()
                };
                let _ = stream.write_all(&reply).await;
            });
        }
    });
    (port, handle)
}

#[tokio::test]
async fn direct_ipp_http_503_and_agent_errors_hide_status_codes_across_all_four_surfaces() {
    let (probe_503_port, probe_503_server) =
        start_http_status_ipp_server(false, "503 Service Unavailable").await;
    let (print_503_port, print_503_server) =
        start_http_status_ipp_server(true, "503 Service Unavailable").await;
    let s = test_state(vec![
        PortRange::single(probe_503_port),
        PortRange::single(print_503_port),
    ]);

    // === A. Direct IPP path returning HTTP 503 ===
    let (code, p1) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "直连 IPP-503 探测",
            "manufacturer": "Office",
            "model": "Generic",
            "adapter": "ipp",
            "endpoint": format!("ipp://127.0.0.1:{probe_503_port}/ipp/print"),
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{p1}");
    let p1_id = p1["id"].as_str().unwrap();

    let (pcode, pbody) = api_json(
        &s,
        "POST",
        &format!("/api/printers/{p1_id}/probe"),
        json!({}),
    )
    .await;
    assert_eq!(pcode, StatusCode::OK, "{pbody}");
    let probe_err = pbody["last_error"].as_str().unwrap_or("");
    assert_clean_chinese_user_text("direct ipp 503 probe last_error", probe_err);
    assert!(
        !probe_err.contains("503"),
        "device status leaked 503: {probe_err}"
    );

    let (lcode, printers_body) = api_json(&s, "GET", "/api/printers", Value::Null).await;
    assert_eq!(lcode, StatusCode::OK);
    let listed_p1 = printers_body
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == p1_id)
        .unwrap();
    let listed_last_err = listed_p1["last_error"].as_str().unwrap_or("");
    assert!(
        !listed_last_err.contains("503"),
        "printers list leaked 503: {listed_last_err}"
    );

    // Cancel job against HTTP 503 IPP printer
    let (_, cancel_job) = api_json(
        &s,
        "POST",
        "/api/jobs",
        json!({
            "printer_id": p1_id,
            "name": "直连503取消测试",
            "document_format": "application/pdf",
            "copies": 1,
            "payload_base64": STANDARD.encode(b"%PDF-1.4\n"),
            "idempotency_key": "direct-ipp-503-cancel",
        }),
    )
    .await;
    let cancel_job_id = cancel_job["id"].as_str().unwrap();
    s.store
        .transition(
            cancel_job_id,
            &["queued"],
            "submitted",
            Some(77),
            "已接收",
            "job.submission",
        )
        .unwrap()
        .unwrap();
    let (ccode, cbody) = api_json(
        &s,
        "POST",
        &format!("/api/jobs/{cancel_job_id}/cancel"),
        json!({}),
    )
    .await;
    assert_eq!(ccode, StatusCode::OK, "{cbody}");
    let cancel_detail = cbody["detail"].as_str().unwrap_or("");
    assert_clean_chinese_user_text("direct ipp 503 cancel detail", cancel_detail);
    assert!(
        !cancel_detail.contains("503"),
        "cancel detail leaked 503: {cancel_detail}"
    );

    // Direct IPP Print-Job returning HTTP 503 -> job list, job detail, and recovery API
    let (code, p2) = api_json(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name": "直连 IPP-503 打印",
            "manufacturer": "Office",
            "model": "Generic",
            "adapter": "ipp",
            "endpoint": format!("ipp://127.0.0.1:{print_503_port}/ipp/print"),
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{p2}");
    let p2_id = p2["id"].as_str().unwrap();
    let (_, print_job) = api_json(
        &s,
        "POST",
        "/api/jobs",
        json!({
            "printer_id": p2_id,
            "name": "直连503打印测试",
            "document_format": "application/pdf",
            "copies": 1,
            "payload_base64": STANDARD.encode(b"%PDF-1.4\n"),
            "idempotency_key": "direct-ipp-503-print",
        }),
    )
    .await;
    let print_job_id = print_job["id"].as_str().unwrap();
    let (claimed_job, claimed_printer) = s.store.claim().unwrap().unwrap();
    assert_eq!(claimed_job.id, print_job_id);
    worker::execute(&s, &claimed_job, &claimed_printer)
        .await
        .unwrap();

    let (jcode, jobs_body) = api_json(&s, "GET", "/api/jobs?limit=20&offset=0", Value::Null).await;
    assert_eq!(jcode, StatusCode::OK, "{jobs_body}");
    let direct_listed = jobs_body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == print_job_id)
        .unwrap();
    let direct_detail = direct_listed["detail"].as_str().unwrap_or("");
    assert_clean_chinese_user_text("direct ipp 503 job detail", direct_detail);
    assert!(
        !direct_detail.contains("503"),
        "job list/detail leaked 503: {direct_detail}"
    );

    let (rcode, rec_body) = api_json(
        &s,
        "GET",
        &format!("/api/jobs/{print_job_id}/recovery"),
        Value::Null,
    )
    .await;
    assert_eq!(rcode, StatusCode::OK, "{rec_body}");
    let rec_job_detail = rec_body["job"]["detail"].as_str().unwrap_or("");
    assert_clean_chinese_user_text("direct ipp 503 recovery job detail", rec_job_detail);
    assert!(
        !rec_job_detail.contains("503"),
        "recovery job detail leaked 503: {rec_job_detail}"
    );

    // === B. Agent path across all 4 surfaces (device status, job list, job detail, recovery API) ===
    let agent_printer = s
        .store
        .add_printer(PrinterInput {
            name: "代理标签机-503".into(),
            manufacturer: "Brother".into(),
            model: "PT-P710BT".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: "agent://ag-503/usb/dev-9".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    agent_store::mark_printer_offline_by_endpoint(
        &s.store,
        &agent_printer.config.endpoint,
        "设备返回异常状态 503",
    )
    .unwrap();
    let (_, printers_after_agent) = api_json(&s, "GET", "/api/printers", Value::Null).await;
    let listed_agent_p = printers_after_agent
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == agent_printer.id)
        .unwrap();
    let agent_last_err = listed_agent_p["last_error"].as_str().unwrap_or("");
    assert_clean_chinese_user_text("agent device status last_error", agent_last_err);
    assert!(
        !agent_last_err.contains("503"),
        "agent device status leaked 503: {agent_last_err}"
    );

    let ts = now();
    let agent_job = Job {
        id: "job-agent-503-1".into(),
        printer_id: agent_printer.id.clone(),
        name: "代理503测试任务".into(),
        document_format: "application/octet-stream".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: None,
        payload_sha256: "11".repeat(32),
        payload_bytes: 2,
        target_fingerprint: agent_printer.config.target_fingerprint(),
        native: None,
        recovery: None,
        priority: default_priority(),
        queue_order: 0,
        batch_id: None,
    };
    let (agent_job, created) = s
        .store
        .enqueue(
            agent_job,
            &[0xAA, 0xBB],
            "idem-agent-503-1",
            "fp-agent-503-1",
        )
        .unwrap()
        .unwrap();
    assert!(created);
    s.store
        .transition(
            &agent_job.id,
            &["queued"],
            "sending",
            None,
            "正在发送",
            "job.claimed",
        )
        .unwrap();
    s.store
        .transition_with_outcome(
            &agent_job.id,
            &["sending"],
            "needs_review",
            None,
            "打印中断（设备返回异常），已完 0/1 张",
            "job.uncertain",
            Some(0),
            Some(1),
        )
        .unwrap();
    agent_store::record_reconnected_job_outcome(
        &s.store,
        "ag-503",
        &RecentJobOutcome {
            job_id: agent_job.id.clone(),
            transport: None,
            device_key: "dev-9".into(),
            outcome: JobOutcome::Uncertain,
            confirmed_pages: 0,
            transmitted_pages: Some(1),
            total_pages: 1,
            message: Some("设备返回异常状态 503".into()),
            final_raw_status_b64: None,
            finished_at: 2,
        },
    )
    .unwrap();

    let (_, agent_jobs) = api_json(&s, "GET", "/api/jobs?limit=20&offset=0", Value::Null).await;
    let listed_agent_job = agent_jobs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == agent_job.id)
        .unwrap();
    let agent_job_detail = listed_agent_job["detail"].as_str().unwrap_or("");
    assert_clean_chinese_user_text("agent job list/detail", agent_job_detail);
    assert!(
        !agent_job_detail.contains("503"),
        "agent job detail leaked 503: {agent_job_detail}"
    );

    let (ar_code, ar_body) = api_json(
        &s,
        "GET",
        &format!("/api/jobs/{}/recovery", agent_job.id),
        Value::Null,
    )
    .await;
    assert_eq!(ar_code, StatusCode::OK, "{ar_body}");
    let ar_job_detail = ar_body["job"]["detail"].as_str().unwrap_or("");
    let ar_printer_err = ar_body["original_printer"]["last_error"]
        .as_str()
        .unwrap_or("");
    assert!(
        !ar_job_detail.contains("503"),
        "agent recovery job detail leaked 503: {ar_job_detail}"
    );
    assert!(
        !ar_printer_err.contains("503"),
        "agent recovery printer last_error leaked 503: {ar_printer_err}"
    );

    probe_503_server.abort();
    print_503_server.abort();
}
