use super::*;
use crate::{
    config::Config,
    model::{Page, PrinterInput},
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::{sync::oneshot, time::sleep};

fn test_state() -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "test-fixture-access-key-never-a-real-credential".into(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: vec![crate::config::PortRange::range(1024, 65535)],
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap()
}

#[tokio::test]
async fn template_restore_check_preserves_acknowledged_output_on_read_failure() {
    use tokio::{io::AsyncWriteExt, net::TcpListener};
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut p = add_raw_printer(&test_state()).config;
    p.web_url = Some(format!("http://{}/", listener.local_addr().unwrap()));
    let peer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket
            .write_all(b"HTTP/1.1 503 Unavailable\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    });
    let error = verify_template_restore(&p, 1).await.unwrap_err();
    assert!(matches!(
        PrintFailure::find(&error),
        Some(PrintFailure::Uncertain {
            confirmed_pages: 1,
            total_pages: 1,
            ..
        })
    ));
    peer.await.unwrap();
}

fn add_raw_printer(state: &AppState) -> Printer {
    state
        .store
        .add_printer(PrinterInput {
            name: "Worker panic test printer".into(),
            manufacturer: "Test".into(),
            model: "simulator".into(),
            location: String::new(),
            adapter: "raw_tcp".into(),
            endpoint: "tcp://127.0.0.1:19100".into(),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        })
        .unwrap()
}

fn enqueue_raw_job(state: &AppState, printer: &Printer, key: &str) -> Job {
    let item = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: printer.id.clone(),
        name: format!("job-{key}"),
        document_format: "application/octet-stream".into(),
        copies: 1,
        status: "queued".into(),
        created_at: now(),
        updated_at: now(),
        remote_job_id: None,
        detail: None,
        payload_sha256: "synthetic-hash".into(),
        payload_bytes: 3,
        target_fingerprint: printer.config.target_fingerprint(),
        recovery: None,
        native: None,
        priority: crate::model::default_priority(),
        queue_order: 0,
        batch_id: None,
    };
    state
        .store
        .enqueue(item, b"abc", key, "synthetic-fingerprint")
        .unwrap()
        .unwrap()
        .0
}

#[test]
fn web_media_width_accepts_json_float_but_never_unknown_or_other_modes() {
    let configured = |model: &str, width| PrinterInput {
        name: "p".into(),
        manufacturer: "Brother".into(),
        model: model.into(),
        location: String::new(),
        adapter: "brother_raster".into(),
        endpoint: "tcp://192.0.2.2:9100".into(),
        web_url: None,
        media_width_mm: width,
        enabled: true,
    };
    let p = |width| configured("PT-P950NW", width);
    let mut cap = json!({"source":"brother_web","model_name":"PT-P950NW","device_status":"READY","command_mode":"P-touch Template","width_mm":12.0});
    assert!(template_mode_eligible(&cap, &p(Some(12))));
    assert!(!template_mode_eligible(&cap, &p(Some(18))));
    assert!(!template_mode_eligible(&cap, &p(None)));
    // The page of another model never authorises the configured one.
    assert!(!template_mode_eligible(
        &cap,
        &configured("PT-P900W", Some(12))
    ));
    cap["width_mm"] = Value::Null;
    assert!(!template_mode_eligible(&cap, &p(None)));
    cap["width_mm"] = json!(12);
    assert!(template_mode_eligible(&cap, &p(Some(12))));
    cap["command_mode"] = json!("ESC/P");
    assert!(!template_mode_eligible(&cap, &p(Some(12))));
}

fn synthetic_brother_frame(
    width_code: u8,
    media_type: u8,
    tape_color: u8,
    text_color: u8,
) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..4].copy_from_slice(&[0x80, 0x20, 0x42, 0x30]);
    f[4] = 0x70; // PT-P950NW
    f[5] = 0x30;
    f[6] = 4; // AC adapter
    f[10] = width_code;
    f[11] = media_type;
    f[24] = tape_color;
    f[25] = text_color;
    f
}

fn template_web_cap(width_mm: f64) -> serde_json::Value {
    let html = format!(
        r#"<!DOCTYPE html><html><head><title>Brother PT-P950NW</title></head><body><dt>Device Status</dt><dd>READY</dd><dt>Emulation</dt><dd>P-touch Template</dd><dt>Media Status</dt><dd>Not Empty</dd><dt>Media Type</dt><dd>{width_mm}mm</dd></body></html>"#
    );
    brother::media::web_status(&html, "PT-P950NW").unwrap()
}

