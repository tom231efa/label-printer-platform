//! Regression tests for pre-beta backend hardening items.
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use label_printer_platform::{
    AppState, api,
    config::{Config, PortRange},
    model::PrinterInput,
    worker,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tower::ServiceExt;

fn state_with(allow_loopback: bool, workers: usize, allowed_ports: Vec<PortRange>) -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback,
        allow_http_login: false,
        workers,
        public_origin: None,
        allowed_ports,
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap()
}

fn test_state() -> AppState {
    state_with(true, 2, Vec::new())
}

#[tokio::test]
async fn heavy_uploads_reject_before_reading_body_when_busy_and_keep_light_routes_responsive() {
    let state = test_state();
    let router = api::router(state.clone());
    let bearer = format!("Bearer {}", state.config.token);

    // Exhaust CPU processing permits: malformed JSON on heavy upload endpoints must return 429
    // before body deserialization (never 422), while unauthenticated requests still return 401.
    let held_cpu = state.processing.clone().try_acquire_many_owned(2).unwrap();
    let heavy_paths = [
        (Method::POST, "/api/data/import"),
        (Method::POST, "/api/images/monochrome"),
        (Method::POST, "/api/labels/identify"),
        (Method::POST, "/api/barcodes/decode"),
        (Method::POST, "/api/export/pdf"),
        (Method::POST, "/api/data/export-xlsx"),
        (Method::POST, "/api/data/export-csv"),
        (Method::POST, "/api/jobs"),
        (Method::POST, "/api/jobs/batch"),
        (Method::POST, "/api/jobs/native"),
        (Method::POST, "/api/print/preview"),
        (Method::POST, "/api/templates"),
        (Method::POST, "/api/datasets"),
        (
            Method::PUT,
            "/api/drafts/00000000-0000-4000-8000-000000000001",
        ),
    ];
    for (method, path) in heavy_paths {
        let unauth = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method.clone())
                    .uri(path)
                    .header("content-type", "application/json")
                    .body(Body::from("{malformed"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED, "{path}");

        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("authorization", &bearer)
                    .header("content-type", "application/json")
                    .body(Body::from("{malformed"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::TOO_MANY_REQUESTS,
            "{path} must reject before JSON parsing"
        );
        assert!(response.headers().contains_key(header::RETRY_AFTER));
        let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error"], "处理繁忙，请稍后重试");
    }

    // Light GET endpoints on shared paths (/api/jobs, /api/templates, /api/datasets, /api/overview)
    // remain unaffected when upload/processing slots are full.
    for path in [
        "/api/overview",
        "/api/jobs",
        "/api/templates",
        "/api/datasets",
        "/api/drafts",
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::GET)
                    .uri(path)
                    .header("authorization", &bearer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    drop(held_cpu);

    // Real TCP test: two slow/stalled upload bodies hold both upload slots before body completion;
    // a third heavy upload is immediately rejected with 429 without reading its body, while GET
    // succeeds immediately. Dropping the stalled connections frees the slots.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_router = api::router(state.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, server_router).await.unwrap();
    });

    let mut stalled = Vec::new();
    for _ in 0..2 {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        let head = format!(
            "POST /api/data/import HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {bearer}\r\nContent-Type: application/json\r\nContent-Length: 1000000\r\n\r\n{{\"filename\":\"a.csv\""
        );
        sock.write_all(head.as_bytes()).await.unwrap();
        stalled.push(sock);
    }
    timeout(Duration::from_secs(3), async {
        while state.uploads.available_permits() != 0 {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("two stalled uploads must occupy both pre-body upload slots");
    assert_eq!(state.processing.available_permits(), 2);

    // A third heavy upload with an incomplete 20 MiB Content-Length must get an immediate 429
    // before the server attempts to read the body.
    let mut third = TcpStream::connect(addr).await.unwrap();
    let third_head = format!(
        "POST /api/images/monochrome HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {bearer}\r\nContent-Type: application/json\r\nContent-Length: 20000000\r\n\r\n"
    );
    third.write_all(third_head.as_bytes()).await.unwrap();
    let mut reply_buf = vec![0u8; 4096];
    let n = timeout(Duration::from_secs(2), third.read(&mut reply_buf))
        .await
        .expect("429 response must arrive immediately without waiting for body")
        .unwrap();
    let reply = String::from_utf8_lossy(&reply_buf[..n]);
    assert!(reply.starts_with("HTTP/1.1 429"), "{reply}");
    assert!(reply.contains("处理繁忙，请稍后重试"), "{reply}");
    drop(third);

    // Light GET remains responsive over TCP.
    let mut light = TcpStream::connect(addr).await.unwrap();
    let light_req = format!(
        "GET /api/overview HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {bearer}\r\nConnection: close\r\n\r\n"
    );
    light.write_all(light_req.as_bytes()).await.unwrap();
    let mut light_buf = vec![0u8; 4096];
    let ln = timeout(Duration::from_secs(2), light.read(&mut light_buf))
        .await
        .unwrap()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&light_buf[..ln]).starts_with("HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&light_buf[..ln])
    );

    // Closing the two stalled clients releases upload slots cleanly.
    drop(stalled);
    timeout(Duration::from_secs(3), async {
        while state.uploads.available_permits() != 2 {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("closing stalled uploads must release upload slots");

    // Existing 30 MiB body limit still rejects oversized bodies and releases its slot.
    let oversized = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/data/import")
                .header("authorization", &bearer)
                .header("content-type", "application/json")
                .body(Body::from(vec![b' '; 30 * 1024 * 1024 + 1]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(oversized.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(state.uploads.available_permits(), 2);

    // Normal bad JSON returns 400/422 once slots are free and releases its slot.
    let bad_json = router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/data/import")
                .header("authorization", &bearer)
                .header("content-type", "application/json")
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_json.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(state.uploads.available_permits(), 2);

    server.abort();
}

#[tokio::test]
async fn endpoint_port_and_address_policy_is_enforced_across_crud_polling_and_discovery() {
    let state = state_with(false, 1, Vec::new());
    let router = api::router(state.clone());
    let bearer = format!("Bearer {}", state.config.token);

    let send = |method: Method, path: String, body: Value| {
        let router = router.clone();
        let bearer = bearer.clone();
        async move {
            let response = router
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(path)
                        .header("authorization", bearer)
                        .header("content-type", "application/json")
                        .body(Body::from(body.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
            let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            (status, value)
        }
    };

    // Disallowed non-printing ports, loopback, link-local, and cloud metadata are rejected on add.
    for (adapter, endpoint, web_url) in [
        ("raw_tcp", "tcp://192.168.10.5:22", None),
        ("raw_tcp", "tcp://192.168.10.5:6379", None),
        ("raw_tcp", "tcp://192.168.10.5:9101", None),
        ("ipp", "ipp://192.168.10.5:80/ipp/print", None),
        ("ipp", "ipp://192.168.10.5:8080/ipp/print", None),
        ("ipp", "ipps://192.168.10.5:8443/ipp/print", None),
        ("raw_tcp", "tcp://127.0.0.1:9100", None),
        ("raw_tcp", "tcp://169.254.169.254:9100", None),
        ("ipp", "ipp://[fd00:ec2::254]/ipp/print", None),
        ("ipp", "ipp://[fe80::1]/ipp/print", None),
        (
            "raw_tcp",
            "tcp://192.168.10.5:9100",
            Some("http://192.168.10.5:6379/"),
        ),
    ] {
        let (code, body) = send(
            Method::POST,
            "/api/printers".into(),
            json!({
                "name": "Rejected target",
                "manufacturer": "Test",
                "model": "Test",
                "adapter": adapter,
                "endpoint": endpoint,
                "web_url": web_url,
                "enabled": true
            }),
        )
        .await;
        assert_eq!(
            code,
            StatusCode::BAD_REQUEST,
            "{adapter} {endpoint}: {body}"
        );
    }

    // Standard printing ports succeed on add; editing to a non-printing port is rejected.
    let (code, created) = send(
        Method::POST,
        "/api/printers".into(),
        json!({
            "name": "Allowed RAW",
            "manufacturer": "Test",
            "model": "Test",
            "adapter": "raw_tcp",
            "endpoint": "tcp://192.168.10.5:9100",
            "web_url": "http://192.168.10.5/",
            "enabled": true
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();
    let (code, body) = send(
        Method::PUT,
        format!("/api/printers/{id}"),
        json!({
            "name": "Allowed RAW",
            "manufacturer": "Test",
            "model": "Test",
            "adapter": "raw_tcp",
            "endpoint": "tcp://192.168.10.5:9101",
            "web_url": null,
            "enabled": true
        }),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");

    // Discovery rejects loopback, link-local, and cloud metadata ranges over HTTP.
    for range in [
        "127.0.0.1",
        "169.254.169.254",
        "169.254.0.0/24",
        "100.100.100.200",
    ] {
        let (code, body) = send(
            Method::POST,
            "/api/discovery".into(),
            json!({"range": range}),
        )
        .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{range}: {body}");
    }

    // Polling enforces the same port constraint even for a pre-existing DB record without touching TCP.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let disallowed_port = listener.local_addr().unwrap().port();
    let poll_state = state_with(true, 1, Vec::new());
    let legacy = poll_state
        .store
        .add_printer(PrinterInput {
            name: "Legacy non-standard port".into(),
            manufacturer: "Test".into(),
            model: "Test".into(),
            location: String::new(),
            adapter: "raw_tcp".into(),
            endpoint: format!("tcp://127.0.0.1:{disallowed_port}"),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap();
    worker::probe(&poll_state, &legacy).await.unwrap();
    let observed = poll_state.store.printer(&legacy.id).unwrap().unwrap();
    assert_eq!(observed.status, "offline");
    assert!(
        observed
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("端口")
    );
    assert!(
        timeout(Duration::from_millis(80), listener.accept())
            .await
            .is_err(),
        "polling must not open TCP to a disallowed port"
    );

    // Explicit allowed_ports permits that exact non-standard port during probing.
    let allowed_state = state_with(true, 1, vec![PortRange::single(disallowed_port)]);
    let allowed_printer = allowed_state.store.add_printer(legacy.config).unwrap();
    let accept_task = tokio::spawn(async move {
        timeout(Duration::from_secs(2), listener.accept())
            .await
            .unwrap()
            .unwrap();
    });
    worker::probe(&allowed_state, &allowed_printer)
        .await
        .unwrap();
    accept_task.await.unwrap();
    assert_eq!(
        allowed_state
            .store
            .printer(&allowed_printer.id)
            .unwrap()
            .unwrap()
            .status,
        "port_ready"
    );
}

#[tokio::test]
async fn login_rate_limit_enforces_hard_source_and_global_caps_under_concurrency_without_lockout() {
    use axum::extract::ConnectInfo;
    use label_printer_platform::auth::{LOGIN_GLOBAL_LIMIT, LOGIN_SOURCE_LIMIT, LOGIN_WINDOW};
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use tokio::task::JoinSet;

    let state = test_state();
    let router = api::router(state.clone());

    let login_from = |router: axum::Router, ip: Ipv4Addr, key: String| async move {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/auth/login")
            .header("host", "127.0.0.1:8080")
            .header("origin", "http://127.0.0.1:8080")
            .header("content-type", "application/json")
            .body(Body::from(json!({"access_key": key}).to_string()))
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(IpAddr::V4(ip), 40000)));
        router.oneshot(req).await.unwrap().status()
    };

    // 1. Concurrent burst from one source cannot bypass the per-source hard cap (10).
    let attacker_a = Ipv4Addr::new(192, 168, 50, 10);
    let mut burst = JoinSet::new();
    for _ in 0..25 {
        burst.spawn(login_from(router.clone(), attacker_a, "wrong-key-a".into()));
    }
    let mut unauth_count = 0usize;
    let mut limited_count = 0usize;
    while let Some(res) = burst.join_next().await {
        match res.unwrap() {
            StatusCode::UNAUTHORIZED => unauth_count += 1,
            StatusCode::TOO_MANY_REQUESTS => limited_count += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(unauth_count, LOGIN_SOURCE_LIMIT);
    assert_eq!(limited_count, 25 - LOGIN_SOURCE_LIMIT);

    // Source A is rejected even with the valid key during the window.
    assert_eq!(
        login_from(router.clone(), attacker_a, state.config.token.clone()).await,
        StatusCode::TOO_MANY_REQUESTS
    );

    // 2. A distinct source B is unaffected by Source A and can log in with the valid key.
    let admin_b = Ipv4Addr::new(192, 168, 50, 20);
    assert_eq!(
        login_from(router.clone(), admin_b, state.config.token.clone()).await,
        StatusCode::OK
    );

    // 3. Distributed concurrent burst across additional sources cannot bypass the global cap (30).
    // Source A already consumed 10 global slots; 40 concurrent attempts across 4 sources may only
    // record 20 more failures before hitting the global hard cap of 30.
    let mut dist = JoinSet::new();
    for offset in 0..4u8 {
        let ip = Ipv4Addr::new(192, 168, 50, 30 + offset);
        for _ in 0..10 {
            dist.spawn(login_from(router.clone(), ip, "wrong-distributed".into()));
        }
    }
    let mut dist_unauth = 0usize;
    let mut dist_limited = 0usize;
    while let Some(res) = dist.join_next().await {
        match res.unwrap() {
            StatusCode::UNAUTHORIZED => dist_unauth += 1,
            StatusCode::TOO_MANY_REQUESTS => dist_limited += 1,
            other => panic!("unexpected status {other}"),
        }
    }
    assert_eq!(dist_unauth, LOGIN_GLOBAL_LIMIT - LOGIN_SOURCE_LIMIT);
    assert_eq!(dist_limited, 40 - (LOGIN_GLOBAL_LIMIT - LOGIN_SOURCE_LIMIT));

    // Even a brand new source C with the valid key (and Bearer token) is rejected during the window.
    let fresh_c = Ipv4Addr::new(192, 168, 50, 99);
    assert_eq!(
        login_from(router.clone(), fresh_c, state.config.token.clone()).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    let mut bearer_req = Request::builder()
        .method(Method::GET)
        .uri("/api/overview")
        .header("authorization", format!("Bearer {}", state.config.token))
        .body(Body::empty())
        .unwrap();
    bearer_req
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(IpAddr::V4(fresh_c), 40001)));
    assert_eq!(
        router.clone().oneshot(bearer_req).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );

    // 4. Rejected 429 attempts do not extend the window: advancing 60s lifts the block cleanly.
    state.sessions.advance_clock(LOGIN_WINDOW);
    assert_eq!(
        login_from(router.clone(), attacker_a, state.config.token.clone()).await,
        StatusCode::OK
    );
    assert_eq!(
        login_from(router.clone(), fresh_c, state.config.token.clone()).await,
        StatusCode::OK
    );

    // 5. Real TCP server with ConnectInfo extracts peer IP end-to-end.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let tcp_state = test_state();
    let tcp_token = tcp_state.config.token.clone();
    let server_router = api::router(tcp_state.clone());
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            server_router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let origin = format!("http://{addr}");
    for _ in 0..LOGIN_SOURCE_LIMIT {
        let resp = client
            .post(format!("{origin}/auth/login"))
            .header("origin", &origin)
            .header("content-type", "application/json")
            .body(json!({"access_key": "wrong-over-tcp"}).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked = client
        .post(format!("{origin}/auth/login"))
        .header("origin", &origin)
        .header("content-type", "application/json")
        .body(json!({"access_key": tcp_token}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
    server.abort();
}

#[tokio::test]
async fn same_host_raw_and_ipp_registrations_share_device_mutex_and_block_device_ops() {
    use label_printer_platform::model::{Job, now};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::sync::oneshot;

    let raw_listener = TcpListener::bind("127.0.0.42:0").await.unwrap();
    let ipp_listener = TcpListener::bind("127.0.0.42:0").await.unwrap();
    let raw_port = raw_listener.local_addr().unwrap().port();
    let ipp_port = ipp_listener.local_addr().unwrap().port();

    let state = state_with(
        true,
        2,
        vec![PortRange::single(raw_port), PortRange::single(ipp_port)],
    );

    let raw_printer = state
        .store
        .add_printer(PrinterInput {
            name: "Same host RAW".into(),
            manufacturer: "Test".into(),
            model: "Test".into(),
            location: String::new(),
            adapter: "raw_tcp".into(),
            endpoint: format!("tcp://127.0.0.42:{raw_port}"),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap();
    let ipp_printer = state
        .store
        .add_printer(PrinterInput {
            name: "Same host IPP".into(),
            manufacturer: "Test".into(),
            model: "Test".into(),
            location: String::new(),
            adapter: "ipp".into(),
            endpoint: format!("ipp://127.0.0.42:{ipp_port}/ipp/print"),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap();
    let epson_printer = state
        .store
        .add_printer(PrinterInput {
            name: "Same host Epson".into(),
            manufacturer: "Epson".into(),
            model: "LW-Z5000".into(),
            location: String::new(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.42:9100".into(),
            web_url: None,
            media_width_mm: Some(24),
            enabled: true,
        })
        .unwrap();

    let enqueue =
        |printer: &label_printer_platform::model::Printer, format: &str, payload: &[u8]| {
            let id = uuid::Uuid::new_v4().to_string();
            let job = Job {
                id: id.clone(),
                printer_id: printer.id.clone(),
                name: "Same host job".into(),
                document_format: format.into(),
                copies: 1,
                status: "queued".into(),
                created_at: now(),
                updated_at: now(),
                remote_job_id: None,
                detail: None,
                payload_sha256: "fixture".into(),
                payload_bytes: payload.len(),
                target_fingerprint: printer.config.target_fingerprint(),
                native: None,
                recovery: None,
                priority: 50,
                queue_order: 0,
                batch_id: None,
            };
            state
                .store
                .enqueue(job, payload, &id, "fp")
                .unwrap()
                .unwrap()
                .0
        };

    let raw_job = enqueue(&raw_printer, "application/octet-stream", b"raw-bytes");
    let ipp_job = enqueue(&ipp_printer, "application/pdf", b"%PDF-1.4");
    state
        .store
        .transition(&raw_job.id, &["queued"], "sending", None, "go", "test")
        .unwrap();
    state
        .store
        .transition(&ipp_job.id, &["queued"], "sending", None, "go", "test")
        .unwrap();

    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let (ipp_entered_tx, ipp_entered_rx) = oneshot::channel();
    let (release_ipp_tx, release_ipp_rx) = oneshot::channel::<()>();
    let (active_ipp, max_ipp) = (active.clone(), max_active.clone());
    let ipp_peer = tokio::spawn(async move {
        let (mut sock, _) = ipp_listener.accept().await.unwrap();
        let cur = active_ipp.fetch_add(1, Ordering::SeqCst) + 1;
        max_ipp.fetch_max(cur, Ordering::SeqCst);
        let mut req_buf = [0u8; 512];
        let _ = sock.read(&mut req_buf).await;
        let _ = ipp_entered_tx.send(());
        let _ = release_ipp_rx.await;
        let _ = sock
            .write_all(
                b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await;
        active_ipp.fetch_sub(1, Ordering::SeqCst);
    });

    let (raw_seen_tx, raw_seen_rx) = oneshot::channel();
    let (active_raw, max_raw) = (active.clone(), max_active.clone());
    let raw_peer = tokio::spawn(async move {
        // First accept: preflight connectivity probe.
        let (probe_sock, _) = raw_listener.accept().await.unwrap();
        let cur = active_raw.fetch_add(1, Ordering::SeqCst) + 1;
        max_raw.fetch_max(cur, Ordering::SeqCst);
        let _ = raw_seen_tx.send(());
        drop(probe_sock);
        // Second accept: actual RAW data write.
        let (mut data_sock, _) = raw_listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let _ = data_sock.read_to_end(&mut buf).await;
        assert_eq!(buf, b"raw-bytes");
        active_raw.fetch_sub(1, Ordering::SeqCst);
    });

    let ipp_exec = {
        let (s, j, p) = (state.clone(), ipp_job.clone(), ipp_printer.clone());
        tokio::spawn(async move { worker::execute(&s, &j, &p).await })
    };
    timeout(Duration::from_secs(3), ipp_entered_rx)
        .await
        .unwrap()
        .unwrap();

    // Start RAW execution while IPP preflight holds the shared host lock.
    let raw_exec = {
        let (s, j, p) = (state.clone(), raw_job.clone(), raw_printer.clone());
        tokio::spawn(async move { worker::execute(&s, &j, &p).await })
    };

    // While IPP holds the shared host lock on 127.0.0.42:
    // 1. RAW execution waits on the shared host mutex (zero RAW connections yet).
    assert!(
        timeout(Duration::from_millis(120), raw_seen_rx)
            .await
            .is_err(),
        "RAW must not connect to the same host while IPP holds the shared host lock"
    );
    // 2. Manual probe on the RAW registration reports busy without connecting.
    assert!(worker::probe(&state, &raw_printer).await.is_err());
    // 3. Device operations on the Epson registration on the same host return 409 immediately.
    let router = api::router(state.clone());
    let bearer = format!("Bearer {}", state.config.token);
    for path in [
        format!("/api/printers/{}/device-settings/read", epson_printer.id),
        format!("/api/printers/{}/tape-feed", epson_printer.id),
    ] {
        let resp = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(&path)
                    .header("authorization", &bearer)
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT, "{path}");
    }

    // Releasing the IPP session allows the queued RAW execution to proceed sequentially.
    release_ipp_tx.send(()).unwrap();
    ipp_exec.await.unwrap().unwrap();
    ipp_peer.await.unwrap();
    raw_exec.await.unwrap().unwrap();
    raw_peer.await.unwrap();

    assert_eq!(
        max_active.load(Ordering::SeqCst),
        1,
        "two protocols targeting the same host must never overlap on the wire"
    );
}
