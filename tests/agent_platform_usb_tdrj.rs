//! Platform-side local-agent USB integration tests for Brother TD / RJ (`brother_tdrj`):
//! confirmed auto-registration with `media_width_mm = None`, dual-DPI candidate confirmation,
//! hotplug offline/replug, 32-byte status decoding (including `media_type == 0x00` and
//! `country_code == 0x32`), multi-page printing with `job_trailer` (`None` on `td-g-2000`,
//! `1B 69 61 FF` on `td-g-modern` and `rj-g`), pre-start failure, and post-write `needs_review`.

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
use label_printer_platform::{models, protocol::brother_tdrj};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, DeviceEventKind, ErrorCode, ExpectedMedia,
    IdentificationConfidence, JobOutcome, JobPhase, MessageBody, RawStatusFormat, TransportKind,
    TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn tdrj_status_32b(
    spec: &brother_tdrj::TdRjModel,
    country_code: u8,
    battery_raw: u8,
    media_type: u8,
    width_mm: u8,
    length_mm: u8,
    error_2: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = spec.series_code;
    f[4] = spec.model_code;
    f[5] = country_code;
    f[6] = battery_raw;
    f[9] = error_2;
    f[10] = width_mm;
    f[11] = media_type;
    f[17] = length_mm;
    f
}

