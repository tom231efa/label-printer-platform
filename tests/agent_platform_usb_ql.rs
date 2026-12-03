//! Platform-side local-agent USB integration tests for previous-gen Brother QL (`brother_ql`):
//! auto-registration, Editor Lite switching, candidate confirmation, hotplug offline/replug,
//! 32-byte status decoding, multi-page printing, TIFF compression policy, media mismatch rejection,
//! print-pool exclusion, and post-write interruption entering `needs_review`.

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use helpers::{
    download_and_verify_payload, job_confirmed_pages, probe_usb_via_api, send_progress,
    send_result, submit_native_job_with_settings, usb_device,
};
use label_printer_platform::{models, protocol::brother_ql};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, BrotherNotifyMode, DeviceEventKind, DeviceProbeResult,
    ErrorCode, ExpectedMedia, IdentificationConfidence, JobOutcome, JobPhase, MessageBody,
    RawStatusFormat, SwitchEditorLiteResult, TransportKind, TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn ql_status_32b(
    ql: &brother_ql::QlModel,
    media_type: u8,
    width_code: u8,
    length_code: u8,
    error_2: u8,
    two_color_roll: bool,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = ql.series_code;
    f[4] = ql.model_code;
    f[5] = 0x30;
    f[9] = error_2;
    f[10] = width_code;
    f[11] = media_type;
    f[17] = length_code;
    if two_color_roll {
        f[25] = 0x80;
    }
    f
}