#[tokio::test]
async fn template_mode_with_snmp_merges_full_media_colors_and_profile_defaults() {
    use crate::{label_types, print_profiles, print_settings::PrintMode, protocol::snmp, supplies};
    use tokio::net::UdpSocket;

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let frame_12 = synthetic_brother_frame(12, 1, 1, 8); // 12mm laminated white tape / black text
    let server = tokio::spawn(async move {
        let mut packet = [0u8; 512];
        let (n, peer) = udp.recv_from(&mut packet).await.unwrap();
        let reply = snmp::tests::reply(&packet[..n], &frame_12);
        udp.send_to(&reply, peer).await.unwrap();
    });

    let input = PrinterInput {
        name: "PT-P950NW Template".into(),
        manufacturer: "Brother".into(),
        model: "PT-P950NW".into(),
        location: String::new(),
        adapter: "brother_raster".into(),
        endpoint: "tcp://127.0.0.1:9100".into(),
        web_url: None,
        media_width_mm: Some(12),
        enabled: true,
    };
    let (status, cap) = inspect_brother_template_at(template_web_cap(12.0), &input, agent_addr)
        .await
        .unwrap();
    server.await.unwrap();

    assert_eq!(status, "ready");
    assert_eq!(cap["source"], "brother_web_snmp");
    assert_eq!(cap["command_mode"], "P-touch Template");
    assert_eq!(cap["can_switch_mode_for_print"], true);
    assert_eq!(cap["media_type"], 1);
    assert_eq!(cap["media_width_code"], 12);
    assert_eq!(cap["tape_color"], 1);
    assert_eq!(cap["text_color"], 8);
    assert_eq!(cap["device_state"]["label"], "就绪");

    let printer = Printer {
        id: "p-template-snmp".into(),
        config: input.clone(),
        capabilities: cap,
        status,
        last_seen: Some(now()),
        last_error: None,
        created_at: now(),
    };
    let look = supplies::look(&printer);
    assert_eq!(look["kind"], "tape");
    assert_eq!(look["kind_name"], "覆膜带");
    assert_eq!(look["width_mm"], 12.0);
    assert_eq!(look["tape"]["name"], "白色");
    assert_eq!(look["text"]["name"], "黑色");

    let media = label_types::media(&printer);
    assert_eq!(media["source"], "brother_status");
    assert_eq!(media["media_name"], "覆膜带");
    assert_eq!(media["tape_color_name"], "白色");
    assert_eq!(media["text_color_name"], "黑色");
    assert_eq!(media["command_mode"], "P-touch Template");
    assert_eq!(media["can_switch_mode_for_print"], true);
    assert!(print_profiles::media_signature(&printer).unwrap().is_some());

    // 36mm black-on-white laminated tape in Template mode with SNMP defaults to HighQuality.
    let udp36 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent36 = udp36.local_addr().unwrap();
    let frame_36 = synthetic_brother_frame(36, 1, 1, 8);
    let server36 = tokio::spawn(async move {
        let mut packet = [0u8; 512];
        let (n, peer) = udp36.recv_from(&mut packet).await.unwrap();
        let reply = snmp::tests::reply(&packet[..n], &frame_36);
        udp36.send_to(&reply, peer).await.unwrap();
    });
    let mut input36 = input;
    input36.media_width_mm = Some(36);
    let (status36, cap36) = inspect_brother_template_at(template_web_cap(36.0), &input36, agent36)
        .await
        .unwrap();
    server36.await.unwrap();
    let printer36 = Printer {
        id: "p-template-36".into(),
        config: input36,
        capabilities: cap36,
        status: status36,
        last_seen: Some(now()),
        last_error: None,
        created_at: now(),
    };
    let defaults = print_profiles::defaults(&printer36).unwrap();
    assert_eq!(defaults.mode, PrintMode::HighQuality);
    assert_eq!(defaults.expected_media_type, Some(1));
    print_profiles::validate_media(&printer36, &defaults).unwrap();
}

#[tokio::test]
async fn template_mode_without_snmp_falls_back_to_web_width_only_without_error() {
    use crate::supplies;
    use tokio::net::UdpSocket;

    // Bind and immediately drop a loopback UDP port so SNMP gets ConnectionRefused without waiting.
    let unused = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let unreachable_agent = unused.local_addr().unwrap();
    drop(unused);

    let input = PrinterInput {
        name: "PT-P950NW Web Only".into(),
        manufacturer: "Brother".into(),
        model: "PT-P950NW".into(),
        location: String::new(),
        adapter: "brother_raster".into(),
        endpoint: "tcp://127.0.0.1:9100".into(),
        web_url: None,
        media_width_mm: Some(12),
        enabled: true,
    };
    let (status, cap) =
        inspect_brother_template_at(template_web_cap(12.0), &input, unreachable_agent)
            .await
            .unwrap();
    assert_eq!(status, "ready");
    assert_eq!(cap["source"], "brother_web");
    assert_eq!(cap["width_mm"], 12.0);
    assert!(cap["media_type"].is_null());
    assert_eq!(cap["command_mode"], "P-touch Template");
    assert_eq!(cap["can_switch_mode_for_print"], true);

    let printer = Printer {
        id: "p-web-only".into(),
        config: input,
        capabilities: cap,
        status,
        last_seen: Some(now()),
        last_error: None,
        created_at: now(),
    };
    let look = supplies::look(&printer);
    assert_eq!(look["width_mm"], 12.0);
    assert!(look["tape"].is_null());
    assert!(look["text"].is_null());
}

