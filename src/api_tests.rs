use super::*;
use crate::config::Config;
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

fn state() -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "test-fixture-access-key-never-a-real-credential".into(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap()
}
async fn request(
    s: &AppState,
    method: &str,
    path: &str,
    body: Value,
    auth: bool,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if auth {
        req = req.header("authorization", format!("Bearer {}", s.config.token));
    }
    let response = router(s.clone())
        .oneshot(
            req.body(Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 20 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
async fn printer(s: &AppState) -> String {
    let (code,p)=request(s,"POST","/api/printers",json!({"name":"模拟设备","manufacturer":"模拟器","model":"test","location":"测试","adapter":"raw_tcp","endpoint":"tcp://127.0.0.1:9100","enabled":true}),true).await;
    assert_eq!(code, StatusCode::CREATED, "{p}");
    p["id"].as_str().unwrap().into()
}

#[tokio::test]
async fn protected_routes_require_auth_and_static_has_security_headers() {
    let s = state();
    assert_eq!(
        request(&s, "GET", "/api/overview", Value::Null, false)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let (code, overview) = request(&s, "GET", "/api/overview", Value::Null, true).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(overview["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(overview["capabilities"]["wifi_direct_agent"], true);
    let (health_code, health) = request(&s, "GET", "/healthz", Value::Null, false).await;
    assert_eq!(health_code, StatusCode::OK);
    assert_eq!(health, json!({"status":"ok"}));
    let response = router(s)
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.headers()["x-frame-options"], "DENY");
    assert!(response.headers().contains_key("content-security-policy"));
}

#[tokio::test]
async fn api_replay_returns_original_job_and_conflicting_key_is_409() {
    let s = state();
    let id = printer(&s).await;
    let body = json!({"printer_id":id,"name":"三字节模拟任务","document_format":"application/octet-stream","copies":1,"payload_base64":STANDARD.encode(b"abc"),"idempotency_key":"test-idempotency"});
    let (code, first) = request(&s, "POST", "/api/jobs", body.clone(), true).await;
    assert_eq!(code, StatusCode::CREATED, "{first}");
    let (code, second) = request(&s, "POST", "/api/jobs", body.clone(), true).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(first["id"], second["id"]);
    let mut changed = body;
    changed["name"] = json!("不同任务");
    assert_eq!(
        request(&s, "POST", "/api/jobs", changed, true).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn raw_pdf_is_rejected_and_queued_cancel_is_atomic() {
    let s = state();
    let id = printer(&s).await;
    let mut body = json!({"printer_id":id,"name":"格式检查","document_format":"application/octet-stream","copies":1,"payload_base64":STANDARD.encode(b"%PDF-1.4"),"idempotency_key":"test-format-key"});
    assert_eq!(
        request(&s, "POST", "/api/jobs", body.clone(), true).await.0,
        StatusCode::BAD_REQUEST
    );
    body["payload_base64"] = json!(STANDARD.encode(b"abc"));
    let (_, j) = request(&s, "POST", "/api/jobs", body, true).await;
    let path = format!("/api/jobs/{}/cancel", j["id"].as_str().unwrap());
    assert_eq!(
        request(&s, "POST", &path, json!({}), true).await.1["status"],
        "canceled"
    );
    assert!(s.store.claim().unwrap().is_none());
}

#[tokio::test]
async fn only_uncertain_jobs_allow_manual_resolution() {
    let s = state();
    let id = printer(&s).await;
    let (_,j)=request(&s,"POST","/api/jobs",json!({"printer_id":id,"name":"核对","document_format":"application/octet-stream","copies":1,"payload_base64":STANDARD.encode(b"abc"),"idempotency_key":"test-resolve-key"}),true).await;
    let id = j["id"].as_str().unwrap();
    let path = format!("/api/jobs/{id}/resolve");
    assert_eq!(
        request(
            &s,
            "POST",
            &path,
            json!({"outcome":"completed","note":"已核对"}),
            true
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    s.store.claim().unwrap();
    s.store
        .transition(id, &["sending"], "needs_review", None, "fixture", "test")
        .unwrap();
    let (status, j) = request(
        &s,
        "POST",
        &path,
        json!({"outcome":"completed","note":"操作员核对现场输出"}),
        true,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(j["status"], "completed");
    assert!(j["detail"].as_str().unwrap().starts_with("人工确认"));
}

#[tokio::test]
async fn recovery_of_a_generic_job_is_consumed_once() {
    let s = state();
    let (_, device) = request(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name":"模拟设备","manufacturer":"","model":"","adapter":"ipp",
            "endpoint":"ipp://127.0.0.1/ipp/print"
        }),
        true,
    )
    .await;
    let id = device["id"].as_str().unwrap();
    let p = s.store.printer(id).unwrap().unwrap();
    s.store
        .probe_result(
            id,
            &p.config.target_fingerprint(),
            "ready",
            Some(json!({})),
            None,
        )
        .unwrap();
    let (_, job) = request(
        &s,
        "POST",
        "/api/jobs",
        json!({
            "printer_id":id,"name":"模拟任务","document_format":"application/pdf","copies":1,
            "payload_base64":STANDARD.encode(b"%PDF-1.4"),"idempotency_key":"job-recovery-case"
        }),
        true,
    )
    .await;
    let id = job["id"].as_str().unwrap();
    s.store
        .transition(id, &["queued"], "needs_review", None, "待核对", "test")
        .unwrap()
        .unwrap();
    let path = format!("/api/jobs/{id}/recover");
    let mut retry = json!({"action":"retry","resume_from_page":1,"idempotency_key":"first-retry"});
    assert_eq!(
        request(&s, "POST", &path, retry.clone(), true).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        request(&s, "POST", &path, retry.clone(), true).await.0,
        StatusCode::OK
    );
    retry["idempotency_key"] = json!("second-retry");
    assert_eq!(
        request(&s, "POST", &path, retry, true).await.0,
        StatusCode::CONFLICT
    );
    let options = s
        .store
        .recovery_options(id, None, &s.config)
        .unwrap()
        .unwrap();
    assert!(options.already_handled && !options.can_recover);
    assert_eq!(s.store.counts().unwrap()["attention"], 0);
    // A v4 record written by the earlier application only has its audit event.
    s.store
        .lock()
        .unwrap()
        .execute(
            "UPDATE jobs SET data=json_remove(data,'$.recovery') WHERE id=?1",
            [id],
        )
        .unwrap();
    assert!(
        s.store
            .recovery_options(id, None, &s.config)
            .unwrap()
            .unwrap()
            .already_handled
    );
}

#[tokio::test]
async fn abandon_replay_cannot_change_the_operator_confirmation() {
    let s = state();
    let printer = printer(&s).await;
    let (_, job) = request(&s, "POST", "/api/jobs", json!({
        "printer_id":printer,"name":"模拟任务","document_format":"application/octet-stream","copies":1,
        "payload_base64":STANDARD.encode(b"abc"),"idempotency_key":"abandon-replay-job"
    }), true).await;
    let id = job["id"].as_str().unwrap();
    s.store
        .transition_with_confirmed(
            id,
            &["queued"],
            "needs_review",
            None,
            "待核对",
            "test",
            Some(1),
        )
        .unwrap()
        .unwrap();
    let path = format!("/api/jobs/{id}/recover");
    let mut body =
        json!({"action":"abandon","note":"现场核对","idempotency_key":"abandon-replay-key"});
    let (status, result) = request(&s, "POST", &path, body.clone(), true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        result["original_job"]["recovery"]["confirmed_completed_pages"],
        1
    );
    assert_eq!(
        request(&s, "POST", &path, body.clone(), true).await.0,
        StatusCode::OK
    );
    body["confirmed_pages"] = json!(0);
    assert_eq!(
        request(&s, "POST", &path, body.clone(), true).await.0,
        StatusCode::CONFLICT
    );
    body["confirmed_pages"] = json!(1);
    body["note"] = json!("待核对");
    assert_eq!(
        request(&s, "POST", &path, body, true).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn reachable_raw_printer_allows_manual_retry() {
    let s = state();
    let id = printer(&s).await;
    let p = s.store.printer(&id).unwrap().unwrap();
    s.store
        .probe_result(
            &id,
            &p.config.target_fingerprint(),
            "port_ready",
            Some(json!({})),
            None,
        )
        .unwrap();
    let (_, job) = request(&s, "POST", "/api/jobs", json!({
        "printer_id":id,"name":"模拟任务","document_format":"application/octet-stream","copies":1,
        "payload_base64":STANDARD.encode(b"abc"),"idempotency_key":"raw-recovery-case"
    }), true).await;
    let id = job["id"].as_str().unwrap();
    s.store
        .transition(
            id,
            &["queued"],
            "submitted_unconfirmed",
            None,
            "待核对",
            "test",
        )
        .unwrap()
        .unwrap();
    let options = s
        .store
        .recovery_options(id, None, &s.config)
        .unwrap()
        .unwrap();
    assert!(options.original_printer.can_retry);
    let body = json!({"action":"retry","resume_from_page":1,"idempotency_key":"manual-raw-retry"});
    assert_eq!(
        request(&s, "POST", &format!("/api/jobs/{id}/recover"), body, true)
            .await
            .0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn endpoint_churn_reclaims_unused_locks_and_preserves_active_guards() {
    let s = state();
    let endpoint = "tcp://127.0.0.1:9100";
    let held = s.device_lock(endpoint).await.lock_owned().await;
    // Different protocol registrations on the same host share the active lock.
    assert!(
        s.device_lock("ipp://127.0.0.1:631/ipp/print")
            .await
            .try_lock()
            .is_err()
    );
    assert!(
        s.device_lock("tcp://[::ffff:127.0.0.1]:9100")
            .await
            .try_lock()
            .is_err()
    );
    // Distinct hosts create separate locks whose idle entries are reclaimed before growing.
    for host in 1..65u8 {
        drop(s.device_lock(&format!("tcp://127.0.1.{host}:9100")).await);
    }
    assert!(s.device_lock(endpoint).await.try_lock().is_err());
    assert!(s.gates.lock().await.len() < 64);
    assert_eq!(
        crate::device_lock_key("tcp://[2001:db8:0000::0001]:9100"),
        crate::device_lock_key("ipps://[2001:db8::1]:443/ipp/print")
    );
    drop(held);
    assert!(s.device_lock(endpoint).await.try_lock().is_ok());
}

#[tokio::test]
async fn overview_and_printers_expose_pool_readiness_and_unsettled_counts() {
    let s = state();
    let (code, created) = request(
        &s,
        "POST",
        "/api/printers",
        json!({
            "name":"兄弟 P950","manufacturer":"Brother","model":"PT-P950NW","location":"测试",
            "adapter":"brother_raster","endpoint":"tcp://127.0.0.1:9100","media_width_mm":12,"enabled":true
        }),
        true,
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap().to_owned();
    // Newly created unprobed printer is not pool-ready.
    let (_, list) = request(&s, "GET", "/api/printers", Value::Null, true).await;
    let item = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap();
    assert_eq!(item["pool_ready"], false);
    assert_eq!(item["pool_reason"], "请先同步");

    // After a healthy probe, both /api/overview and /api/printers report pool_ready=true.
    let p = s.store.printer(&id).unwrap().unwrap();
    let cap = json!({
        "model_code": 0x70, "media_width_mm": 12, "media_type": 1,
        "error_1": 0, "error_2": 0, "state_type": 0, "phase_type": 0,
        "extended_error": 0, "country_code": 48, "battery_level": 4,
        "media_width_code": 12, "media_length_mm": 0, "mode": 0,
        "phase_number": 0, "notification_number": 0,
        "tape_color": 1, "text_color": 8,
        "raw_status_hex": "synthetic-api-frame",
        "device_state": {"blocking": false, "category": "ready", "label": "就绪"}
    });
    s.store
        .probe_result(
            &id,
            &p.config.target_fingerprint(),
            "ready",
            Some(cap.clone()),
            None,
        )
        .unwrap();
    let (_, overview) = request(&s, "GET", "/api/overview", Value::Null, true).await;
    let p_ov = overview["printers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap();
    assert_eq!(p_ov["pool_ready"], true);
    assert!(p_ov["pool_reason"].is_null());
    assert!(
        p_ov["media_signature"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(p_ov["unsettled_jobs"], 0);

    // Offline printer is rejected in both /api/overview and /api/printers.
    s.store
        .probe_result(
            &id,
            &p.config.target_fingerprint(),
            "offline",
            Some(cap),
            Some("connection refused".into()),
        )
        .unwrap();
    let (_, overview) = request(&s, "GET", "/api/overview", Value::Null, true).await;
    let p_ov = overview["printers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id)
        .unwrap();
    assert_eq!(p_ov["pool_ready"], false);
    assert_eq!(p_ov["pool_reason"], "离线");
}

#[tokio::test]
async fn recovery_options_marks_confirmed_unsent_only_for_preflight_failures() {
    let s = state();
    let pid = printer(&s).await;

    let make_job = |key: &str| {
        json!({
            "printer_id": pid,
            "name": format!("任务 {key}"),
            "document_format": "application/octet-stream",
            "copies": 1,
            "payload_base64": STANDARD.encode(b"abc"),
            "idempotency_key": key,
        })
    };

    // 1. Confirmed preflight failure (0 transmitted, 0 confirmed, status=failed) -> confirmed_unsent=true
    let (_, j1) = request(
        &s,
        "POST",
        "/api/jobs",
        make_job("unsent-preflight-1"),
        true,
    )
    .await;
    let id1 = j1["id"].as_str().unwrap();
    s.store.claim().unwrap();
    s.store
        .transition_with_outcome(
            id1,
            &["sending"],
            "failed",
            None,
            "发送前校验失败：未装标签带",
            "job.preflight_failed",
            Some(0),
            Some(0),
        )
        .unwrap()
        .unwrap();
    let (code, opt1) = request(
        &s,
        "GET",
        &format!("/api/jobs/{id1}/recovery"),
        Value::Null,
        true,
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(opt1["confirmed_unsent"], true);

    // 2. Mid-print uncertain with 0 confirmed pages -> confirmed_unsent=false
    let (_, j2) = request(
        &s,
        "POST",
        "/api/jobs",
        make_job("unsent-uncertain-2"),
        true,
    )
    .await;
    let id2 = j2["id"].as_str().unwrap();
    s.store.claim().unwrap();
    s.store
        .transition_with_outcome(
            id2,
            &["sending"],
            "needs_review",
            None,
            "打印中断（连接断开），已完 0/1 张",
            "job.uncertain",
            Some(0),
            Some(1),
        )
        .unwrap()
        .unwrap();
    let (_, opt2) = request(
        &s,
        "GET",
        &format!("/api/jobs/{id2}/recovery"),
        Value::Null,
        true,
    )
    .await;
    assert_eq!(opt2["confirmed_unsent"], false);

    // 3. Submitted then device aborted -> status=failed, NOT preflight -> confirmed_unsent=false
    let (_, j3) = request(&s, "POST", "/api/jobs", make_job("unsent-aborted-3"), true).await;
    let id3 = j3["id"].as_str().unwrap();
    s.store
        .transition(
            id3,
            &["queued"],
            "submitted",
            Some(7),
            "已接收",
            "job.submission",
        )
        .unwrap()
        .unwrap();
    s.store
        .transition(
            id3,
            &["submitted"],
            "failed",
            None,
            "设备已终止任务",
            "job.device_status",
        )
        .unwrap()
        .unwrap();
    let (_, opt3) = request(
        &s,
        "GET",
        &format!("/api/jobs/{id3}/recovery"),
        Value::Null,
        true,
    )
    .await;
    assert_eq!(opt3["confirmed_unsent"], false);

    // 4. RAW submitted_unconfirmed -> confirmed_unsent=false
    let (_, j4) = request(&s, "POST", "/api/jobs", make_job("unsent-raw-4"), true).await;
    let id4 = j4["id"].as_str().unwrap();
    s.store
        .transition(
            id4,
            &["queued"],
            "submitted_unconfirmed",
            None,
            "已发送",
            "job.submission",
        )
        .unwrap()
        .unwrap();
    let (_, opt4) = request(
        &s,
        "GET",
        &format!("/api/jobs/{id4}/recovery"),
        Value::Null,
        true,
    )
    .await;
    assert_eq!(opt4["confirmed_unsent"], false);
}
