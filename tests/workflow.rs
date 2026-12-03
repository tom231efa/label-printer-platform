//! End-to-end API → SQLite → worker → loopback printer simulations.
//! All printer connections are loopback. The historical job fixture uses a private SQLite file.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{AppState, api, config::Config, model::Job, worker};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tower::ServiceExt;

fn app() -> (AppState, Router) {
    app_with_database(":memory:".into())
}

fn app_with_database(database: std::path::PathBuf) -> (AppState, Router) {
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database,
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: false,
        workers: 4,
        public_origin: None,
        allowed_ports: vec![label_printer_platform::config::PortRange::range(
            1024, 65535,
        )],
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    (state.clone(), api::router(state))
}

async fn call(
    router: &Router,
    token: Option<&str>,
    method: Method,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = match payload {
        Some(value) => {
            request = request.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&value).unwrap())
        }
        None => Body::empty(),
    };
    let response = router
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    )
}

async fn printer(router: &Router, state: &AppState, adapter: &str, endpoint: &str) -> String {
    let (status, value) = call(router, Some(&state.config.token), Method::POST, "/api/printers", Some(json!({
        "name":"Loopback protocol fixture", "manufacturer":"Test fixture", "model":"Test fixture",
        "location":"In-process integration test", "adapter":adapter, "endpoint":endpoint,
        "web_url":null, "media_width_mm":null, "enabled":true,
    }))).await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    value["id"].as_str().unwrap().to_owned()
}

