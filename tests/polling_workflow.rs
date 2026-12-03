//! Low-pressure observation checks against ephemeral loopback sockets only.
use futures_util::future::join_all;
use label_printer_platform::{
    AppState,
    config::Config,
    model::{Job, Printer, PrinterInput, now},
    worker,
};
use serde_json::json;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
    time::timeout,
};

fn app() -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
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
    .unwrap()
}
fn printer(state: &AppState, endpoint: String, adapter: &str) -> Printer {
    state
        .store
        .add_printer(PrinterInput {
            name: "Loopback polling fixture".into(),
            manufacturer: "Fixture".into(),
            model: "Fixture".into(),
            location: "Ephemeral test".into(),
            adapter: adapter.into(),
            endpoint,
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap()
}
fn unsettled(state: &AppState, printer: &Printer, status: &str) -> Job {
    let id = uuid::Uuid::new_v4().to_string();
    let job: Job = serde_json::from_value(json!({
        "id":id,"printer_id":printer.id,"name":"Synthetic task","document_format":"application/pdf",
        "copies":1,"status":"queued","created_at":now(),"updated_at":now(),"remote_job_id":42,
        "detail":null,"payload_sha256":"fixture","payload_bytes":1,
        "target_fingerprint":printer.config.target_fingerprint(),"native":null,
    }))
    .unwrap();
    state
        .store
        .enqueue(job, b"x", &id, "synthetic")
        .unwrap()
        .unwrap();
    state
        .store
        .transition(
            &id,
            &["queued"],
            status,
            None,
            "Synthetic state",
            "test.fixture",
        )
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn fifty_manual_refreshes_produce_one_connection_and_share_the_cached_result() {
    let state = app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = printer(
        &state,
        format!("tcp://{}", listener.local_addr().unwrap()),
        "raw_tcp",
    );
    let (done_tx, done_rx) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let _first = timeout(Duration::from_secs(10), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let _ = done_rx.await;
        assert!(
            timeout(Duration::from_millis(20), listener.accept())
                .await
                .is_err()
        );
    });
    for result in join_all((0..50).map(|_| worker::probe(&state, &p))).await {
        result.unwrap();
    }
    let _ = done_tx.send(());
    let observed = state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(observed.status, "port_ready");
    assert!(observed.last_seen.is_some());
    assert_eq!(
        state.polling.snapshot(&p.config.endpoint).reason,
        "healthy_cache"
    );
    server.await.unwrap();
}

#[tokio::test]
async fn manual_queries_are_not_rate_limited_and_run_while_a_result_is_unsettled() {
    for status in [
        "sending",
        "submitted",
        "cancel_requested",
        "needs_review",
        "submitted_unconfirmed",
    ] {
        let state = app();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = printer(
            &state,
            format!("tcp://{}", listener.local_addr().unwrap()),
            "raw_tcp",
        );
        unsettled(&state, &p, status);
        // Three explicit queries in a row each reach the device.
        for _ in 0..3 {
            let (query, connection) = tokio::join!(
                worker::probe(&state, &p),
                timeout(Duration::from_secs(10), listener.accept())
            );
            query.unwrap();
            connection.unwrap().unwrap();
        }
        let observed = state.store.printer(&p.id).unwrap().unwrap();
        assert_eq!(observed.status, "port_ready", "{status}");
        assert_eq!(
            state.polling.snapshot(&p.config.endpoint).reason,
            "healthy_cache"
        );
    }
}

#[tokio::test]
async fn a_transfer_holding_the_device_lock_keeps_the_manual_query_on_the_cache() {
    let state = app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = printer(
        &state,
        format!("tcp://{}", listener.local_addr().unwrap()),
        "raw_tcp",
    );
    let gate = state.device_lock(&p.config.endpoint).await;
    let held = gate.lock_owned().await;
    let error = worker::probe(&state, &p).await.unwrap_err();
    assert!(error.to_string().contains("正在打印"));
    assert!(
        timeout(Duration::from_millis(70), listener.accept())
            .await
            .is_err()
    );
    drop(held);
    worker::probe(&state, &p).await.unwrap();
}

#[tokio::test]
async fn ipp_observation_uses_endpoint_lock_and_rechecks_terminal_state() {
    let state = app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = printer(
        &state,
        format!("ipp://{}/ipp/print", listener.local_addr().unwrap()),
        "ipp",
    );
    let job = unsettled(&state, &p, "submitted");
    let gate = state.device_lock(&p.config.endpoint).await;
    let held = gate.lock_owned().await;
    worker::poll_one(&state, &job).await.unwrap();
    assert!(
        timeout(Duration::from_millis(70), listener.accept())
            .await
            .is_err()
    );
    drop(held);
    state
        .store
        .transition(
            &job.id,
            &["submitted"],
            "completed",
            None,
            "Fixture done",
            "test.fixture",
        )
        .unwrap();
    worker::poll_one(&state, &job).await.unwrap();
    assert!(
        timeout(Duration::from_millis(70), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_manual_query_right_after_a_failure_reaches_the_recovered_device() {
    let state = app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = listener.local_addr().unwrap();
    let p = printer(&state, format!("tcp://{target}"), "raw_tcp");
    drop(listener);
    worker::probe(&state, &p).await.unwrap();
    assert_eq!(
        state.store.printer(&p.id).unwrap().unwrap().status,
        "offline"
    );
    assert_eq!(
        state
            .polling
            .snapshot(&p.config.endpoint)
            .consecutive_failures,
        1
    );
    let recovered = TcpListener::bind(target).await.unwrap();
    worker::probe(&state, &p).await.unwrap();
    assert!(
        timeout(Duration::from_secs(10), recovered.accept())
            .await
            .is_ok()
    );
    assert_ne!(
        state.store.printer(&p.id).unwrap().unwrap().status,
        "offline"
    );
    assert_eq!(
        state
            .polling
            .snapshot(&p.config.endpoint)
            .consecutive_failures,
        0
    );
}

fn template_printer(state: &AppState, tcp: &TcpListener, web: &TcpListener) -> Printer {
    let p = state
        .store
        .add_printer(PrinterInput {
            name: "Template polling fixture".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: format!("tcp://{}", tcp.local_addr().unwrap()),
            web_url: Some(format!("http://{}", web.local_addr().unwrap())),
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    state
        .store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(json!({
                "source":"brother_web","model_name":"PT-P950NW","command_mode":"P-touch Template",
                "width_mm":12.0,"device_status":"READY"
            })),
            None,
        )
        .unwrap();
    state.store.printer(&p.id).unwrap().unwrap()
}

async fn accept_status_page(listener: &TcpListener) -> TcpStream {
    let (mut stream, _) = timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut request = Vec::new();
    while !request.windows(4).any(|marker| marker == b"\r\n\r\n") {
        let mut block = [0u8; 1024];
        let n = stream.read(&mut block).await.unwrap();
        assert!(n > 0 && request.len() < 4096);
        request.extend_from_slice(&block[..n]);
    }
    assert!(request.starts_with(b"GET /general/status.html HTTP/1.1"));
    stream
}

async fn reply_status_page(mut socket: TcpStream, mode: &str, width: u8) {
    let html = format!(
        "<html><head><title>Brother PT-P950NW</title></head><body>
        <dt>Device Status</dt><dd>READY</dd><dt>Emulation</dt><dd>{mode}</dd>
        <dt>Media Status</dt><dd>Not Empty</dd><dt>Media Type</dt><dd>{width}mm</dd></body></html>"
    );
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        html.len()
    );
    socket.write_all(header.as_bytes()).await.unwrap();
    socket.write_all(html.as_bytes()).await.unwrap();
}

#[tokio::test]
async fn known_template_reads_one_fresh_web_page_and_never_opens_the_raster_port() {
    let state = app();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = template_printer(&state, &tcp, &web);
    let http = tokio::spawn(async move {
        reply_status_page(accept_status_page(&web).await, "P-touch Template", 18).await;
        assert!(
            timeout(Duration::from_millis(80), web.accept())
                .await
                .is_err()
        );
    });
    worker::probe(&state, &p).await.unwrap();
    let observed = state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(observed.capabilities["width_mm"].as_f64(), Some(18.0));
    assert_eq!(observed.capabilities["can_switch_mode_for_print"], false);
    assert!(
        timeout(Duration::from_millis(80), tcp.accept())
            .await
            .is_err()
    );
    http.await.unwrap();
}

#[tokio::test]
async fn a_printer_never_observed_is_asked_by_its_status_page_before_the_raster_port() {
    let state = app();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = state
        .store
        .add_printer(PrinterInput {
            name: "First observation fixture".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: format!("tcp://{}", tcp.local_addr().unwrap()),
            web_url: Some(format!("http://{}", web.local_addr().unwrap())),
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    let http = tokio::spawn(async move {
        reply_status_page(accept_status_page(&web).await, "P-touch Template", 12).await;
    });
    // The raster port accepts but stays silent, as the real printer does; waiting for it costs seconds.
    timeout(Duration::from_secs(10), worker::probe(&state, &p))
        .await
        .expect("the status page answers without waiting for the raster port")
        .unwrap();
    let observed = state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(observed.status, "ready");
    assert_eq!(observed.capabilities["command_mode"], "P-touch Template");
    assert_eq!(observed.capabilities["can_switch_mode_for_print"], true);
    assert!(
        timeout(Duration::from_millis(80), tcp.accept())
            .await
            .is_err()
    );
    http.await.unwrap();
}

#[tokio::test]
async fn a_fresh_web_mode_change_switches_to_one_real_raster_status_read() {
    let state = app();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = template_printer(&state, &tcp, &web);
    let peer = tokio::spawn(async move {
        reply_status_page(accept_status_page(&web).await, "Raster", 12).await;
        let (mut stream, _) = timeout(Duration::from_secs(10), tcp.accept())
            .await
            .unwrap()
            .unwrap();
        let mut command = [0u8; 3];
        stream.read_exact(&mut command).await.unwrap();
        assert_eq!(command, [0x1b, 0x69, 0x53]);
        let mut frame = [0u8; 32];
        frame[0..5].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x70]);
        frame[10] = 12;
        frame[11] = 1;
        stream.write_all(&frame).await.unwrap();
    });
    worker::probe(&state, &p).await.unwrap();
    let observed = state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(observed.capabilities["model_code"], 0x70);
    assert_eq!(observed.capabilities["media_width_mm"], 12);
    assert_eq!(observed.capabilities["media_type"], 1);
    peer.await.unwrap();
}

#[tokio::test]
async fn changing_the_status_url_discards_a_result_already_in_flight() {
    let state = app();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let old = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let new = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = template_printer(&state, &tcp, &old);
    let (reached, sent) = oneshot::channel();
    let (release, wait) = oneshot::channel();
    let peer = tokio::spawn(async move {
        let socket = accept_status_page(&old).await;
        reached.send(()).unwrap();
        wait.await.unwrap();
        reply_status_page(socket, "P-touch Template", 24).await;
    });
    let s = state.clone();
    let original = p.clone();
    let request = tokio::spawn(async move { worker::probe(&s, &original).await });
    sent.await.unwrap();
    let mut config = p.config.clone();
    config.web_url = Some(format!("http://{}", new.local_addr().unwrap()));
    state.store.replace_printer(&p.id, config).unwrap().unwrap();
    release.send(()).unwrap();
    let error = request.await.unwrap().unwrap_err();
    assert!(error.to_string().contains("已变化"));
    let observed = state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(observed.status, "unknown");
    assert!(observed.last_seen.is_none());
    assert!(observed.capabilities.get("width_mm").is_none());
    assert_eq!(
        state.polling.snapshot_for(&observed).reason,
        "not_yet_observed"
    );
    peer.await.unwrap();
}

#[tokio::test]
async fn an_unanswered_print_preflight_marks_the_device_offline_and_keeps_the_job_queued() {
    let state = app();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = printer(
        &state,
        format!("tcp://{}", listener.local_addr().unwrap()),
        "raw_tcp",
    );
    state
        .store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(json!({})),
            None,
        )
        .unwrap();
    let job = unsettled(&state, &p, "sending");
    drop(listener);
    worker::execute(&state, &job, &p).await.unwrap();
    let stored = state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(stored.status, "offline");
    assert!(stored.last_error.is_some());
    let job = state.store.job(&job.id).unwrap().unwrap();
    assert_eq!(job.status, "queued");
    assert!(job.detail.unwrap().contains("保持排队"));
    assert!(
        state.store.claim().unwrap().is_none(),
        "an offline device is not retried per queued job"
    );
    let snapshot = state.polling.snapshot_for(&stored);
    assert_eq!(snapshot.idle_interval_seconds, 15);
    assert_eq!(snapshot.idle_max_interval_seconds, 15);
    assert_eq!(snapshot.consecutive_failures, 1);
    assert_eq!(snapshot.reason, "offline_retry");
    assert!(snapshot.next_background_in_seconds.unwrap() <= 15);
}

#[tokio::test]
async fn an_external_print_seen_at_preflight_leaves_the_job_queued_without_sending_pages() {
    let state = app();
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let p = state
        .store
        .add_printer(PrinterInput {
            name: "Busy raster fixture".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: format!("tcp://{}", tcp.local_addr().unwrap()),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    let job = unsettled(&state, &p, "sending");
    let device = tokio::spawn(async move {
        let (mut stream, _) = timeout(Duration::from_secs(10), tcp.accept())
            .await
            .unwrap()
            .unwrap();
        let mut request = [0; 3];
        stream.read_exact(&mut request).await.unwrap();
        assert_eq!(request, [0x1b, 0x69, 0x53]);
        let mut frame = [0u8; 32];
        frame[0..5].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x70]);
        frame[10] = 12;
        frame[11] = 1;
        frame[19] = 1; // Query response, another job is printing.
        stream.write_all(&frame).await.unwrap();
        let mut tail = Vec::new();
        stream.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
        assert!(
            timeout(Duration::from_millis(80), tcp.accept())
                .await
                .is_err()
        );
    });
    worker::execute(&state, &job, &p).await.unwrap();
    assert_eq!(state.store.printer(&p.id).unwrap().unwrap().status, "busy");
    assert_eq!(state.store.job(&job.id).unwrap().unwrap().status, "queued");
    assert!(state.store.claim().unwrap().is_none());
    assert!(!state.store.printer_has_unsettled_jobs(&p.id).unwrap());
    device.await.unwrap();
}

#[tokio::test]
async fn background_monitor_polls_every_fifteen_seconds_online_and_offline_and_manual_sync_resets_timer()
 {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use tokio::{
        sync::{mpsc, watch},
        time::sleep,
    };

    assert_eq!(worker::DEVICE_MONITOR_TICK, Duration::from_secs(1));

    let state = app();
    state.polling.pause_clock();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let p = printer(&state, format!("tcp://{addr}"), "raw_tcp");
    let accepts = Arc::new(AtomicUsize::new(0));
    let accepts_ref = accepts.clone();
    let (close_tx, mut close_rx) = oneshot::channel::<()>();
    let acceptor = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut close_rx => break,
                accepted = listener.accept() => {
                    if accepted.is_ok() {
                        accepts_ref.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
        }
    });

    let (stop_tx, stop_rx) = watch::channel(false);
    let (tick_tx, tick_rx) = mpsc::channel(4);
    let monitor_state = state.clone();
    let monitor = tokio::spawn(async move {
        worker::monitor_devices_on_ticks(&monitor_state, stop_rx, tick_rx).await;
    });

    let step = || {
        let tick_tx = tick_tx.clone();
        async move {
            let (ack_tx, ack_rx) = oneshot::channel();
            tick_tx.send(ack_tx).await.unwrap();
            timeout(Duration::from_secs(15), ack_rx)
                .await
                .expect("monitor tick did not finish in time")
                .unwrap();
        }
    };

    async fn wait_for<F>(label: &str, mut cond: F)
    where
        F: FnMut() -> bool,
    {
        timeout(Duration::from_secs(15), async {
            while !cond() {
                sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {label}"));
    }

    // Step 1: run one tick to register startup stagger at frozen t=0, then jump past 0..=5 s
    // (unless hash stagger happened to be 0 ms, in which case the initial probe is already running).
    step().await;
    if state.polling.snapshot_for(&p).reason == "startup_jitter" {
        state.polling.advance_clock(Duration::from_secs(6));
        step().await;
    }
    wait_for("initial background probe completion", || {
        accepts.load(Ordering::SeqCst) >= 1
            && !state.polling.snapshot_for(&p).in_flight
            && state.store.printer(&p.id).unwrap().unwrap().status == "port_ready"
    })
    .await;
    assert_eq!(accepts.load(Ordering::SeqCst), 1);

    // Step 2: advance 10 s (before the 15 s interval) and drive ticks -> no second background probe.
    state.polling.advance_clock(Duration::from_secs(10));
    step().await;
    step().await;
    assert_eq!(accepts.load(Ordering::SeqCst), 1);
    assert!(!state.polling.snapshot_for(&p).in_flight);

    // Step 3: manual sync probes immediately and resets the 15 s background timer.
    worker::probe(&state, &p).await.unwrap();
    wait_for("manual sync accept", || {
        accepts.load(Ordering::SeqCst) >= 2 && !state.polling.snapshot_for(&p).in_flight
    })
    .await;
    let snap = state.polling.snapshot_for(&p);
    assert_eq!(snap.idle_interval_seconds, 15);
    assert_eq!(snap.idle_max_interval_seconds, 15);
    assert_eq!(snap.next_background_in_seconds, Some(15));

    // Step 4: advance 10 s (now 20 s after first background probe, 10 s after manual sync) -> still quiet.
    state.polling.advance_clock(Duration::from_secs(10));
    step().await;
    step().await;
    assert_eq!(accepts.load(Ordering::SeqCst), 2);
    assert!(!state.polling.snapshot_for(&p).in_flight);

    // Step 5: advance 6 s more (past 15 s after manual sync) -> next background probe fires.
    state.polling.advance_clock(Duration::from_secs(6));
    step().await;
    wait_for("post-manual background probe completion", || {
        accepts.load(Ordering::SeqCst) >= 3 && !state.polling.snapshot_for(&p).in_flight
    })
    .await;
    assert_eq!(accepts.load(Ordering::SeqCst), 3);

    // Step 6: take the device offline and verify background probing stays at 15 s (no backoff).
    close_tx.send(()).unwrap();
    acceptor.await.unwrap();
    state.polling.advance_clock(Duration::from_secs(16));
    step().await;
    wait_for("first offline failure", || {
        let snap = state.polling.snapshot_for(&p);
        snap.consecutive_failures >= 1 && !snap.in_flight
    })
    .await;
    let offline_snap = state.polling.snapshot_for(&p);
    assert_eq!(
        state.store.printer(&p.id).unwrap().unwrap().status,
        "offline"
    );
    assert_eq!(offline_snap.consecutive_failures, 1);
    assert_eq!(offline_snap.reason, "offline_retry");
    assert_eq!(offline_snap.next_background_in_seconds, Some(15));

    // Another 16 s while still offline -> second failure without backoff.
    state.polling.advance_clock(Duration::from_secs(16));
    step().await;
    wait_for("second offline failure", || {
        let snap = state.polling.snapshot_for(&p);
        snap.consecutive_failures >= 2 && !snap.in_flight
    })
    .await;
    assert_eq!(state.polling.snapshot_for(&p).consecutive_failures, 2);

    // Step 7: an unsettled job pauses background polling without touching the device.
    let recovered = TcpListener::bind(addr).await.unwrap();
    unsettled(&state, &p, "needs_review");
    state.polling.advance_clock(Duration::from_secs(16));
    step().await;
    wait_for("unsettled job cache-only state", || {
        let snap = state.polling.snapshot_for(&p);
        snap.reason == "unsettled_job_cache_only" && !snap.in_flight
    })
    .await;
    assert!(
        timeout(Duration::from_millis(20), recovered.accept())
            .await
            .is_err()
    );

    stop_tx.send(true).unwrap();
    timeout(Duration::from_secs(15), monitor)
        .await
        .unwrap()
        .unwrap();
}