#[tokio::test]
async fn ql_usb_lifecycle_candidate_editor_lite_probe_and_pool_exclusion() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "ql-host").await;

    let ql800 = &brother_ql::QL_800;
    let ql1100 = &brother_ql::QL_1100;
    let ql820 = &brother_ql::QL_820NWB;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(
                    "04f9-209b-sn-QL800A",
                    Some(0x209B),
                    Some(models::ADAPTER_BROTHER_QL),
                    Some("QL-800"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                usb_device(
                    "04f9-20aa-sn-QL1100C",
                    Some(0x20AA),
                    Some(models::ADAPTER_BROTHER_QL),
                    None,
                    IdentificationConfidence::Candidate,
                    false,
                ),
                usb_device(
                    "04f9-209d-el-QL820EL",
                    Some(0x209D),
                    Some(models::ADAPTER_BROTHER_QL),
                    Some("QL-820NWB"),
                    IdentificationConfidence::Candidate,
                    true,
                ),
            ],
        }),
    )
    .await;

    let mut switched_el = false;
    let mut probed_ql800 = false;
    let mut probed_ql820_count = 0usize;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while !(switched_el && probed_ql800 && probed_ql820_count >= 2)
        && tokio::time::Instant::now() < deadline
    {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) if req.device_key == "04f9-209b-sn-QL800A" => {
                probed_ql800 = true;
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &ql_status_32b(ql800, 0x0A, 29, 0, 0, false),
                        RawStatusFormat::Brother32b,
                        "QL-800",
                        Some((ql800.series_code, ql800.model_code)),
                    ),
                )
                .await;
            }
            MessageBody::DeviceSwitchEditorLite(req) => {
                assert_eq!(req.device_key, "04f9-209d-el-QL820EL");
                switched_el = true;
                send_env(
                    &mut ws,
                    env.req_id,
                    MessageBody::DeviceSwitchEditorLiteResult(SwitchEditorLiteResult {
                        device_key: req.device_key,
                        ok: true,
                        new_device_key: Some("04f9-209d-sn-QL820OK".into()),
                        error_code: None,
                        error_message: None,
                    }),
                )
                .await;
            }
            MessageBody::DeviceProbe(req) if req.device_key == "04f9-209d-sn-QL820OK" => {
                probed_ql820_count += 1;
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &ql_status_32b(ql820, 0x0A, 62, 0, 0, false),
                        RawStatusFormat::Brother32b,
                        "QL-820NWB",
                        Some((ql820.series_code, ql820.model_code)),
                    ),
                )
                .await;
            }
            other => panic!("unexpected ws message during QL inventory: {other:?}"),
        }
    }

    wait_until(|| async {
        let printers = srv.state.store.printers().unwrap();
        printers.len() == 2 && printers.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let p800 = printers
        .iter()
        .find(|p| p.config.model == "QL-800")
        .unwrap();
    let p820 = printers
        .iter()
        .find(|p| p.config.model == "QL-820NWB")
        .unwrap();
    assert_eq!(p800.config.media_width_mm, Some(29));
    assert_eq!(p800.capabilities["source"], "brother_ql_agent_usb");
    assert_eq!(p820.config.media_width_mm, Some(62));

    // Candidate QL-1100 stays pending until operator confirms model.
    let (c, agents) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(c, StatusCode::OK);
    let cand = agents["items"][0]["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["device_key"] == "04f9-20aa-sn-QL1100C")
        .unwrap();
    assert!(cand["printer_id"].is_null());

    let reg_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/devices/register", enrolled.agent_id),
        Some(json!({
            "device_key": "04f9-20aa-sn-QL1100C",
            "adapter": "brother_ql",
            "model": "QL-1100"
        })),
    );
    let reg_ws = async {
        let env = recv_env(&mut ws).await;
        let req = match env.payload {
            MessageBody::DeviceProbe(r) => r,
            other => panic!("expected probe on candidate register, got {other:?}"),
        };
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &ql_status_32b(ql1100, 0x0A, 62, 0, 0, false),
                RawStatusFormat::Brother32b,
                "QL-1100",
                Some((ql1100.series_code, ql1100.model_code)),
            ),
        )
        .await;
    };
    let ((rc, rbody), ()) = tokio::join!(reg_http, reg_ws);
    assert_eq!(rc, StatusCode::CREATED, "{rbody}");
    assert_eq!(rbody["model"], "QL-1100");
    assert_eq!(rbody["status"], "ready");
    assert_eq!(rbody["capabilities"]["source"], "brother_ql_agent_usb");

    // Rename QL-800, unplug -> offline preserving name, replug -> ready preserving name.
    let mut renamed = p800.config.clone();
    renamed.name = "发货台 QL-800".into();
    let (uc, _) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}", p800.id),
            Some(serde_json::to_value(&renamed).unwrap()),
        )
        .await;
    assert_eq!(uc, StatusCode::OK);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            transport: TransportKind::Usb,
            device_key: "04f9-209b-sn-QL800A".into(),
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state.store.printer(&p800.id).unwrap().unwrap().status == "offline"
    })
    .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            transport: TransportKind::Usb,
            device_key: "04f9-209b-sn-QL800A".into(),
            device: Some(usb_device(
                "04f9-209b-sn-QL800A",
                Some(0x209B),
                Some(models::ADAPTER_BROTHER_QL),
                Some("QL-800"),
                IdentificationConfidence::Confirmed,
                false,
            )),
        }),
    )
    .await;
    let env = recv_env(&mut ws).await;
    assert!(matches!(env.payload, MessageBody::DeviceProbe(_)));
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            "04f9-209b-sn-QL800A",
            &ql_status_32b(ql800, 0x0A, 62, 0, 0, true),
            RawStatusFormat::Brother32b,
            "QL-800",
            Some((ql800.series_code, ql800.model_code)),
        ),
    )
    .await;
    wait_until(|| async { srv.state.store.printer(&p800.id).unwrap().unwrap().status == "ready" })
        .await;
    let reloaded = srv.state.store.printer(&p800.id).unwrap().unwrap();
    assert_eq!(reloaded.config.name, "发货台 QL-800");
    assert_eq!(reloaded.config.media_width_mm, Some(62));
    assert_eq!(
        reloaded.capabilities["loaded_media"]["two_color_detected"],
        true
    );

    // Die-cut 29x90, DeviceBusyPrinting cache preservation, and cover open -> stopped.
    let (sc, body) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p800.id,
        models::ADAPTER_BROTHER_QL,
        &ql_status_32b(ql800, 0x0B, 29, 90, 0, false),
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(sc, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["capabilities"]["loaded_media"]["kind"], "die_cut");
    assert_eq!(
        body["capabilities"]["loaded_media"]["matched_code"],
        "29x90"
    );

    let busy_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/probe", p800.id),
        None,
    );
    let busy_ws = async {
        let env = recv_env(&mut ws).await;
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceProbeResult(DeviceProbeResult {
                device_key: "04f9-209b-sn-QL800A".into(),
                ok: false,
                error_code: Some(ErrorCode::DeviceBusyPrinting),
                error_message: Some("设备正在打印".into()),
                raw_status_b64: None,
                status_format: None,
                model_hint: None,
                series_code: None,
                model_code: None,
                editor_lite: false,
                observed_at: label_printer_platform::model::now(),
                raw_media_chip_b64: None,
            }),
        )
        .await;
    };
    let ((bc, _), ()) = tokio::join!(busy_http, busy_ws);
    assert_eq!(bc, StatusCode::CONFLICT);
    assert_eq!(
        srv.state.store.printer(&p800.id).unwrap().unwrap().status,
        "ready"
    );

    let (sc, body) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p800.id,
        models::ADAPTER_BROTHER_QL,
        &ql_status_32b(ql800, 0x0B, 29, 90, 0x10, false),
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(sc, StatusCode::OK);
    assert_eq!(body["status"], "stopped");
    assert_eq!(body["capabilities"]["native_print_allowed"], false);

    // BT Classic rejected on USB-only QL-800, print pool disabled, Epson-only ops rejected.
    let (bt_c, _) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/devices/register", enrolled.agent_id),
            Some(json!({
                "device_key": "020000000800",
                "transport": "bt_classic",
                "adapter": "brother_ql",
                "model": "QL-800"
            })),
        )
        .await;
    assert_eq!(bt_c, StatusCode::BAD_REQUEST);

    let (_, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    let p800_view = plist
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == p800.id)
        .unwrap();
    assert_eq!(p800_view["pool_ready"], false);
    assert_eq!(p800_view["pool_reason"], "不支持打印池");

    let (feed_c, _) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{}/tape-feed", p800.id),
            Some(json!({"cut": false})),
        )
        .await;
    assert_eq!(feed_c, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ql_usb_print_multipage_compression_media_mismatch_and_uncertain() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql-print-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "ql-print-host").await;

    let ql800 = &brother_ql::QL_800;
    let ql1100 = &brother_ql::QL_1100;
    let raw800_62 = ql_status_32b(ql800, 0x0A, 62, 0, 0, false);
    let raw800_29x90 = ql_status_32b(ql800, 0x0B, 29, 90, 0, false);
    let raw1100_62 = ql_status_32b(ql1100, 0x0A, 62, 0, 0, false);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(
                    "04f9-209b-sn-QLP1",
                    Some(0x209B),
                    Some(models::ADAPTER_BROTHER_QL),
                    Some("QL-800"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                usb_device(
                    "04f9-20aa-sn-QLP2",
                    Some(0x20AA),
                    Some(models::ADAPTER_BROTHER_QL),
                    Some("QL-1100"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
            ],
        }),
    )
    .await;

    for _ in 0..2 {
        let env = recv_env(&mut ws).await;
        let req = match env.payload {
            MessageBody::DeviceProbe(r) => r,
            other => panic!("expected initial probe, got {other:?}"),
        };
        if req.device_key == "04f9-209b-sn-QLP1" {
            send_env(
                &mut ws,
                env.req_id,
                ok_probe_result(
                    req.device_key,
                    &raw800_62,
                    RawStatusFormat::Brother32b,
                    "QL-800",
                    Some((ql800.series_code, ql800.model_code)),
                ),
            )
            .await;
        } else {
            send_env(
                &mut ws,
                env.req_id,
                ok_probe_result(
                    req.device_key,
                    &raw1100_62,
                    RawStatusFormat::Brother32b,
                    "QL-1100",
                    Some((ql1100.series_code, ql1100.model_code)),
                ),
            )
            .await;
        }
    }
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let p800 = printers
        .iter()
        .find(|p| p.config.model == "QL-800")
        .unwrap();
    let p1100 = printers
        .iter()
        .find(|p| p.config.model == "QL-1100")
        .unwrap();

    // 1. QL-800 (no TIFF compression) 2-page print -> completed with confirmed_pages = 2.
    let (_, cap800) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p800.id),
            None,
        )
        .await;
    let h800 = cap800["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let min_len = cap800["modes"][0]["min_length_dots"].as_u64().unwrap() as u32;
    let page = test_png_b64(min_len.max(360), h800);
    let (job_ok, _) = submit_native_job_with_settings(
        &srv,
        &p800.id,
        &[page.clone(), page.clone()],
        1,
        json!({"mode": "standard", "media_code": "62", "cut_mode": "after_job"}),
        "ql800-ok",
    )
    .await;
    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &raw800_62,
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(dispatch.job_id, job_ok);
    assert_eq!(dispatch.total_pages, 2);
    match &dispatch.expected_media {
        Some(ExpectedMedia::BrotherQl(m)) => {
            assert_eq!(m.series_code, ql800.series_code);
            assert_eq!(m.model_code, ql800.model_code);
            assert_eq!(m.media_type, 0x0A);
            assert_eq!(m.media_width_code, 62);
            assert_eq!(m.media_length_code, 0);
        }
        other => panic!("expected BrotherQl ExpectedMedia, got {other:?}"),
    }
    match &dispatch.transport_plan {
        TransportPlan::BrotherQlUsb(plan) => {
            assert_eq!(plan.pages.len(), 2);
            assert_eq!(plan.chunk_size, 10_000);
            assert!(!plan.send_auto_status_enable);
            assert_eq!(plan.switch_to_mode_byte, None);
            assert_eq!(plan.restore_mode_byte, None);
            assert_eq!(plan.notify_mode, BrotherNotifyMode::ThreeFramePerPage);
        }
        other => panic!("expected BrotherQlUsb plan, got {other:?}"),
    }
    let payload = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
    assert!(
        !payload.windows(2).any(|w| w == [0x4D, 0x02]),
        "QL-800 payload must stay uncompressed"
    );
    assert!(payload.windows(4).any(|w| w == [0x1B, 0x69, 0x21, 0x00]));

    send_progress(
        &mut ws,
        &job_ok,
        &dispatch.device_key,
        JobPhase::WritingStarted,
        0,
        1,
        2,
    )
    .await;
    send_progress(
        &mut ws,
        &job_ok,
        &dispatch.device_key,
        JobPhase::PageConfirmed,
        1,
        1,
        2,
    )
    .await;
    send_result(
        &mut ws,
        &job_ok,
        &dispatch.device_key,
        JobOutcome::Completed,
        false,
        2,
        Some(2),
        2,
        None,
        None,
        Some(&raw800_62),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_ok).unwrap().unwrap().status == "completed" })
        .await;
    assert_eq!(
        job_confirmed_pages(&srv.state.store.job(&job_ok).unwrap().unwrap()),
        Some(2)
    );

    // 2. QL-1100 enables TIFF PackBits compression (`M 02`).
    let (job_1100, _) = submit_native_job_with_settings(
        &srv,
        &p1100.id,
        std::slice::from_ref(&page),
        1,
        json!({"mode": "standard", "media_code": "62", "cut_mode": "after_job"}),
        "ql1100-tiff",
    )
    .await;
    let d1100 = recv_dispatch_answering_probes(
        &mut ws,
        &raw1100_62,
        RawStatusFormat::Brother32b,
        "QL-1100",
        Some((ql1100.series_code, ql1100.model_code)),
    )
    .await;
    let p1100_bytes = download_and_verify_payload(&srv, &enrolled.agent_token, &d1100).await;
    assert!(
        p1100_bytes.windows(2).any(|w| w == [0x4D, 0x02]),
        "QL-1100 payload must enable TIFF compression"
    );
    send_result(
        &mut ws,
        &job_1100,
        &d1100.device_key,
        JobOutcome::Completed,
        false,
        1,
        Some(1),
        1,
        None,
        None,
        Some(&raw1100_62),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_1100).unwrap().unwrap().status == "completed" })
        .await;

    // 3. Media mismatch at preflight (roll swapped to die-cut 29x90) -> fails before JobDispatch.
    let (job_mismatch, _) = submit_native_job_with_settings(
        &srv,
        &p800.id,
        std::slice::from_ref(&page),
        1,
        json!({"mode": "standard", "media_code": "62", "cut_mode": "after_job"}),
        "ql800-mismatch",
    )
    .await;
    let env = recv_env(&mut ws).await;
    let req = match env.payload {
        MessageBody::DeviceProbe(r) => r,
        other => panic!("expected preflight DeviceProbe, got {other:?}"),
    };
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            req.device_key,
            &raw800_29x90,
            RawStatusFormat::Brother32b,
            "QL-800",
            Some((ql800.series_code, ql800.model_code)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_mismatch).unwrap().unwrap().status == "failed"
    })
    .await;
    assert_eq!(
        job_confirmed_pages(&srv.state.store.job(&job_mismatch).unwrap().unwrap()),
        Some(0)
    );

    // 4. Restore 62 mm roll, then verify post-write Uncertain -> needs_review without auto-resend.
    let (rc, _) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p800.id,
        models::ADAPTER_BROTHER_QL,
        &raw800_62,
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    assert_eq!(rc, StatusCode::OK);

    let (job_unc, _) = submit_native_job_with_settings(
        &srv,
        &p800.id,
        &[page.clone(), page],
        1,
        json!({"mode": "standard", "media_code": "62", "cut_mode": "after_job"}),
        "ql800-uncertain",
    )
    .await;
    let d_unc = recv_dispatch_answering_probes(
        &mut ws,
        &raw800_62,
        RawStatusFormat::Brother32b,
        "QL-800",
        Some((ql800.series_code, ql800.model_code)),
    )
    .await;
    send_progress(
        &mut ws,
        &job_unc,
        &d_unc.device_key,
        JobPhase::WritingStarted,
        0,
        1,
        2,
    )
    .await;
    send_result(
        &mut ws,
        &job_unc,
        &d_unc.device_key,
        JobOutcome::Uncertain,
        false,
        1,
        Some(2),
        2,
        Some(ErrorCode::DeviceErrorState),
        Some("打印期间舱盖打开"),
        Some(&ql_status_32b(ql800, 0x0A, 62, 0, 0x10, false)),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_unc).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let unc = srv.state.store.job(&job_unc).unwrap().unwrap();
    assert_eq!(job_confirmed_pages(&unc), Some(1));
    let (rc, rec) = srv
        .admin(Method::GET, format!("/api/jobs/{job_unc}/recovery"), None)
        .await;
    assert_eq!(rc, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert!(rec["candidates"].as_array().unwrap().is_empty());
}
