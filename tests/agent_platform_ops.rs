//! Platform-side local-agent integration tests for runtime operations:
//! proxied probing (including device_busy_printing cache preservation), one-time payload tickets,
//! native & legacy printing across all failure/disconnect/reconciliation paths, and Epson feed/settings.

#[path = "common/agent_harness.rs"]
mod harness;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, add_and_bind_usb_printer, brother_status_32b, epson_status_8b,
    epson_status_78b, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use label_printer_platform::model::Printer;
use lp_agent_proto::{
    AgentHello, DeviceProbeResult, DeviceSettingsOp, DeviceSettingsResult, DeviceTapeFeedResult,
    ErrorCode, JobOutcome, JobPhase, JobProgress, JobResult, MessageBody, RawStatusFormat,
    RecentJobOutcome, SettingValue, SettingWriteOutcome, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

async fn submit_native_job(
    srv: &AgentTestServer,
    printer: &Printer,
    pages: &[String],
    key: &str,
) -> String {
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer.id,
                "pages_base64": pages,
                "copies": 1,
            })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer.id,
                "name": format!("Agent Job {key}"),
                "pages_base64": pages,
                "copies": 1,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(c_code, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn proxied_probe_brother_epson_and_busy_printing_preserves_cache() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "probe-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "probe-host").await;

    let p_brother = add_and_bind_usb_printer(
        &srv,
        &mut ws,
        &enrolled.agent_id,
        "04f9-2086-sn-PR01",
        "brother_raster",
        "Brother",
        "PT-P950NW",
        12,
    )
    .await;
    let p_epson78 = add_and_bind_usb_printer(
        &srv,
        &mut ws,
        &enrolled.agent_id,
        "04b8-0705-sn-PR02",
        "epson_labelworks",
        "Epson",
        "LW-Z5000",
        24,
    )
    .await;
    let p_epson8 = add_and_bind_usb_printer(
        &srv,
        &mut ws,
        &enrolled.agent_id,
        "04b8-0705-sn-PR03",
        "epson_labelworks",
        "Epson",
        "LW-700",
        24,
    )
    .await;

    // 1. Brother 32B probe succeeds.
    let probe_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", p_brother.id),
        None,
    );
    let probe_ws = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(env.payload, MessageBody::DeviceProbe(_)));
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                "04f9-2086-sn-PR01",
                &brother_status_32b(0x70, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P950NW",
                Some((0x30, 0x70)),
            ),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(probe_http, probe_ws);
    assert_eq!(c, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["capabilities"]["source"], "brother_agent_usb");

    // 2. Probe returning device_busy_printing must preserve cached ready status, NOT offline.
    let busy_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", p_brother.id),
        None,
    );
    let busy_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceProbeResult(DeviceProbeResult {
                device_key: "04f9-2086-sn-PR01".into(),
                ok: false,
                error_code: Some(ErrorCode::DeviceBusyPrinting),
                error_message: Some("设备正在打印".into()),
                raw_status_b64: None,
                raw_media_chip_b64: None,
                status_format: None,
                model_hint: None,
                series_code: None,
                model_code: None,
                editor_lite: false,
                observed_at: label_printer_platform::model::now(),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(busy_http, busy_ws);
    assert_eq!(c, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("正在打印"));
    // Stored printer cache must stay `ready` with intact capabilities (never overwritten with `offline`).
    let cached = srv.state.store.printer(&p_brother.id).unwrap().unwrap();
    assert_eq!(cached.status, "ready");
    assert_eq!(cached.capabilities["media_width_code"], 12);

    // 3. Epson 78B and 8B probes succeed.
    for (p, raw, fmt) in [
        (
            &p_epson78,
            epson_status_78b(5, 0, 0, 0, 0),
            RawStatusFormat::EpsonBinary78b,
        ),
        (
            &p_epson8,
            epson_status_8b(5, 0, 0, 0),
            RawStatusFormat::EpsonBinary8b,
        ),
    ] {
        let h = srv.admin(Method::POST, format!("/api/printers/{}/probe", p.id), None);
        let w = async {
            let env = recv_env(&mut ws).await;
            let key = match env.payload {
                MessageBody::DeviceProbe(r) => r.device_key,
                other => panic!("unexpected {other:?}"),
            };
            send_env(
                &mut ws,
                env.req_id,
                ok_probe_result(key, &raw, fmt, &p.config.model, None),
            )
            .await;
        };
        let ((c, body), ()) = tokio::join!(h, w);
        assert_eq!(c, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "ready");
        assert_eq!(body["capabilities"]["source"], "epson_agent_usb");
    }
}

#[tokio::test]
async fn proxied_printing_covers_ticket_security_completed_pre_start_uncertain_disconnect_and_reconcile()
 {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "print-host").await;
    let (_, code_other) = srv.issue_pair_code().await;
    let other_agent = srv.enroll(&code_other, "other-host").await;

    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "print-host").await;
    let printer = add_and_bind_usb_printer(
        &srv,
        &mut ws,
        &enrolled.agent_id,
        "04f9-2086-sn-PT01",
        "brother_raster",
        "Brother",
        "PT-P950NW",
        12,
    )
    .await;
    // Probe once so printer is ready with valid Brother capabilities.
    let probe_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", printer.id),
        None,
    );
    let probe_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                "04f9-2086-sn-PT01",
                &brother_status_32b(0x70, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P950NW",
                Some((0x30, 0x70)),
            ),
        )
        .await;
    };
    let ((c, _), ()) = tokio::join!(probe_http, probe_ws);
    assert_eq!(c, StatusCode::OK);

    let b_raw = brother_status_32b(0x70, 12, 1);
    let page = test_png_b64(100, 150);

    // Case A: Normal multi-page completion + one-time payload ticket security checks.
    let job_ok = submit_native_job(&srv, &printer, &[page.clone(), page.clone()], "agent-ok").await;
    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &b_raw,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(dispatch.job_id, job_ok);
    assert_eq!(dispatch.total_pages, 2);

    // Wrong agent token rejected (404 ticket bound to owning agent), missing ticket 401.
    let no_ticket = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(&enrolled.agent_token)
        .send()
        .await
        .unwrap();
    assert_eq!(no_ticket.status(), StatusCode::UNAUTHORIZED);
    let wrong_agent = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(&other_agent.agent_token)
        .header("X-Payload-Ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(wrong_agent.status(), StatusCode::NOT_FOUND);

    // Valid one-time download succeeds & matches SHA-256.
    let dl = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(&enrolled.agent_token)
        .header("X-Payload-Ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(dl.status(), StatusCode::OK);
    let bytes = dl.bytes().await.unwrap();
    assert_eq!(bytes.len(), dispatch.payload_bytes);
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(sha, dispatch.payload_sha256);

    // Replay of same ticket fails with 404.
    let replay = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(&enrolled.agent_token)
        .header("X-Payload-Ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::NOT_FOUND);

    send_env(
        &mut ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: job_ok.clone(),
            device_key: "04f9-2086-sn-PT01".into(),
            phase: JobPhase::PageConfirmed,
            confirmed_pages: 1,
            transmitted_pages: 1,
            total_pages: 2,
            raw_status_b64: None,
            detail: None,
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_ok.clone(),
            device_key: "04f9-2086-sn-PT01".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 2,
            transmitted_pages: Some(2),
            total_pages: 2,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(brother_status_32b(0x70, 12, 1))),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_ok).unwrap().unwrap().status == "completed" })
        .await;

    // Case B: pre_start_failed (non-busy) -> failed immediately, never needs_review.
    let job_fail = submit_native_job(
        &srv,
        &printer,
        std::slice::from_ref(&page),
        "agent-pre-fail",
    )
    .await;
    let d_fail = recv_dispatch_answering_probes(
        &mut ws,
        &b_raw,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(d_fail.job_id, job_fail);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_fail.clone(),
            device_key: "04f9-2086-sn-PT01".into(),
            outcome: JobOutcome::PreStartFailed,
            confirmed_pages: 0,
            transmitted_pages: Some(0),
            total_pages: 1,
            busy: false,
            error_code: Some(ErrorCode::MediaChanged),
            message: Some("装载耗材已变化".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_fail).unwrap().unwrap().status == "failed" })
        .await;

    // Case C: mid-print Uncertain -> needs_review with confirmed/transmitted counts, never auto-resent.
    let job_unc =
        submit_native_job(&srv, &printer, &[page.clone(), page.clone()], "agent-unc").await;
    let d_unc = recv_dispatch_answering_probes(
        &mut ws,
        &b_raw,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(d_unc.job_id, job_unc);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_unc.clone(),
            device_key: "04f9-2086-sn-PT01".into(),
            outcome: JobOutcome::Uncertain,
            confirmed_pages: 1,
            transmitted_pages: Some(2),
            total_pages: 2,
            busy: false,
            error_code: Some(ErrorCode::DeviceErrorState),
            message: Some("色带用尽".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_unc).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let j_unc = srv.state.store.job(&job_unc).unwrap().unwrap();
    let j_unc_native = j_unc.native.as_ref().unwrap();
    assert_eq!(j_unc_native.confirmed_pages, Some(1));
    assert!(
        j_unc.detail.as_deref().unwrap_or("").contains("色带用尽"),
        "detail={:?}",
        j_unc.detail
    );
    // Resolve it so queue can proceed to Case D.
    let (rc, _) = srv
        .admin(
            Method::POST,
            format!("/api/jobs/{job_unc}/resolve"),
            Some(json!({"outcome": "failed", "note": "人工核对结束"})),
        )
        .await;
    assert_eq!(rc, StatusCode::OK);

    // Case D: Disconnect mid-print -> needs_review with transmitted_pages = None;
    // reconnecting with recent_outcomes appends guidance WITHOUT silently flipping to completed.
    let job_dc = submit_native_job(&srv, &printer, &[page], "agent-dc").await;
    let d_dc = recv_dispatch_answering_probes(
        &mut ws,
        &b_raw,
        RawStatusFormat::Brother32b,
        "PT-P950NW",
        Some((0x30, 0x70)),
    )
    .await;
    assert_eq!(d_dc.job_id, job_dc);
    send_env(
        &mut ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: job_dc.clone(),
            device_key: "04f9-2086-sn-PT01".into(),
            phase: JobPhase::WritingStarted,
            confirmed_pages: 0,
            transmitted_pages: 1,
            total_pages: 1,
            raw_status_b64: None,
            detail: None,
        }),
    )
    .await;
    drop(ws);

    wait_until(|| async {
        srv.state.store.job(&job_dc).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let j_dc = srv.state.store.job(&job_dc).unwrap().unwrap();
    assert_eq!(j_dc.native.as_ref().unwrap().confirmed_pages, Some(0));
    assert!(
        j_dc.detail.as_deref().unwrap_or("").contains("连接中断"),
        "detail={:?}",
        j_dc.detail
    );

    // Reconnect and report recent_outcomes = Completed -> job stays needs_review with updated guidance.
    let mut ws2 = srv.connect_ws(&enrolled.agent_token).await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.1.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "print-host".into(),
            transports: vec![TransportKind::Usb],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![RecentJobOutcome {
                job_id: job_dc.clone(),
                transport: Some(TransportKind::Usb),
                device_key: "04f9-2086-sn-PT01".into(),
                outcome: JobOutcome::Completed,
                confirmed_pages: 1,
                transmitted_pages: Some(1),
                total_pages: 1,
                message: None,
                final_raw_status_b64: None,
                finished_at: label_printer_platform::model::now(),
            }],
            supported_features: vec![],
        }),
    )
    .await;
    let welcome2 = recv_env(&mut ws2).await;
    assert!(matches!(welcome2.payload, MessageBody::PlatformWelcome(_)));
    wait_until(|| async {
        srv.state
            .store
            .job(&job_dc)
            .unwrap()
            .unwrap()
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("代理重连")
    })
    .await;
    let j_dc_after = srv.state.store.job(&job_dc).unwrap().unwrap();
    assert_eq!(j_dc_after.status, "needs_review");
}