#[tokio::test]
async fn template_mode_with_snmp_surfaces_error_state_and_blocks_mode_switch() {
    use crate::protocol::snmp;
    use tokio::net::UdpSocket;

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let mut end_frame = synthetic_brother_frame(12, 1, 1, 8);
    end_frame[8] = 0x02; // End of media
    let server = tokio::spawn(async move {
        let mut packet = [0u8; 512];
        let (n, peer) = udp.recv_from(&mut packet).await.unwrap();
        let reply = snmp::tests::reply(&packet[..n], &end_frame);
        udp.send_to(&reply, peer).await.unwrap();
    });

    let input = PrinterInput {
        name: "PT-P950NW Tape End".into(),
        manufacturer: "Brother".into(),
        model: "PT-P950NW".into(),
        location: String::new(),
        adapter: "brother_raster".into(),
        endpoint: "tcp://127.0.0.1:9100".into(),
        web_url: None,
        media_width_mm: Some(12),
        enabled: true,
    };
    let (status, cap) = inspect_brother_template_at(template_web_cap(12.0), &input, agent_addr)
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(status, "stopped");
    assert_eq!(cap["device_state"]["label"], "标签带已用完");
    assert_eq!(cap["can_switch_mode_for_print"], false);
}

#[tokio::test(start_paused = true)]
async fn panicking_worker_task_moves_sending_job_to_needs_review_and_writes_audit() {
    let state = test_state();
    let printer = add_raw_printer(&state);
    let first = enqueue_raw_job(&state, &printer, "panic-first");
    let second = enqueue_raw_job(&state, &printer, "panic-second");
    let calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = calls.clone();
    let (stop_tx, stop_rx) = watch::channel(false);
    let runner = tokio::spawn(run_with_executor(
        state.clone(),
        stop_rx,
        Duration::from_millis(20),
        move |s, job, _printer| {
            let attempt = calls_ref.fetch_add(1, Ordering::SeqCst);
            async move {
                if attempt == 0 {
                    panic!("simulated worker panic for test");
                }
                s.store.transition(
                    &job.id,
                    &["sending"],
                    "completed",
                    None,
                    "后续任务正常完成",
                    "job.submission",
                )?;
                Ok(())
            }
        },
    ));

    // Wait for the panicked job to be transitioned out of `sending` into `needs_review`.
    let settled = timeout(Duration::from_secs(3), async {
        loop {
            let job = state.store.job(&first.id).unwrap().unwrap();
            if job.status == "needs_review" {
                return job;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("panicked job stayed in sending instead of transitioning to needs_review");

    assert!(
        settled
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("异常中断"),
        "{:?}",
        settled.detail
    );
    // An audit record must be written for the panicked job.
    let audits = state.store.audits(&Page::default()).unwrap();
    let items = audits["items"].as_array().unwrap();
    assert!(
        items.iter().any(|row| {
            row["action"] == "job.worker_panic"
                && row["subject"] == first.id
                && row["detail"].as_str().unwrap_or_default().contains("核对")
        }),
        "{items:?}"
    );
    // The second job remains blocked while the first awaits manual review.
    assert_eq!(
        state.store.job(&second.id).unwrap().unwrap().status,
        "queued"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Manually resolving the first job unblocks the queue and the worker continues serving.
    state
        .store
        .transition(
            &first.id,
            &["needs_review"],
            "failed",
            None,
            "人工核对未出纸",
            "job.manual_resolution",
        )
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(3), async {
        loop {
            if state.store.job(&second.id).unwrap().unwrap().status == "completed" {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("worker did not continue dispatching after resolving panicked job");

    stop_tx.send(true).unwrap();
    timeout(Duration::from_secs(3), runner)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn panicking_worker_task_is_also_moved_to_needs_review_during_shutdown_drain() {
    let state = test_state();
    let printer = add_raw_printer(&state);
    let job = enqueue_raw_job(&state, &printer, "panic-shutdown");
    let (started_tx, started_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let started = Arc::new(tokio::sync::Mutex::new(Some(started_tx)));
    let release = Arc::new(tokio::sync::Mutex::new(Some(release_rx)));
    let (stop_tx, stop_rx) = watch::channel(false);

    let runner = tokio::spawn(run_with_executor(
        state.clone(),
        stop_rx,
        Duration::from_millis(20),
        move |_s, _job, _printer| {
            let started = started.clone();
            let release = release.clone();
            async move {
                if let Some(tx) = started.lock().await.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = release.lock().await.take() {
                    let _ = rx.await;
                }
                panic!("simulated worker panic during shutdown");
            }
        },
    ));

    timeout(Duration::from_secs(3), started_rx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.store.job(&job.id).unwrap().unwrap().status, "sending");
    // Ask the worker loop to exit before the in-flight task panics so it is reaped by join_next_with_id.
    stop_tx.send(true).unwrap();
    tokio::time::advance(Duration::from_millis(50)).await;
    release_tx.send(()).unwrap();

    timeout(Duration::from_secs(3), runner)
        .await
        .unwrap()
        .unwrap();
    let settled = state.store.job(&job.id).unwrap().unwrap();
    assert_eq!(settled.status, "needs_review");
    let audits = state.store.audits(&Page::default()).unwrap();
    assert!(
        audits["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["action"] == "job.worker_panic" && row["subject"] == job.id)
    );
}

#[tokio::test(start_paused = true)]
async fn monitor_devices_respects_concurrency_cap_and_fires_without_blocking_on_slow_printers() {
    assert_eq!(DEVICE_MONITOR_TICK, Duration::from_secs(1));

    let state = test_state();
    for i in 0..6 {
        state
            .store
            .add_printer(PrinterInput {
                name: format!("Monitor fixture {i}"),
                manufacturer: "Test".into(),
                model: "simulator".into(),
                location: String::new(),
                adapter: "raw_tcp".into(),
                endpoint: format!("tcp://127.0.0.1:{}", 19600 + i),
                web_url: None,
                media_width_mm: None,
                enabled: true,
            })
            .unwrap();
    }

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let counts = Arc::new(std::sync::Mutex::new(HashMap::<String, usize>::new()));
    let (stop_tx, stop_rx) = watch::channel(false);

    let in_flight_cb = in_flight.clone();
    let max_in_flight_cb = max_in_flight.clone();
    let counts_cb = counts.clone();
    let monitor_state = state.clone();
    let monitor = tokio::spawn(async move {
        monitor_devices_with(
            &monitor_state,
            stop_rx,
            DEVICE_MONITOR_TICK,
            move |_s, p, _key, permit| {
                let in_flight = in_flight_cb.clone();
                let max_in_flight = max_in_flight_cb.clone();
                let counts = counts_cb.clone();
                async move {
                    let current = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_in_flight.fetch_max(current, Ordering::SeqCst);
                    // Printer 0 simulates a slow probe; other due printers still run without waiting for it.
                    let delay = if p.config.endpoint.ends_with("19600") {
                        Duration::from_millis(80)
                    } else {
                        Duration::from_millis(15)
                    };
                    sleep(delay).await;
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    permit.complete(true);
                    *counts.lock().unwrap().entry(p.id.clone()).or_insert(0) += 1;
                }
            },
        )
        .await;
    });

    // Let the immediate t=0 monitor tick register every printer's startup stagger in virtual time,
    // then jump past the 0..=5 s stagger so all 6 printers become due simultaneously on the next tick.
    sleep(Duration::from_millis(1)).await;
    state.polling.advance_clock(Duration::from_secs(6));
    sleep(DEVICE_MONITOR_TICK + Duration::from_millis(200)).await;
    assert_eq!(
        counts.lock().unwrap().values().filter(|&&c| c == 1).count(),
        6,
        "all 6 enabled printers must run their initial probe"
    );
    assert!(
        max_in_flight.load(Ordering::SeqCst) <= MAX_CONCURRENT_PROBES,
        "concurrency cap must never be exceeded"
    );
    assert_eq!(
        max_in_flight.load(Ordering::SeqCst),
        MAX_CONCURRENT_PROBES,
        "all 4 concurrent probe slots should be utilized when 6 printers are due"
    );

    // Advancing 13 s (total <= 14.2 s since initial probes finished) must not trigger a second probe yet.
    state.polling.advance_clock(Duration::from_secs(13));
    sleep(DEVICE_MONITOR_TICK).await;
    assert!(
        counts.lock().unwrap().values().all(|&c| c == 1),
        "no printer should re-probe before 15 s"
    );

    // Advancing 2 s more crosses the 15 s mark and every printer runs its second probe promptly.
    state.polling.advance_clock(Duration::from_secs(2));
    sleep(DEVICE_MONITOR_TICK + Duration::from_millis(200)).await;
    assert_eq!(
        counts.lock().unwrap().values().filter(|&&c| c == 2).count(),
        6,
        "all 6 enabled printers must run their second probe at 15 s"
    );
    assert!(max_in_flight.load(Ordering::SeqCst) <= MAX_CONCURRENT_PROBES);

    stop_tx.send(true).unwrap();
    timeout(Duration::from_secs(2), monitor)
        .await
        .unwrap()
        .unwrap();
}
