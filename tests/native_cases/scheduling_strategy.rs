//! HTTP and end-to-end tests for global/per-job scheduling strategy and loose pool dispatch.
use super::*;

fn p900_capabilities(kind: u8, color: u8) -> Value {
    json!({
        "model_code": 0x6F, "media_width_mm": 12, "media_type": kind,
        "error_1": 0, "error_2": 0, "state_type": 0, "phase_type": 0,
        "extended_error": 0, "country_code": 48, "battery_level": 4,
        "media_width_code": 12, "media_length_mm": 0, "mode": 0,
        "phase_number": 0, "notification_number": 0,
        "tape_color": color, "text_color": 8, "raw_status_hex": "synthetic-p900-frame"
    })
}

fn p900_frame(state_type: u8, media: u8, color: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x6F, 0x30]);
    f[6] = 4;
    f[10] = 12;
    f[11] = media;
    f[18] = state_type;
    f[24] = color;
    f[25] = 8;
    f
}

async fn add_brother(s: &Server, model: &str, endpoint: &str, width: u8, cap: Value) -> Printer {
    let body = json!({
        "name": format!("Synthetic {model}"), "manufacturer": "Brother", "model": model,
        "adapter": "brother_raster", "endpoint": endpoint, "web_url": null,
        "media_width_mm": width, "enabled": true
    });
    let (status, created) = s.call(Method::POST, "/api/printers", Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let stored = s
        .state
        .store
        .printer(created["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    s.set_capability(&stored, cap);
    s.state.store.printer(&stored.id).unwrap().unwrap()
}

#[tokio::test]
async fn settings_api_requires_auth_validates_values_and_persists_global_strategy() {
    let s = Server::start().await;
    assert_eq!(
        s.client
            .get(format!("{}/api/settings", s.base))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let (code, initial) = s.call(Method::GET, "/api/settings", None).await;
    assert_eq!(code, StatusCode::OK, "{initial}");
    assert_eq!(initial["scheduling_strategy"], "model_and_media");

    let (code, bad) = s
        .call(
            Method::PUT,
            "/api/settings",
            Some(&json!({"scheduling_strategy": "anything"})),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{bad}");

    let (code, updated) = s
        .call(
            Method::PUT,
            "/api/settings",
            Some(&json!({"scheduling_strategy": "width_and_color"})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{updated}");
    assert_eq!(updated["scheduling_strategy"], "width_and_color");

    let (code, read_back) = s.call(Method::GET, "/api/settings", None).await;
    assert_eq!(code, StatusCode::OK, "{read_back}");
    assert_eq!(read_back["scheduling_strategy"], "width_and_color");

    let (code, overview) = s.call(Method::GET, "/api/overview", None).await;
    assert_eq!(code, StatusCode::OK, "{overview}");
    assert_eq!(
        overview["settings"]["scheduling_strategy"],
        "width_and_color"
    );
}

#[tokio::test]
async fn per_job_strategy_overrides_global_default_and_loose_pool_prints_after_preflight() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;
    let p950 = s.printer("tcp://127.0.0.1:19310", capabilities(1, 1)).await;
    // Different model (PT-P900W), non-laminated (3), matte white (32), same 12 mm & 360 dpi.
    let p900 = add_brother(&s, "PT-P900W", &peer_endpoint, 12, p900_capabilities(3, 32)).await;
    // Incompatible resolution (PT-P750W, 180 dpi).
    let mut p750_cap = capabilities(1, 1);
    p750_cap["model_code"] = json!(0x68);
    let p750 = add_brother(&s, "PT-P750W", "tcp://127.0.0.1:19312", 12, p750_cap).await;

    let pages = vec![png(57, 150, 0)];
    // Global default is model_and_media: p900 is rejected when strategy is omitted.
    let default_req = json!({
        "printer_id": p950.id,
        "pages_base64": [STANDARD.encode(&pages[0])],
        "candidate_printer_ids": [p900.id, p750.id]
    });
    let (code, strict_preview) = s
        .call(Method::POST, "/api/print/preview", Some(&default_req))
        .await;
    assert_eq!(code, StatusCode::OK, "{strict_preview}");
    assert_eq!(strict_preview["scheduling_strategy"], "model_and_media");
    assert_eq!(
        strict_preview["scheduling"]["targets"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Override per-job strategy to width_and_color without changing global default.
    let mut loose_req = default_req.clone();
    loose_req["scheduling_strategy"] = json!("width_and_color");
    let (code, loose_preview) = s
        .call(Method::POST, "/api/print/preview", Some(&loose_req))
        .await;
    assert_eq!(code, StatusCode::OK, "{loose_preview}");
    assert_eq!(loose_preview["scheduling_strategy"], "width_and_color");
    assert_eq!(loose_preview["scheduling"]["strategy"], "width_and_color");
    let targets = loose_preview["scheduling"]["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 2);
    let p750_row = loose_preview["scheduling"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == p750.id)
        .unwrap();
    assert_eq!(p750_row["eligible"], false);
    assert!(p750_row["reasons"].to_string().contains("分辨率不同"));

    // Invalid per-job strategy is rejected with 400.
    let mut invalid_req = default_req.clone();
    invalid_req["scheduling_strategy"] = json!("unknown");
    assert_eq!(
        s.call(Method::POST, "/api/print/preview", Some(&invalid_req))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    // Put a fixed job on p950 so the loose pool picks p900, and keep only p900 target authorized.
    let p900_target = targets
        .iter()
        .find(|t| t["printer_id"] == p900.id)
        .unwrap()
        .clone();
    let mut submit = create_body(&p950, &pages, 1, &loose_preview, "loose-override-job-001");
    submit["dispatch_mode"] = json!("pool");
    submit["scheduling_strategy"] = json!("width_and_color");
    submit["candidate_targets"] = json!([p900_target]);
    let (code, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&submit))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    assert_eq!(created["job"]["printer_id"], p900.id);
    assert_eq!(
        created["job"]["native"]["assignment"]["scheduling_strategy"],
        "width_and_color"
    );
    assert_eq!(
        created["job"]["native"]["settings"]["expected_media_type"],
        3
    );

    // Execute the queued job against a synthetic loopback PT-P900W printer.
    let device = tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&p900_frame(0, 3, 32)).await.unwrap();
        drop(probe);

        let (mut print, _) = listener.accept().await.unwrap();
        print.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        print.write_all(&p900_frame(0, 3, 32)).await.unwrap();
        let mut data = vec![0u8; 206 + 33 + 57 * 73];
        print.read_exact(&mut data).await.unwrap();
        assert_eq!(data.last(), Some(&0x1a));
        print.write_all(&p900_frame(1, 3, 32)).await.unwrap();
    });
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(printer.id, p900.id);
    timeout(
        Duration::from_secs(10),
        worker::execute(&s.state, &job, &printer),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(5), device)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        s.state.store.job(&job.id).unwrap().unwrap().status,
        "completed"
    );

    // Switch global default to width_and_color, then override a single preview back to strict.
    assert_eq!(
        s.call(
            Method::PUT,
            "/api/settings",
            Some(&json!({"scheduling_strategy": "width_and_color"})),
        )
        .await
        .0,
        StatusCode::OK
    );
    let (code, global_loose) = s
        .call(Method::POST, "/api/print/preview", Some(&default_req))
        .await;
    assert_eq!(code, StatusCode::OK, "{global_loose}");
    assert_eq!(global_loose["scheduling_strategy"], "width_and_color");
    assert_eq!(
        global_loose["scheduling"]["targets"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let mut strict_override = default_req;
    strict_override["scheduling_strategy"] = json!("model_and_media");
    let (code, overridden) = s
        .call(Method::POST, "/api/print/preview", Some(&strict_override))
        .await;
    assert_eq!(code, StatusCode::OK, "{overridden}");
    assert_eq!(overridden["scheduling_strategy"], "model_and_media");
    assert_eq!(
        overridden["scheduling"]["targets"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn loose_pool_job_fails_preflight_if_selected_peer_tape_changes_before_print() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer_endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;
    let p950 = s.printer("tcp://127.0.0.1:19320", capabilities(1, 1)).await;
    let p900 = add_brother(&s, "PT-P900W", &peer_endpoint, 12, p900_capabilities(3, 32)).await;
    let pages = vec![png(57, 150, 0)];
    let (code, loose_preview) = s
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": p950.id,
                "pages_base64": [STANDARD.encode(&pages[0])],
                "candidate_printer_ids": [p900.id],
                "scheduling_strategy": "width_and_color"
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{loose_preview}");
    let p900_target = loose_preview["scheduling"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["printer_id"] == p900.id)
        .unwrap()
        .clone();
    let mut submit = create_body(&p950, &pages, 1, &loose_preview, "loose-preflight-swap");
    submit["dispatch_mode"] = json!("pool");
    submit["scheduling_strategy"] = json!("width_and_color");
    submit["candidate_targets"] = json!([p900_target]);
    let (code, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&submit))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");

    // During worker preflight probe, p900 now reports yellow tape (color 4) instead of matte white (32).
    // The worker must fail preflight and never open a second print connection.
    let device = tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&p900_frame(0, 3, 4)).await.unwrap();
        drop(probe);
        assert!(
            timeout(Duration::from_millis(250), listener.accept())
                .await
                .is_err(),
            "preflight failure must not open print connection"
        );
    });
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    assert_eq!(printer.id, p900.id);
    timeout(
        Duration::from_secs(10),
        worker::execute(&s.state, &job, &printer),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(5), device)
        .await
        .unwrap()
        .unwrap();
    let result = s.state.store.job(&job.id).unwrap().unwrap();
    assert_eq!(result.status, "failed");
    assert!(result.detail.unwrap().contains("耗材"));
}