#[tokio::test]
async fn proxied_epson_tape_feed_and_device_settings_read_write() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "epson-ops-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "epson-ops-host").await;

    let printer = add_and_bind_usb_printer(
        &srv,
        &mut ws,
        &enrolled.agent_id,
        "04b8-0705-sn-EZ01",
        "epson_labelworks",
        "Epson",
        "LW-Z5000",
        24,
    )
    .await;
    let raw78 = STANDARD.encode(epson_status_78b(5, 0, 0, 0, 0));

    // 1. Tape feed & cut succeeds.
    let feed_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/tape-feed", printer.id),
        Some(json!({"cut": true})),
    );
    let feed_ws = async {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceTapeFeed(req) => assert!(req.cut),
            other => panic!("expected DeviceTapeFeed, got {other:?}"),
        }
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceTapeFeedResult(DeviceTapeFeedResult {
                device_key: "04b8-0705-sn-EZ01".into(),
                ok: true,
                error_code: None,
                error_message: None,
                final_raw_status_b64: Some(raw78.clone()),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(feed_http, feed_ws);
    assert_eq!(c, StatusCode::OK, "{body}");

    // 2. Cut prohibited maps to 400 Bad Request (matching LAN Epson behavior).
    let cut_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/tape-feed", printer.id),
        Some(json!({"cut": true})),
    );
    let cut_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceTapeFeedResult(DeviceTapeFeedResult {
                device_key: "04b8-0705-sn-EZ01".into(),
                ok: false,
                error_code: Some(ErrorCode::UnsupportedOperation),
                error_message: Some("当前耗材禁止裁切".into()),
                final_raw_status_b64: None,
            }),
        )
        .await;
    };
    let ((c, _), ()) = tokio::join!(cut_http, cut_ws);
    assert_eq!(c, StatusCode::BAD_REQUEST);

    // 3. Read device settings succeeds.
    let read_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/device-settings/read", printer.id),
        None,
    );
    let read_ws = async {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceSettings(req) => {
                assert!(matches!(req.op, DeviceSettingsOp::Read { .. }));
            }
            other => panic!("expected DeviceSettings, got {other:?}"),
        }
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                device_key: "04b8-0705-sn-EZ01".into(),
                ok: true,
                error_code: None,
                error_message: None,
                values: vec![
                    SettingValue {
                        item_id: 0x1011,
                        value: 2,
                    },
                    SettingValue {
                        item_id: 0x1009,
                        value: 1,
                    },
                ],
                writes: vec![],
                final_raw_status_b64: Some(raw78.clone()),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(read_http, read_ws);
    assert_eq!(c, StatusCode::OK, "{body}");
    assert_eq!(body["settings"]["half_cut_depth"], 2);
    assert_eq!(body["settings"]["power_off"], 1);

    // 4. Write device settings succeeds.
    let write_http = srv.admin(
        Method::PUT,
        format!("/api/printers/{}/device-settings", printer.id),
        Some(json!({"half_cut_depth": 3})),
    );
    let write_ws = async {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceSettings(req) => {
                assert!(matches!(req.op, DeviceSettingsOp::Write { .. }));
            }
            other => panic!("expected DeviceSettings write, got {other:?}"),
        }
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                device_key: "04b8-0705-sn-EZ01".into(),
                ok: true,
                error_code: None,
                error_message: None,
                values: vec![],
                writes: vec![SettingWriteOutcome {
                    item_id: 0x1011,
                    previous: Some(2),
                    requested: 3,
                    value: 3,
                }],
                final_raw_status_b64: Some(raw78),
            }),
        )
        .await;
    };
    let ((c, body), ()) = tokio::join!(write_http, write_ws);
    assert_eq!(c, StatusCode::OK, "{body}");
    assert_eq!(body["settings"]["half_cut_depth"], 3);
}

