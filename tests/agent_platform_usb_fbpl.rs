//! Platform-side local-agent USB integration tests for Brother FBPL (`brother_fbpl`):
//! confirmed auto-registration, automatic platform-initiated probe & confirmation for FBPL
//! candidates (`adapter: "brother_fbpl"`), manual fallback confirmation, hotplug offline/replug,
//! 8-byte `<ESC>!S` status decoding, batch-copy printing (`PRINT 1,N`), pre-start failure,
//! post-write `Uncertain` & disconnect entering `needs_review`, and print-pool exclusion.

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use helpers::{
    download_and_verify_payload, job_confirmed_pages, probe_usb_via_api, send_progress,
    send_result, submit_native_job_with_settings, usb_device,
};
use label_printer_platform::models;
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, DeviceEventKind, DeviceProbeResult, ErrorCode,
    IdentificationConfidence, JobOutcome, JobPhase, MessageBody, RawStatusFormat, TransportKind,
    TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn fbpl_status_8b(msg: u8, warn: u8, err1: u8, err2: u8) -> Vec<u8> {
    vec![
        0x02,
        msg,
        0x40 | warn,
        0x40 | err1,
        0x40 | err2,
        0x03,
        0x0D,
        0x0A,
    ]
}

#[tokio::test]
async fn fbpl_usb_auto_probe_candidate_confirmed_lifecycle_and_status_decode() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "fbpl-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "fbpl-host").await;

    let raw_ready = fbpl_status_8b(0x40, 0, 0, 0);
    let raw_warn = fbpl_status_8b(0x40, 0x02, 0, 0);
    let raw_head_open = fbpl_status_8b(0x40, 0, 0, 0x20);

    // 1) Confirmed USB-only RJ-2035B -> auto-registered immediately.
    // 2) Candidate FBPL device -> platform automatically sends DeviceProbe(adapter="brother_fbpl")
    //    and auto-registers TD-4650TNWB without operator action.
    // 3) Candidate FBPL device whose probe fails (cover open) -> stays candidate until manual confirm.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(
                    "04f9-209e-sn-RJ2035",
                    Some(0x209E),
                    Some(models::ADAPTER_BROTHER_FBPL),
                    Some("RJ-2035B"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                usb_device(
                    "04f9-209e-sn-FBPLAUTO",
                    Some(0x209E),
                    Some(models::ADAPTER_BROTHER_FBPL),
                    None,
                    IdentificationConfidence::Candidate,
                    false,
                ),
                usb_device(
                    "04f9-209e-sn-FBPLFALL",
                    Some(0x209E),
                    Some(models::ADAPTER_BROTHER_FBPL),
                    None,
                    IdentificationConfidence::Candidate,
                    false,
                ),
            ],
        }),
    )
    .await;

    for _ in 0..3 {
        let env = recv_env(&mut ws).await;
        let req = match env.payload {
            MessageBody::DeviceProbe(r) => r,
            other => panic!("expected DeviceProbe for FBPL inventory, got {other:?}"),
        };
        assert_eq!(req.adapter.as_deref(), Some(models::ADAPTER_BROTHER_FBPL));
        match req.device_key.as_str() {
            "04f9-209e-sn-RJ2035" => {
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &raw_ready,
                        RawStatusFormat::BrotherFbpl8b,
                        "RJ-2035B",
                        None,
                    ),
                )
                .await;
            }
            "04f9-209e-sn-FBPLAUTO" => {
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &raw_ready,
                        RawStatusFormat::BrotherFbpl8b,
                        "TD-4650TNWB",
                        None,
                    ),
                )
                .await;
            }
            "04f9-209e-sn-FBPLFALL" => {
                send_env(
                    &mut ws,
                    env.req_id,
                    MessageBody::DeviceProbeResult(DeviceProbeResult {
                        device_key: req.device_key,
                        ok: false,
                        error_code: Some(ErrorCode::DeviceErrorState),
                        error_message: Some("打印头舱盖未关".into()),
                        raw_status_b64: Some(STANDARD.encode(&raw_head_open)),
                        status_format: Some(RawStatusFormat::BrotherFbpl8b),
                        model_hint: None,
                        series_code: None,
                        model_code: None,
                        editor_lite: false,
                        observed_at: label_printer_platform::model::now(),
                        raw_media_chip_b64: None,
                    }),
                )
                .await;
            }
            other => panic!("unexpected probe key {other}"),
        }
    }

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let p_rj = printers
        .iter()
        .find(|p| p.config.model == "RJ-2035B")
        .unwrap();
    let p_auto = printers
        .iter()
        .find(|p| p.config.model == "TD-4650TNWB")
        .unwrap();
    assert_eq!(p_rj.config.media_width_mm, None);
    assert_eq!(p_auto.config.media_width_mm, None);
    assert_eq!(p_rj.capabilities["source"], "agent_usb");
    assert_eq!(p_auto.capabilities["source"], "agent_usb");
    assert_eq!(p_auto.capabilities["matched_model"], "TD-4650TNWB");

    // Failed FBPL candidate stays pending and can still be manually confirmed.
    let (ac, agents) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(ac, StatusCode::OK);
    assert_eq!(agents["items"][0]["pending_device_count"], 1);

    let reg_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/devices/register", enrolled.agent_id),
        Some(json!({
            "device_key": "04f9-209e-sn-FBPLFALL",
            "adapter": "brother_fbpl",
            "model": "RJ-3035B"
        })),
    );
    let reg_ws = async {
        let env = recv_env(&mut ws).await;
        let req = match env.payload {
            MessageBody::DeviceProbe(r) => r,
            other => panic!("expected probe on FBPL manual register, got {other:?}"),
        };
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &raw_ready,
                RawStatusFormat::BrotherFbpl8b,
                "RJ-3035B",
                None,
            ),
        )
        .await;
    };
    let ((rc, rbody), ()) = tokio::join!(reg_http, reg_ws);
    assert_eq!(rc, StatusCode::CREATED, "{rbody}");
    assert_eq!(rbody["model"], "RJ-3035B");
    assert!(rbody["media_width_mm"].is_null());
    assert_eq!(rbody["status"], "ready");

    // Rename RJ-2035B, unplug -> offline, replug -> ready keeping custom name.
    let mut renamed = p_rj.config.clone();
    renamed.name = "便携热敏 RJ-2035B".into();
    let (uc, _) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}", p_rj.id),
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
            device_key: "04f9-209e-sn-RJ2035".into(),
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state.store.printer(&p_rj.id).unwrap().unwrap().status == "offline"
    })
    .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            transport: TransportKind::Usb,
            device_key: "04f9-209e-sn-RJ2035".into(),
            device: Some(usb_device(
                "04f9-209e-sn-RJ2035",
                Some(0x209E),
                Some(models::ADAPTER_BROTHER_FBPL),
                Some("RJ-2035B"),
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
            "04f9-209e-sn-RJ2035",
            &raw_ready,
            RawStatusFormat::BrotherFbpl8b,
            "RJ-2035B",
            None,
        ),
    )
    .await;
    wait_until(|| async { srv.state.store.printer(&p_rj.id).unwrap().unwrap().status == "ready" })
        .await;
    assert_eq!(
        srv.state
            .store
            .printer(&p_rj.id)
            .unwrap()
            .unwrap()
            .config
            .name,
        "便携热敏 RJ-2035B"
    );

    // Status decoding: warning (ribbon low -> ready + warn), head open -> stopped,
    // model mismatch -> stopped, wrong status_format -> 502.
    let (sc, body) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_auto.id,
        models::ADAPTER_BROTHER_FBPL,
        &raw_warn,
        RawStatusFormat::BrotherFbpl8b,
        "TD-4650TNWB",
        None,
    )
    .await;
    assert_eq!(sc, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["capabilities"]["device_state"]["severity"], "warn");

    let (sc, body) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_auto.id,
        models::ADAPTER_BROTHER_FBPL,
        &raw_head_open,
        RawStatusFormat::BrotherFbpl8b,
        "TD-4650TNWB",
        None,
    )
    .await;
    assert_eq!(sc, StatusCode::OK);
    assert_eq!(body["status"], "stopped");
    assert_eq!(body["capabilities"]["native_print_allowed"], false);

    let (sc, body) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_auto.id,
        models::ADAPTER_BROTHER_FBPL,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "TJ-4420TN",
        None,
    )
    .await;
    assert_eq!(sc, StatusCode::OK);
    assert_eq!(body["status"], "stopped");
    assert_eq!(
        body["capabilities"]["device_state"]["issues"][0]["code"],
        "model_mismatch"
    );

    let (sc, bad_fmt) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_auto.id,
        models::ADAPTER_BROTHER_FBPL,
        &raw_ready,
        RawStatusFormat::Brother32b,
        "TD-4650TNWB",
        None,
    )
    .await;
    assert_eq!(sc, StatusCode::OK, "{bad_fmt}");
    assert_eq!(bad_fmt["status"], "offline");
    assert!(
        bad_fmt["last_error"]
            .as_str()
            .unwrap_or("")
            .contains("格式不匹配")
    );

    // BT Classic rejected on USB-only FBPL model, print pool disabled, unsupported Epson ops rejected.
    let (bt_c, _) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/devices/register", enrolled.agent_id),
            Some(json!({
                "device_key": "020000004420",
                "transport": "bt_classic",
                "adapter": "brother_fbpl",
                "model": "TD-4420TN"
            })),
        )
        .await;
    assert_eq!(bt_c, StatusCode::BAD_REQUEST);

    let (_, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    let rj_view = plist
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == p_rj.id)
        .unwrap();
    assert_eq!(rj_view["pool_ready"], false);
    assert_eq!(rj_view["pool_reason"], "不支持打印池");

    let (feed_c, _) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{}/tape-feed", p_rj.id),
            Some(json!({"cut": false})),
        )
        .await;
    assert_eq!(feed_c, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn fbpl_usb_print_batch_copies_prestart_disconnect_and_uncertain() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "fbpl-print-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "fbpl-print-host")
        .await;

    let raw_ready = fbpl_status_8b(0x40, 0, 0, 0);
    let raw_ribbon_empty = fbpl_status_8b(0x40, 0, 0, 0x04);
    let raw_head_open = fbpl_status_8b(0x40, 0, 0, 0x20);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(
                    "04f9-209e-sn-RJP1",
                    Some(0x209E),
                    Some(models::ADAPTER_BROTHER_FBPL),
                    Some("RJ-2035B"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                usb_device(
                    "04f9-209e-sn-TDP2",
                    Some(0x209E),
                    Some(models::ADAPTER_BROTHER_FBPL),
                    Some("TD-4650TNWB"),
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
            other => panic!("expected initial FBPL probe, got {other:?}"),
        };
        let hint = if req.device_key == "04f9-209e-sn-RJP1" {
            "RJ-2035B"
        } else {
            "TD-4650TNWB"
        };
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &raw_ready,
                RawStatusFormat::BrotherFbpl8b,
                hint,
                None,
            ),
        )
        .await;
    }
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let p_rj = printers
        .iter()
        .find(|p| p.config.model == "RJ-2035B")
        .unwrap();
    let p_td = printers
        .iter()
        .find(|p| p.config.model == "TD-4650TNWB")
        .unwrap();

    // 1. Batch-copy (copies = 3) FBPL USB print on RJ-2035B (2-inch 203 dpi, 8 dots/mm -> 40x30 mm = 320x240 px).
    let page = test_png_b64(320, 240);
    let rj_settings = json!({
        "mode": "standard",
        "label_width_mm": 40.0,
        "label_length_mm": 30.0,
        "media_sense": "continuous",
        "thermal_mode": "direct_thermal",
        "post_print": "tear_off",
        "cut_mode": "none",
        "rotate_180": false
    });
    let (job_ok, _) = submit_native_job_with_settings(
        &srv,
        &p_rj.id,
        std::slice::from_ref(&page),
        3,
        rj_settings.clone(),
        "fbpl-batch-ok",
    )
    .await;
    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "RJ-2035B",
        None,
    )
    .await;
    assert_eq!(dispatch.job_id, job_ok);
    assert_eq!(dispatch.total_pages, 3);
    assert!(
        dispatch.expected_media.is_none(),
        "FBPL must leave expected_media = None"
    );
    match &dispatch.transport_plan {
        TransportPlan::BrotherFbplUsb(plan) => {
            assert_eq!(plan.data, None);
            assert_eq!(plan.chunk_size, 10_000);
            assert!(plan.verify_model_on_precheck);
        }
        other => panic!("expected BrotherFbplUsb plan, got {other:?}"),
    }
    let payload = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
    let text = String::from_utf8_lossy(&payload);
    assert!(text.contains("SIZE "));
    assert!(text.contains("BITMAP "));
    assert!(text.contains("PRINT 1,3\r\n"));

    send_progress(
        &mut ws,
        &job_ok,
        &dispatch.device_key,
        JobPhase::WritingStarted,
        0,
        3,
        3,
    )
    .await;
    send_progress(
        &mut ws,
        &job_ok,
        &dispatch.device_key,
        JobPhase::WaitingHardware,
        0,
        3,
        3,
    )
    .await;
    send_result(
        &mut ws,
        &job_ok,
        &dispatch.device_key,
        JobOutcome::Completed,
        false,
        3,
        Some(3),
        3,
        None,
        None,
        Some(&raw_ready),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_ok).unwrap().unwrap().status == "completed" })
        .await;
    assert_eq!(
        job_confirmed_pages(&srv.state.store.job(&job_ok).unwrap().unwrap()),
        Some(3)
    );
    let rj_after = srv.state.store.printer(&p_rj.id).unwrap().unwrap();
    assert_eq!(rj_after.capabilities["matched_model"], "RJ-2035B");

    // 2. Thermal-transfer ribbon-empty fails at preflight on TD-4650TNWB before JobDispatch.
    let td_settings = json!({
        "mode": "standard",
        "label_width_mm": 40.0,
        "label_length_mm": 30.0,
        "media_sense": "gap",
        "gap_mm": 2.5,
        "thermal_mode": "thermal_transfer",
        "post_print": "tear_off",
        "cut_mode": "none",
        "rotate_180": false
    });
    let (job_ribbon, _) = submit_native_job_with_settings(
        &srv,
        &p_td.id,
        std::slice::from_ref(&page),
        1,
        td_settings,
        "fbpl-ribbon-empty",
    )
    .await;
    let env = recv_env(&mut ws).await;
    let req = match env.payload {
        MessageBody::DeviceProbe(r) => r,
        other => panic!("expected preflight probe for TD-4650TNWB, got {other:?}"),
    };
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            req.device_key,
            &raw_ribbon_empty,
            RawStatusFormat::BrotherFbpl8b,
            "TD-4650TNWB",
            None,
        ),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_ribbon).unwrap().unwrap().status == "failed" })
        .await;

    // 3. Agent PreStartFailed -> failed with confirmed_pages = 0.
    let (job_prestart, _) = submit_native_job_with_settings(
        &srv,
        &p_rj.id,
        std::slice::from_ref(&page),
        2,
        rj_settings.clone(),
        "fbpl-prestart",
    )
    .await;
    let d_pre = recv_dispatch_answering_probes(
        &mut ws,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "RJ-2035B",
        None,
    )
    .await;
    send_result(
        &mut ws,
        &job_prestart,
        &d_pre.device_key,
        JobOutcome::PreStartFailed,
        false,
        0,
        Some(0),
        2,
        Some(ErrorCode::DeviceErrorState),
        Some("打印头舱盖未关"),
        Some(&raw_head_open),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_prestart).unwrap().unwrap().status == "failed"
    })
    .await;
    assert_eq!(
        job_confirmed_pages(&srv.state.store.job(&job_prestart).unwrap().unwrap()),
        Some(0)
    );

    // 4. Restore ready status, then verify post-write Uncertain -> needs_review (no resend).
    let (sc, _) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_rj.id,
        models::ADAPTER_BROTHER_FBPL,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "RJ-2035B",
        None,
    )
    .await;
    assert_eq!(sc, StatusCode::OK);

    let (job_unc, _) = submit_native_job_with_settings(
        &srv,
        &p_rj.id,
        std::slice::from_ref(&page),
        3,
        rj_settings.clone(),
        "fbpl-uncertain",
    )
    .await;
    let d_unc = recv_dispatch_answering_probes(
        &mut ws,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "RJ-2035B",
        None,
    )
    .await;
    send_progress(
        &mut ws,
        &job_unc,
        &d_unc.device_key,
        JobPhase::WritingStarted,
        0,
        3,
        3,
    )
    .await;
    send_result(
        &mut ws,
        &job_unc,
        &d_unc.device_key,
        JobOutcome::Uncertain,
        false,
        0,
        Some(3),
        3,
        Some(ErrorCode::DeviceErrorState),
        Some("打印中打印头打开"),
        Some(&raw_head_open),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_unc).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let unc = srv.state.store.job(&job_unc).unwrap().unwrap();
    assert_eq!(job_confirmed_pages(&unc), Some(0));
    let (rc, rec) = srv
        .admin(Method::GET, format!("/api/jobs/{job_unc}/recovery"), None)
        .await;
    assert_eq!(rc, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert!(rec["candidates"].as_array().unwrap().is_empty());

    // 5. Post-dispatch WebSocket disconnect on TD-4650TNWB -> needs_review without auto-resend.
    let (sc, _) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_td.id,
        models::ADAPTER_BROTHER_FBPL,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "TD-4650TNWB",
        None,
    )
    .await;
    assert_eq!(sc, StatusCode::OK);
    let td_disc_settings = json!({
        "mode": "standard",
        "label_width_mm": 40.0,
        "label_length_mm": 30.0,
        "media_sense": "continuous",
        "thermal_mode": "direct_thermal",
        "post_print": "tear_off",
        "cut_mode": "none",
        "rotate_180": false
    });
    let (job_disc, _) =
        submit_native_job_with_settings(&srv, &p_td.id, &[page], 1, td_disc_settings, "fbpl-disc")
            .await;
    let _d_disc = recv_dispatch_answering_probes(
        &mut ws,
        &raw_ready,
        RawStatusFormat::BrotherFbpl8b,
        "TD-4650TNWB",
        None,
    )
    .await;
    drop(ws);
    wait_until(|| async {
        srv.state.store.job(&job_disc).unwrap().unwrap().status == "needs_review"
    })
    .await;
}