async fn enqueue(
    router: &Router,
    state: &AppState,
    printer_id: &str,
    format: &str,
    payload: &[u8],
) -> Job {
    let (status, value) = call(
        router,
        Some(&state.config.token),
        Method::POST,
        "/api/jobs",
        Some(json!({
            "printer_id":printer_id, "name":"Workflow fixture", "document_format":format,
            "copies":1, "payload_base64":STANDARD.encode(payload),
            "idempotency_key":uuid::Uuid::new_v4().to_string(),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    serde_json::from_value(value).unwrap()
}

async fn wait_status(state: &AppState, id: &str, expected: &str) -> Job {
    timeout(Duration::from_secs(9), async {
        loop {
            let job = state.store.job(id).unwrap().unwrap();
            if job.status == expected {
                return job;
            }
            sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "Expected {expected}; observed {:?}",
            state.store.job(id).unwrap()
        )
    })
}

struct RunningWorker {
    stop: watch::Sender<bool>,
    ticks: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}
impl RunningWorker {
    fn start(state: AppState) -> Self {
        let (stop, receive) = watch::channel(false);
        let ticks = Arc::new(AtomicUsize::new(0));
        Self {
            stop,
            ticks,
            task: tokio::spawn(worker::run(state, receive)),
        }
    }
    fn start_observed(state: AppState, poll_interval: Duration) -> Self {
        let (stop, receive) = watch::channel(false);
        let ticks = Arc::new(AtomicUsize::new(0));
        let tick_counter = ticks.clone();
        Self {
            stop,
            ticks,
            task: tokio::spawn(worker::run_with_poll_interval(
                state,
                receive,
                poll_interval,
                Some(tick_counter),
            )),
        }
    }
    async fn wait_ticks(&self, count: usize) {
        let target = self.ticks.load(Ordering::SeqCst) + count;
        timeout(Duration::from_secs(10), async {
            while self.ticks.load(Ordering::SeqCst) < target {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("worker did not advance enough poll cycles");
    }
    async fn finish(mut self) {
        self.stop.send(true).unwrap();
        timeout(Duration::from_secs(10), &mut self.task)
            .await
            .unwrap()
            .unwrap();
    }
}
impl Drop for RunningWorker {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        self.task.abort();
    }
}

struct PrinterServer {
    endpoint: String,
    task: JoinHandle<()>,
    submissions: Arc<AtomicUsize>,
}
impl Drop for PrinterServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn raw_printer() -> (PrinterServer, mpsc::UnboundedReceiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let submissions = Arc::new(AtomicUsize::new(0));
    let counter = submissions.clone();
    let (send, receive) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            timeout(Duration::from_secs(3), socket.read_to_end(&mut bytes))
                .await
                .unwrap()
                .unwrap();
            // Empty TCP sessions are connectivity probes, not print jobs.
            if !bytes.is_empty() {
                counter.fetch_add(1, Ordering::SeqCst);
                if send.send(bytes).is_err() {
                    break;
                }
            }
        }
    });
    (
        PrinterServer {
            endpoint,
            task,
            submissions,
        },
        receive,
    )
}

#[tokio::test]
async fn raw_dispatch_blocks_same_printer_until_audited_manual_resolution() {
    let (state, router) = app();
    let (fake, mut received) = raw_printer().await;
    let printer_id = printer(&router, &state, "raw_tcp", &fake.endpoint).await;
    let first_payload = b"already-encoded-device-data-one";
    let second_payload = b"already-encoded-device-data-two";
    let first = enqueue(
        &router,
        &state,
        &printer_id,
        "application/octet-stream",
        first_payload,
    )
    .await;
    let second = enqueue(
        &router,
        &state,
        &printer_id,
        "application/octet-stream",
        second_payload,
    )
    .await;
    let runner = RunningWorker::start_observed(state.clone(), Duration::from_millis(15));
    wait_status(&state, &first.id, "submitted_unconfirmed").await;
    assert_eq!(
        timeout(Duration::from_secs(10), received.recv())
            .await
            .unwrap()
            .unwrap(),
        first_payload
    );
    runner.wait_ticks(4).await;
    assert_eq!(
        state.store.job(&second.id).unwrap().unwrap().status,
        "queued"
    );
    assert_eq!(fake.submissions.load(Ordering::SeqCst), 1);

    let (status, resolved) = call(
        &router,
        Some(&state.config.token),
        Method::POST,
        &format!("/api/jobs/{}/resolve", first.id),
        Some(json!({"outcome":"completed","note":"Operator checked physical output"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resolved}");
    assert_eq!(resolved["status"], "completed");
    wait_status(&state, &second.id, "submitted_unconfirmed").await;
    assert_eq!(
        timeout(Duration::from_secs(2), received.recv())
            .await
            .unwrap()
            .unwrap(),
        second_payload
    );
    assert_eq!(fake.submissions.load(Ordering::SeqCst), 2);
    let (status, audit) = call(
        &router,
        Some(&state.config.token),
        Method::GET,
        "/api/audit",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(audit["items"].as_array().unwrap().iter().any(|event| event["action"] == "job.manual_resolution" && event["subject"] == first.id));
    runner.finish().await;
}

async fn read_http_body(socket: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 4096];
    let (start, length) = loop {
        let count = socket.read(&mut buffer).await.unwrap();
        assert!(count > 0, "HTTP request closed before headers");
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            let header = std::str::from_utf8(&bytes[..end]).unwrap();
            let length: usize = header
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap();
            break (end + 4, length);
        }
    };
    while bytes.len() < start + length {
        let count = socket.read(&mut buffer).await.unwrap();
        assert!(count > 0, "HTTP request closed before body");
        bytes.extend_from_slice(&buffer[..count]);
    }
    bytes[start..start + length].to_vec()
}

fn attribute(bytes: &mut Vec<u8>, tag: u8, name: &str, value: &[u8]) {
    bytes.push(tag);
    bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&(value.len() as u16).to_be_bytes());
    bytes.extend_from_slice(value);
}

// Independent minimal fixture encoder based on RFC 8010 wire tags; it does not
// call the production decoder/encoder to generate expected bytes.
fn ipp_response(request: &[u8], final_reason: &str, job_state: i32) -> Vec<u8> {
    let operation = u16::from_be_bytes([request[2], request[3]]);
    let mut bytes = vec![1, 1, 0, 0];
    bytes.extend_from_slice(&request[4..8]);
    bytes.push(1);
    attribute(&mut bytes, 0x47, "attributes-charset", b"utf-8");
    attribute(&mut bytes, 0x48, "attributes-natural-language", b"en");
    match operation {
        0x000b => {
            bytes.push(4);
            attribute(&mut bytes, 0x42, "printer-name", b"IPP loopback fixture");
            attribute(&mut bytes, 0x23, "printer-state", &3_i32.to_be_bytes());
            attribute(&mut bytes, 0x22, "printer-is-accepting-jobs", &[1]);
            attribute(
                &mut bytes,
                0x49,
                "document-format-supported",
                b"application/pdf",
            );
            for (index, operation) in [2_i32, 8, 9, 11].iter().enumerate() {
                attribute(
                    &mut bytes,
                    0x23,
                    if index == 0 {
                        "operations-supported"
                    } else {
                        ""
                    },
                    &operation.to_be_bytes(),
                );
            }
            attribute(
                &mut bytes,
                0x33,
                "copies-supported",
                &[0, 0, 0, 1, 0, 0, 0, 100],
            );
        }
        0x0002 => {
            assert!(request.ends_with(b"%PDF-workflow-fixture"));
            bytes.push(2);
            attribute(&mut bytes, 0x21, "job-id", &123_i32.to_be_bytes());
            attribute(&mut bytes, 0x23, "job-state", &3_i32.to_be_bytes());
        }
        0x0009 => {
            bytes.push(2);
            attribute(&mut bytes, 0x23, "job-state", &job_state.to_be_bytes());
            attribute(
                &mut bytes,
                0x44,
                "job-state-reasons",
                final_reason.as_bytes(),
            );
        }
        _ => panic!("Unexpected test fixture operation {operation}"),
    }
    bytes.push(3);
    bytes
}

async fn ipp_printer(final_reason: &'static str, drop_submission_reply: bool) -> PrinterServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ipp://{}/ipp/print", listener.local_addr().unwrap());
    let submissions = Arc::new(AtomicUsize::new(0));
    let counter = submissions.clone();
    let task = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let body = timeout(Duration::from_secs(3), read_http_body(&mut socket))
                .await
                .unwrap();
            if body[2..4] == [0, 2] {
                counter.fetch_add(1, Ordering::SeqCst);
                if drop_submission_reply {
                    continue;
                }
            }
            let reply = ipp_response(&body, final_reason, 9);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                reply.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(&reply).await.unwrap();
        }
    });
    PrinterServer {
        endpoint,
        task,
        submissions,
    }
}

#[tokio::test]
async fn ipp_worker_monitor_finishes_success_and_reports_device_completion_errors() {
    let (state, router) = app();
    let success = ipp_printer("job-completed-successfully", false).await;
    let failure = ipp_printer("job-completed-with-errors", false).await;
    let success_id = printer(&router, &state, "ipp", &success.endpoint).await;
    let failure_id = printer(&router, &state, "ipp", &failure.endpoint).await;
    let successful = enqueue(
        &router,
        &state,
        &success_id,
        "application/pdf",
        b"%PDF-workflow-fixture",
    )
    .await;
    let failed = enqueue(
        &router,
        &state,
        &failure_id,
        "application/pdf",
        b"%PDF-workflow-fixture",
    )
    .await;
    let runner = RunningWorker::start(state.clone());
    let finished = wait_status(&state, &successful.id, "completed").await;
    assert_eq!(finished.remote_job_id, Some(123));
    let failed = wait_status(&state, &failed.id, "failed").await;
    assert!(finished.detail.unwrap().contains("已完成"));
    assert!(failed.detail.unwrap().contains("有错误"));
    assert_eq!(success.submissions.load(Ordering::SeqCst), 1);
    assert_eq!(failure.submissions.load(Ordering::SeqCst), 1);
    runner.finish().await;
}

#[tokio::test]
async fn dropped_ipp_reply_requires_review_and_is_never_automatically_resubmitted() {
    let (state, router) = app();
    let fake = ipp_printer("job-completed-successfully", true).await;
    let printer_id = printer(&router, &state, "ipp", &fake.endpoint).await;
    let first = enqueue(
        &router,
        &state,
        &printer_id,
        "application/pdf",
        b"%PDF-workflow-fixture",
    )
    .await;
    let second = enqueue(
        &router,
        &state,
        &printer_id,
        "application/pdf",
        b"%PDF-workflow-fixture",
    )
    .await;
    let runner = RunningWorker::start_observed(state.clone(), Duration::from_millis(15));
    let uncertain = wait_status(&state, &first.id, "needs_review").await;
    assert!(uncertain.remote_job_id.is_none());
    runner.wait_ticks(4).await;
    assert_eq!(fake.submissions.load(Ordering::SeqCst), 1);
    assert_eq!(
        state.store.job(&second.id).unwrap().unwrap().status,
        "queued"
    );
    assert!(state.store.claim().unwrap().is_none());
    runner.finish().await;
}

#[tokio::test]
async fn api_authentication_rejects_missing_or_wrong_credentials_without_mutation() {
    let (state, router) = app();
    for token in [None, Some("not-an-accepted-test-credential")] {
        for path in ["/api/overview", "/api/printers", "/api/jobs", "/api/audit"] {
            assert_eq!(
                call(&router, token, Method::GET, path, None).await.0,
                StatusCode::UNAUTHORIZED
            );
        }
        assert_eq!(
            call(&router, token, Method::POST, "/api/jobs", Some(json!({})))
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(state.store.counts().unwrap()["printers"], 0);
    assert_eq!(state.store.counts().unwrap()["queued"], 0);
    assert_eq!(
        call(&router, None, Method::GET, "/healthz", None).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn equivalent_endpoint_spellings_cannot_bypass_device_queue_serialization() {
    for (adapter, first, alias) in [
        ("raw_tcp", "tcp://127.0.0.1:9100", "tcp://127.0.0.1:9100/"),
        (
            "ipp",
            "ipp://127.0.0.1/ipp/print",
            "ipp://127.0.0.1:631/ipp/print",
        ),
    ] {
        let (state, router) = app();
        printer(&router, &state, adapter, first).await;
        let (status, value) = call(
            &router,
            Some(&state.config.token),
            Method::POST,
            "/api/printers",
            Some(json!({
                "name":"Alias fixture", "manufacturer":"Test fixture", "model":"Test fixture",
                "location":"", "adapter":adapter, "endpoint":alias,
                "web_url":null, "media_width_mm":null, "enabled":true,
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CONFLICT,
            "Equivalent {adapter} endpoint was accepted: {value}"
        );
        assert_eq!(state.store.counts().unwrap()["printers"], 1);
    }
}

#[tokio::test]
async fn successful_processing_poll_refreshes_liveness_before_a_single_failure() {
    let database =
        std::env::temp_dir().join(format!("label-ipp-history-{}.db", uuid::Uuid::new_v4()));
    let (state, router) = app_with_database(database.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ipp://{}/ipp/print", listener.local_addr().unwrap());
    let fake = tokio::spawn(async move {
        for fail in [false, true] {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_http_body(&mut socket).await;
            assert_eq!(&request[2..4], &[0, 9], "only job status queries expected");
            if fail {
                socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
            } else {
                let reply = ipp_response(&request, "job-printing", 5);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.len()
                );
                socket.write_all(header.as_bytes()).await.unwrap();
                socket.write_all(&reply).await.unwrap();
            }
        }
    });
    let printer_id = printer(&router, &state, "ipp", &endpoint).await;
    let printer = state.store.printer(&printer_id).unwrap().unwrap();
    let old = label_printer_platform::model::now() - 600;
    // Model a persisted job that the previous process submitted ten minutes ago.
    let historical = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id,
        name: "Long-running device task".into(),
        document_format: "application/pdf".into(),
        copies: 1,
        status: "submitted".into(),
        created_at: old,
        updated_at: old,
        remote_job_id: Some(123),
        detail: None,
        payload_sha256: label_printer_platform::model::digest_hex(b"%PDF-workflow-fixture"),
        payload_bytes: b"%PDF-workflow-fixture".len(),
        target_fingerprint: printer.config.target_fingerprint(),
        recovery: None,
        native: None,
        priority: label_printer_platform::model::default_priority(),
        queue_order: 0,
        batch_id: None,
    };
    let queued = Job {
        status: "queued".into(),
        remote_job_id: None,
        ..historical.clone()
    };
    let (queued, _) = state
        .store
        .enqueue(
            queued,
            b"%PDF-workflow-fixture",
            "processing-liveness",
            "fixture-content",
        )
        .unwrap()
        .unwrap();
    let historical = Job {
        queue_order: queued.queue_order,
        ..historical
    };
    {
        let fixture = rusqlite::Connection::open(&database).unwrap();
        assert_eq!(
            fixture
                .execute(
                    "UPDATE jobs SET status=?1, data=?2 WHERE id=?3",
                    rusqlite::params![
                        historical.status,
                        serde_json::to_string(&historical).unwrap(),
                        historical.id
                    ]
                )
                .unwrap(),
            1
        );
    }
    assert_eq!(
        state.store.job(&historical.id).unwrap().unwrap().updated_at,
        old
    );
    let audit_before = state.store.audits(&Default::default()).unwrap()["total"].clone();
    worker::poll_one(&state, &historical).await.unwrap();
    let refreshed = state.store.job(&historical.id).unwrap().unwrap();
    assert_eq!(refreshed.status, "submitted");
    assert!(
        refreshed.updated_at > old + 300,
        "successful processing query must reset the silence window"
    );
    assert!(refreshed.detail.as_deref().unwrap().contains("设备处理中"));
    assert_eq!(
        state.store.audits(&Default::default()).unwrap()["total"],
        audit_before,
        "liveness polling must not flood the audit log"
    );
    worker::poll_one(&state, &refreshed).await.unwrap();
    let after_failure = state.store.job(&historical.id).unwrap().unwrap();
    assert_eq!(
        after_failure.status, "submitted",
        "one HTTP failure after a successful poll is not sustained silence"
    );
    assert_eq!(after_failure.updated_at, refreshed.updated_at);
    assert_eq!(
        state.store.audits(&Default::default()).unwrap()["total"],
        audit_before
    );
    timeout(Duration::from_secs(3), fake)
        .await
        .unwrap()
        .unwrap();
    drop(router);
    drop(state);
    std::fs::remove_file(&database).unwrap();
    std::fs::remove_file(database.with_extension("lock")).unwrap();
}