#[tokio::test]
async fn proxied_legacy_png_job_completes() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "legacy-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "legacy-host").await;

    let printer = add_and_bind_usb_printer(
        &srv,
        &mut ws,
        &enrolled.agent_id,
        "04b8-0705-sn-LG01",
        "epson_labelworks",
        "Epson",
        "LW-Z5000",
        24,
    )
    .await;
    let probe_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", printer.id),
        None,
    );
    let probe_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                "04b8-0705-sn-LG01",
                &epson_status_78b(5, 0, 0, 0, 0),
                RawStatusFormat::EpsonBinary78b,
                "LW-Z5000",
                None,
            ),
        )
        .await;
    };
    let ((c, _), ()) = tokio::join!(probe_http, probe_ws);
    assert_eq!(c, StatusCode::OK);

    let (jc, jbody) = srv
        .admin(
            Method::POST,
            "/api/jobs",
            Some(json!({
                "printer_id": printer.id,
                "name": "Legacy Epson Job",
                "document_format": "image/png",
                "copies": 1,
                "payload_base64": test_png_b64(200, 240),
                "idempotency_key": "legacy-agent-1"
            })),
        )
        .await;
    assert_eq!(jc, StatusCode::CREATED, "{jbody}");
    let job_id = jbody["id"].as_str().unwrap().to_owned();

    let d_legacy = recv_dispatch_answering_probes(
        &mut ws,
        &epson_status_78b(5, 0, 0, 0, 0),
        RawStatusFormat::EpsonBinary78b,
        "LW-Z5000",
        None,
    )
    .await;
    assert_eq!(d_legacy.job_id, job_id);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_id.clone(),
            device_key: "04b8-0705-sn-LG01".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(epson_status_78b(5, 0, 0, 0, 1))),
        }),
    )
    .await;

    wait_until(|| async { srv.state.store.job(&job_id).unwrap().unwrap().status == "completed" })
        .await;
    let final_p = srv.state.store.printer(&printer.id).unwrap().unwrap();
    assert_eq!(final_p.status, "ready");
    let _: Value = json!(final_p);
}
