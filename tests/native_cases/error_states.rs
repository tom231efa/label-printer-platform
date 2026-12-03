//! Workflow tests for device errors during preview, queue hold, preflight, pre-write, and mid-print.
use super::{Server, capabilities, create_body, frame, png};
use label_printer_platform::worker;
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

#[tokio::test]
async fn reservation_busy_waits_for_a_new_observation_before_reclaim() {
    let (_tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let agent = tokio::spawn(async move {
        loop {
            let mut packet = [0; 32];
            let (_, peer) = udp.recv_from(&mut packet).await.unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let body = match command {
                5 => {
                    let mut info = vec![0; 64];
                    info[..8].copy_from_slice(b"LW-Z5000");
                    info
                }
                1 => {
                    let mut status = vec![0; 78];
                    status[0] = 78;
                    status[3] = 3;
                    status
                }
                2 => vec![3, 1, 0],
                _ => panic!("unexpected command"),
            };
            packet[..4].copy_from_slice(b"tprt");
            packet[20..24].copy_from_slice(&(body.len() as u32).to_be_bytes());
            udp.send_to(&[&packet[..], &body].concat(), peer)
                .await
                .unwrap();
            if command == 2 {
                break;
            }
        }
    });
    let s = Server::start().await;
    let (_, p) = s.call(Method::POST, "/api/printers", Some(&json!({"name":"模拟设备",
        "manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":endpoint,"media_width_mm":12}))).await;
    let id = p["id"].as_str().unwrap();
    assert_eq!(
        s.call(Method::POST, &format!("/api/printers/{id}/probe"), None)
            .await
            .0,
        StatusCode::OK
    );
    let p = s.state.store.printer(id).unwrap().unwrap();
    let pages = vec![png(10, 120, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let body = create_body(&p, &pages, 1, &preview, "busy-before-print");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::CREATED
    );
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    worker::execute(&s.state, &job, &printer).await.unwrap();
    agent.await.unwrap();
    assert_eq!(
        s.state.store.job(&job.id).unwrap().unwrap().status,
        "queued"
    );
    assert!(s.state.store.claim().unwrap().is_none());
    s.set_capability(&p, p.capabilities.clone());
    assert_eq!(s.state.store.claim().unwrap().unwrap().0.id, job.id);
}

#[tokio::test]
async fn brother_mid_print_tape_end_moves_job_to_needs_review_with_confirmed_count_and_no_retry() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;
    let p = s.printer(&endpoint, capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0), png(57, 150, 0), png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let body1 = create_body(&p, &pages, 1, &preview, "mid-print-tape-end-001");
    let body2 = create_body(&p, &pages, 1, &preview, "mid-print-tape-end-002");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body1))
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body2))
            .await
            .0,
        StatusCode::CREATED
    );

    let device = tokio::spawn(async move {
        // 1. Worker preflight status query -> ready.
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&frame(0, 1, 1)).await.unwrap();
        drop(probe);

        // 2. Print session: pre-write status ready -> page 1 completes -> page 2 reports End of media.
        let (mut print, _) = listener.accept().await.unwrap();
        print.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        print.write_all(&frame(0, 1, 1)).await.unwrap();

        let mut page1 = vec![0u8; 206 + 33 + 57 * 73];
        print.read_exact(&mut page1).await.unwrap();
        assert_eq!(page1.last(), Some(&0x0c));
        print.write_all(&frame(1, 1, 1)).await.unwrap();

        let mut page2 = vec![0u8; 33 + 57 * 73];
        print.read_exact(&mut page2).await.unwrap();
        assert_eq!(page2.last(), Some(&0x0c));
        let mut tape_end = frame(2, 1, 1);
        tape_end[8] = 0x02; // End of media
        print.write_all(&tape_end).await.unwrap();

        // Page 3 must never be sent after page 2 reported tape end.
        let mut tail = Vec::new();
        print.read_to_end(&mut tail).await.unwrap();
        assert!(
            tail.is_empty(),
            "remaining page must not be sent after tape end"
        );
    });

    let (job1, printer) = s.state.store.claim().unwrap().unwrap();
    timeout(
        Duration::from_secs(10),
        worker::execute(&s.state, &job1, &printer),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(5), device)
        .await
        .unwrap()
        .unwrap();

    let settled = s.state.store.job(&job1.id).unwrap().unwrap();
    assert_eq!(
        settled.status, "needs_review",
        "mid-print tape end must never complete"
    );
    let detail = settled.detail.unwrap_or_default();
    assert!(detail.contains("标签带已用完"), "got: {detail}");
    assert!(detail.contains("已完 1/3 张"), "got: {detail}");

    // Printer state is refreshed immediately with the mid-print fault.
    let updated_printer = s.state.store.printer(&p.id).unwrap().unwrap();
    assert_eq!(updated_printer.status, "stopped");
    assert_eq!(
        updated_printer.capabilities["device_state"]["label"],
        "标签带已用完"
    );

    // Never auto-retry and keep subsequent queued job blocked until manual review.
    assert!(s.state.store.claim().unwrap().is_none());
}