#[tokio::test]
async fn tdrj_usb_lifecycle_candidate_probe_print_trailer_and_uncertain() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "tdrj-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "tdrj-host").await;

    let td2020 = brother_tdrj::find_model("TD-2020").unwrap();
    let rj4230 = brother_tdrj::find_model("RJ-4230B").unwrap();
    let td2350 = brother_tdrj::find_model("TD-2350D (300 dpi)").unwrap();

    // TD/RJ has no roll sensor: `media_type == 0x00` after power-on stays ready.
    // `RJ-4230B` (RjModern) and `TD-2350D` (Td23xxByte6) report `0x30` for AC + full battery.
    let raw_td2020 = tdrj_status_32b(td2020, 0x30, 0x00, 0x00, 0, 0, 0);
    let raw_rj4230 = tdrj_status_32b(rj4230, 0x30, 0x30, 0x00, 0, 0, 0);
    // `td-g-modern` accepts `country_code == 0x32`.
    let raw_td2350 = tdrj_status_32b(td2350, 0x32, 0x30, 0x00, 0, 0, 0);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(
                    "04f9-205d-sn-TD2020",
                    Some(0x205D),
                    Some(models::ADAPTER_BROTHER_TDRJ),
                    Some("TD-2020"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                usb_device(
                    "04f9-20c1-sn-RJ4230",
                    None,
                    Some(models::ADAPTER_BROTHER_TDRJ),
                    Some("RJ-4230B"),
                    IdentificationConfidence::Confirmed,
                    false,
                ),
                // Ambiguous dual-DPI candidate: must stay unregistered until manual confirmation.
                usb_device(
                    "04f9-20f0-sn-TD2350",
                    None,
                    Some(models::ADAPTER_BROTHER_TDRJ),
                    None,
                    IdentificationConfidence::Candidate,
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
            other => panic!("expected TD/RJ initial probe, got {other:?}"),
        };
        if req.device_key == "04f9-205d-sn-TD2020" {
            send_env(
                &mut ws,
                env.req_id,
                ok_probe_result(
                    req.device_key,
                    &raw_td2020,
                    RawStatusFormat::Brother32b,
                    "TD-2020",
                    Some((td2020.series_code, td2020.model_code)),
                ),
            )
            .await;
        } else {
            send_env(
                &mut ws,
                env.req_id,
                ok_probe_result(
                    req.device_key,
                    &raw_rj4230,
                    RawStatusFormat::Brother32b,
                    "RJ-4230B",
                    Some((rj4230.series_code, rj4230.model_code)),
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
    let p_td2020 = printers
        .iter()
        .find(|p| p.config.model == "TD-2020")
        .unwrap();
    let p_rj4230 = printers
        .iter()
        .find(|p| p.config.model == "RJ-4230B")
        .unwrap();
    assert_eq!(p_td2020.config.media_width_mm, None);
    assert_eq!(p_rj4230.config.media_width_mm, None);
    assert_eq!(p_td2020.capabilities["source"], "brother_tdrj_agent_usb");
    assert_eq!(p_td2020.capabilities["native_print_allowed"], true);

    // Rename TD-2020, unplug -> offline, replug -> ready keeping custom name.
    let mut renamed = p_td2020.config.clone();
    renamed.name = "仓管 TD-2020".into();
    let (uc, _) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}", p_td2020.id),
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
            device_key: "04f9-205d-sn-TD2020".into(),
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&p_td2020.id)
            .unwrap()
            .unwrap()
            .status
            == "offline"
    })
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            transport: TransportKind::Usb,
            device_key: "04f9-205d-sn-TD2020".into(),
            device: Some(usb_device(
                "04f9-205d-sn-TD2020",
                Some(0x205D),
                Some(models::ADAPTER_BROTHER_TDRJ),
                Some("TD-2020"),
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
            "04f9-205d-sn-TD2020",
            &raw_td2020,
            RawStatusFormat::Brother32b,
            "TD-2020",
            Some((td2020.series_code, td2020.model_code)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&p_td2020.id)
            .unwrap()
            .unwrap()
            .status
            == "ready"
    })
    .await;
    assert_eq!(
        srv.state
            .store
            .printer(&p_td2020.id)
            .unwrap()
            .unwrap()
            .config
            .name,
        "仓管 TD-2020"
    );

    // Dual-DPI TD-2350D stays pending until manually confirmed as 300 dpi.
    let (_, agents) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(agents["items"][0]["pending_device_count"], 1);
    let reg_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/devices/register", enrolled.agent_id),
        Some(json!({
            "device_key": "04f9-20f0-sn-TD2350",
            "adapter": "brother_tdrj",
            "model": "TD-2350D (300 dpi)"
        })),
    );
    let reg_ws = async {
        let env = recv_env(&mut ws).await;
        let req = match env.payload {
            MessageBody::DeviceProbe(r) => r,
            other => panic!("expected probe on TD-2350D confirm, got {other:?}"),
        };
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &raw_td2350,
                RawStatusFormat::Brother32b,
                "TD-2350D (300 dpi)",
                Some((td2350.series_code, td2350.model_code)),
            ),
        )
        .await;
    };
    let ((rc, rbody), ()) = tokio::join!(reg_http, reg_ws);
    assert_eq!(rc, StatusCode::CREATED, "{rbody}");
    assert_eq!(rbody["status"], "ready");
    assert!(rbody["media_width_mm"].is_null());
    let p_td2350_id = rbody["id"].as_str().unwrap().to_owned();

    // Cover-open status -> stopped, then restore ready.
    let (sc, body) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_td2350_id,
        models::ADAPTER_BROTHER_TDRJ,
        &tdrj_status_32b(td2350, 0x32, 0x30, 0x00, 0, 0, 0x10),
        RawStatusFormat::Brother32b,
        "TD-2350D (300 dpi)",
        Some((td2350.series_code, td2350.model_code)),
    )
    .await;
    assert_eq!(sc, StatusCode::OK);
    assert_eq!(body["status"], "stopped");
    let (sc, _) = probe_usb_via_api(
        &srv,
        &mut ws,
        &p_td2350_id,
        models::ADAPTER_BROTHER_TDRJ,
        &raw_td2350,
        RawStatusFormat::Brother32b,
        "TD-2350D (300 dpi)",
        Some((td2350.series_code, td2350.model_code)),
    )
    .await;
    assert_eq!(sc, StatusCode::OK);

    // BT Classic rejected on USB-only TD-2020, print pool disabled.
    let (bt_c, _) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/devices/register", enrolled.agent_id),
            Some(json!({
                "device_key": "020000002020",
                "transport": "bt_classic",
                "adapter": "brother_tdrj",
                "model": "TD-2020"
            })),
        )
        .await;
    assert_eq!(bt_c, StatusCode::BAD_REQUEST);
    let (_, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    let td_view = plist
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == p_td2020.id)
        .unwrap();
    assert_eq!(td_view["pool_ready"], false);
    assert_eq!(td_view["pool_reason"], "不支持打印池");

    // 1. TD-2020 (td-g-2000): 2-page print -> job_trailer is None, completes with 2 pages.
    let (_, cap2020) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p_td2020.id),
            None,
        )
        .await;
    let pins2020 = cap2020["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let img2020 = test_png_b64(250, pins2020);
    let (job_td2020, _) = submit_native_job_with_settings(
        &srv,
        &p_td2020.id,
        &[img2020.clone(), img2020],
        1,
        cap2020["default_settings"].clone(),
        "td2020-ok",
    )
    .await;
    let d_td2020 = recv_dispatch_answering_probes(
        &mut ws,
        &raw_td2020,
        RawStatusFormat::Brother32b,
        "TD-2020",
        Some((td2020.series_code, td2020.model_code)),
    )
    .await;
    assert_eq!(d_td2020.total_pages, 2);
    match &d_td2020.expected_media {
        Some(ExpectedMedia::BrotherTdRj(m)) => {
            assert_eq!(m.series_code, td2020.series_code);
            assert_eq!(m.model_code, td2020.model_code);
        }
        other => panic!("expected BrotherTdRj ExpectedMedia, got {other:?}"),
    }
    match &d_td2020.transport_plan {
        TransportPlan::BrotherTdRjUsb(plan) => {
            assert_eq!(plan.pages.len(), 2);
            assert!(
                plan.job_trailer.is_none(),
                "td-g-2000 must not emit job_trailer"
            );
            assert_eq!(plan.restore_mode_byte, None);
            assert!(!plan.send_auto_status_enable);
        }
        other => panic!("expected BrotherTdRjUsb plan, got {other:?}"),
    }
    let _ = download_and_verify_payload(&srv, &enrolled.agent_token, &d_td2020).await;
    send_result(
        &mut ws,
        &job_td2020,
        &d_td2020.device_key,
        JobOutcome::Completed,
        false,
        2,
        Some(2),
        2,
        None,
        None,
        Some(&raw_td2020),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_td2020).unwrap().unwrap().status == "completed"
    })
    .await;

    // 2. RJ-4230B (rj-g): 2-page print -> job_trailer is Some(`1B 69 61 FF`), completes cleanly.
    let (_, cap4230) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p_rj4230.id),
            None,
        )
        .await;
    let pins4230 = cap4230["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let img4230 = test_png_b64(250, pins4230);
    let (job_rj, _) = submit_native_job_with_settings(
        &srv,
        &p_rj4230.id,
        &[img4230.clone(), img4230],
        1,
        cap4230["default_settings"].clone(),
        "rj4230-ok",
    )
    .await;
    let d_rj = recv_dispatch_answering_probes(
        &mut ws,
        &raw_rj4230,
        RawStatusFormat::Brother32b,
        "RJ-4230B",
        Some((rj4230.series_code, rj4230.model_code)),
    )
    .await;
    let rj_bytes = download_and_verify_payload(&srv, &enrolled.agent_token, &d_rj).await;
    match &d_rj.transport_plan {
        TransportPlan::BrotherTdRjUsb(plan) => {
            let tr = plan
                .job_trailer
                .expect("rj-g must emit post-job mode restore trailer");
            assert_eq!(
                &rj_bytes[tr.offset..tr.offset + tr.len],
                &[0x1B, 0x69, 0x61, 0xFF]
            );
            assert_eq!(plan.restore_mode_byte, None);
        }
        other => panic!("expected BrotherTdRjUsb plan, got {other:?}"),
    }
    send_result(
        &mut ws,
        &job_rj,
        &d_rj.device_key,
        JobOutcome::Completed,
        false,
        2,
        Some(2),
        2,
        None,
        None,
        Some(&raw_rj4230),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_rj).unwrap().unwrap().status == "completed" })
        .await;

    // 3. TD-2350D (td-g-modern): pre-start ModelMismatch fails; post-write Uncertain -> needs_review.
    let (_, cap2350) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{p_td2350_id}/print-capabilities"),
            None,
        )
        .await;
    let pins2350 = cap2350["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let img2350 = test_png_b64(350, pins2350);

    let (job_fail, _) = submit_native_job_with_settings(
        &srv,
        &p_td2350_id,
        std::slice::from_ref(&img2350),
        1,
        cap2350["default_settings"].clone(),
        "td2350-prestart-fail",
    )
    .await;
    let d_fail = recv_dispatch_answering_probes(
        &mut ws,
        &raw_td2350,
        RawStatusFormat::Brother32b,
        "TD-2350D (300 dpi)",
        Some((td2350.series_code, td2350.model_code)),
    )
    .await;
    send_result(
        &mut ws,
        &job_fail,
        &d_fail.device_key,
        JobOutcome::PreStartFailed,
        false,
        0,
        Some(0),
        1,
        Some(ErrorCode::ModelMismatch),
        Some("设备型号与所选机型不符"),
        None,
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_fail).unwrap().unwrap().status == "failed" })
        .await;

    let (job_unc, _) = submit_native_job_with_settings(
        &srv,
        &p_td2350_id,
        &[img2350.clone(), img2350],
        1,
        cap2350["default_settings"].clone(),
        "td2350-uncertain",
    )
    .await;
    let d_unc = recv_dispatch_answering_probes(
        &mut ws,
        &raw_td2350,
        RawStatusFormat::Brother32b,
        "TD-2350D (300 dpi)",
        Some((td2350.series_code, td2350.model_code)),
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
        Some(&tdrj_status_32b(td2350, 0x32, 0x30, 0x00, 0, 0, 0x10)),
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