#[tokio::test]
async fn brother_preflight_and_prestart_errors_fail_cleanly_while_cooling_waits_in_queue() {
    // 1. Preflight error (End of media) fails cleanly without opening a print socket.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;
    let p = s.printer(&endpoint, capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let body = create_body(&p, &pages, 1, &preview, "preflight-tape-end-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::CREATED
    );
    let device = tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        let mut end = frame(0, 1, 1);
        end[8] = 0x02;
        probe.write_all(&end).await.unwrap();
        drop(probe);
        assert!(
            timeout(Duration::from_millis(200), listener.accept())
                .await
                .is_err(),
            "preflight fault must not open a print connection"
        );
    });
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    worker::execute(&s.state, &job, &printer).await.unwrap();
    device.await.unwrap();
    let failed = s.state.store.job(&job.id).unwrap().unwrap();
    assert_eq!(failed.status, "failed");
    assert!(failed.detail.unwrap_or_default().contains("标签带已用完"));
    assert_eq!(
        s.state.store.printer(&p.id).unwrap().unwrap().status,
        "stopped"
    );

    // 2. Recoverable busy (cooling notification 0x03) waits in queue instead of failing.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint2 = format!("tcp://{}", listener2.local_addr().unwrap());
    let p2 = s.printer(&endpoint2, capabilities(1, 1)).await;
    let preview2 = s.preview(&p2, &pages, 1, None).await;
    let body2 = create_body(&p2, &pages, 1, &preview2, "preflight-cooling-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body2))
            .await
            .0,
        StatusCode::CREATED
    );
    let device2 = tokio::spawn(async move {
        let (mut probe, _) = listener2.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        let mut cooling = frame(0, 1, 1);
        cooling[22] = 0x03; // Cooling started
        probe.write_all(&cooling).await.unwrap();
        drop(probe);
        assert!(
            timeout(Duration::from_millis(200), listener2.accept())
                .await
                .is_err(),
            "cooling device must not open a print connection"
        );
    });
    let (job2, printer2) = s.state.store.claim().unwrap().unwrap();
    worker::execute(&s.state, &job2, &printer2).await.unwrap();
    device2.await.unwrap();
    let paused = s.state.store.job(&job2.id).unwrap().unwrap();
    assert_eq!(paused.status, "queued");
    assert!(paused.detail.unwrap_or_default().contains("冷却中"));
    let p2_after = s.state.store.printer(&p2.id).unwrap().unwrap();
    assert_eq!(p2_after.status, "busy");
    assert_eq!(p2_after.capabilities["device_state"]["label"], "冷却中");

    // 3. Cover opened right before TCP raster bytes on print socket -> PreStart `failed` (not needs_review).
    let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint3 = format!("tcp://{}", listener3.local_addr().unwrap());
    let p3 = s.printer(&endpoint3, capabilities(1, 1)).await;
    let preview3 = s.preview(&p3, &pages, 1, None).await;
    let body3 = create_body(&p3, &pages, 1, &preview3, "prestart-cover-open-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body3))
            .await
            .0,
        StatusCode::CREATED
    );
    let device3 = tokio::spawn(async move {
        let (mut probe, _) = listener3.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        probe.write_all(&frame(0, 1, 1)).await.unwrap();
        drop(probe);

        let (mut print, _) = listener3.accept().await.unwrap();
        print.read_exact(&mut query).await.unwrap();
        let mut cover_open = frame(0, 1, 1);
        cover_open[9] = 0x10; // Cover open
        print.write_all(&cover_open).await.unwrap();
        let mut tail = Vec::new();
        print.read_to_end(&mut tail).await.unwrap();
        assert!(
            tail.is_empty(),
            "cover open before write must send zero raster bytes"
        );
    });
    let (job3, printer3) = s.state.store.claim().unwrap().unwrap();
    worker::execute(&s.state, &job3, &printer3).await.unwrap();
    device3.await.unwrap();
    let prestart_failed = s.state.store.job(&job3.id).unwrap().unwrap();
    assert_eq!(prestart_failed.status, "failed");
    assert!(
        prestart_failed
            .detail
            .unwrap_or_default()
            .contains("舱盖未关")
    );
    let p3_after = s.state.store.printer(&p3.id).unwrap().unwrap();
    assert_eq!(p3_after.status, "stopped");
    assert_eq!(p3_after.capabilities["device_state"]["label"], "舱盖未关");
}

#[tokio::test]
async fn preview_and_queue_hold_surface_short_chinese_device_errors_for_both_vendors() {
    use base64::{Engine, engine::general_purpose::STANDARD};

    let s = Server::start().await;
    let brother = s.printer("tcp://127.0.0.1:19110", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&brother, &pages, 1, None).await;
    let body = create_body(&brother, &pages, 1, &preview, "hold-label-job-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::CREATED
    );

    // Transition Brother printer to stopped (End of media) with device_state.
    let mut cap = capabilities(1, 1);
    cap["error_1"] = json!(2);
    cap["device_state"] = json!({
        "category": "stopped",
        "label": "标签带已用完",
        "severity": "error",
        "blocking": true,
        "recoverable_busy": false,
        "issues": [{"code": "error_1:0x02", "label": "标签带已用完", "severity": "error", "action": "请更换新的标签带盒后重新同步。"}]
    });
    s.state
        .store
        .probe_result(
            &brother.id,
            &brother.config.target_fingerprint(),
            "stopped",
            Some(cap),
            None,
        )
        .unwrap();

    // Preview on stopped printer returns the concise Chinese short error.
    let (status, err) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({"printer_id": brother.id, "pages_base64": [STANDARD.encode(&pages[0])]})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    assert!(
        err["error"].as_str().unwrap_or("").contains("标签带已用完"),
        "{err}"
    );

    // Queue hold exposes the specific short label and remediation sentence.
    let (q_status, queue) = s.call(Method::GET, "/api/queue", None).await;
    assert_eq!(q_status, StatusCode::OK);
    let hold = &queue["items"][0]["hold"];
    assert_eq!(hold["code"], "printer_stopped");
    assert_eq!(hold["label"], "标签带已用完");
    assert!(hold["action"].as_str().unwrap_or("").contains("更换"));

    // Epson preview with ER=33 CoverOpen also surfaces the short Chinese label.
    let (code, created_e) = s
        .call(
            Method::POST,
            "/api/printers",
            Some(&json!({
                "name": "Synthetic Epson Cover", "manufacturer": "Epson", "model": "LW-Z5000",
                "adapter": "epson_labelworks", "endpoint": "tcp://127.0.0.11:9100",
                "web_url": null, "media_width_mm": 24, "enabled": true
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created_e}");
    let epson_id = created_e["id"].as_str().unwrap();
    let epson = s.state.store.printer(epson_id).unwrap().unwrap();
    let epson_cap = json!({
        "model": "LW-Z5000", "media_width_mm": 24, "media_width_code": 5,
        "media_type": 0, "media_type_name": "Normal", "status": 0, "error": 33,
        "error_remain": 0, "completed_pages": 0, "printing_page": 0, "job_id": 0,
        "tape_color": 1, "ribbon_color": 10, "is_big_roll": false,
        "receive_buffer_bytes": 0, "warning_code": 0,
        "raw_fields": {"TO":0,"TS":0,"T8S":0,"T8O":0,"T8T":0,"T8B":0,"TWS":0,"BR":0},
        "warnings": [],
        "device_state": {
            "category": "stopped",
            "label": "舱盖未关",
            "severity": "error",
            "blocking": true,
            "recoverable_busy": false,
            "issues": [{"code": "ER:33", "label": "舱盖未关", "severity": "error", "action": "请关好舱盖后继续"}]
        }
    });
    s.state
        .store
        .probe_result(
            &epson.id,
            &epson.config.target_fingerprint(),
            "stopped",
            Some(epson_cap),
            None,
        )
        .unwrap();
    let e_page = png(200, 240, 0);
    let (e_status, e_err) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({"printer_id": epson.id, "pages_base64": [STANDARD.encode(&e_page)]})),
        )
        .await;
    assert_eq!(e_status, StatusCode::BAD_REQUEST, "{e_err}");
    assert!(
        e_err["error"].as_str().unwrap_or("").contains("舱盖未关"),
        "{e_err}"
    );
}
