//! Platform-side agent integration test for Brother PT dual-bay PVC tube printing (`PT-E850TKW`).

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/usb_family_helpers.rs"]
mod helpers;

use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use helpers::{
    download_and_verify_payload, probe_usb_via_api, send_progress, send_result,
    submit_native_job_with_settings, usb_device,
};
use label_printer_platform::models;
use lp_agent_proto::{
    AgentInventory, ExpectedMedia, IdentificationConfidence, JobOutcome, JobPhase, MessageBody,
    RawStatusFormat, TransportPlan, parse_brother_status,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn e850_empty_tape_ready_tube_frame() -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x6D, 0x30]);
    f[6] = 0x04;
    f[10] = 0x00; // tape bay empty
    f[11] = 0x00; // media_type = no media in tape slot
    f[24] = 0x70;
    f[25] = 0x08;
    f[26] = 0x08;
    f[27] = 0x01; // PVC tube inserted
    f[28] = 0x01; // tube ribbon inserted
    f[29] = 0x00; // tube ribbon healthy
    f
}

#[tokio::test]
async fn dual_bay_e850tkw_pvc_tube_dispatches_and_completes_through_agent_with_empty_tape_slot() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "pvc-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "pvc-host").await;

    let key = "04f9-2083-sn-E850PVC";
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                key,
                Some(0x2083),
                Some(models::ADAPTER_BROTHER_RASTER),
                Some("PT-E850TKW"),
                IdentificationConfidence::Confirmed,
                false,
            )],
        }),
    )
    .await;

    let raw = e850_empty_tape_ready_tube_frame();
    // Answer initial auto-probe after auto-registration.
    let env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(req) = env.payload else {
        panic!("expected initial DeviceProbe, got {:?}", env.payload);
    };
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            req.device_key,
            &raw,
            RawStatusFormat::Brother32b,
            "PT-E850TKW",
            Some((0x30, 0x6D)),
        ),
    )
    .await;

    wait_until(|| async {
        srv.state
            .store
            .printers()
            .unwrap()
            .iter()
            .any(|p| p.config.model == "PT-E850TKW" && p.status == "ready")
    })
    .await;
    let printer = srv.state.store.printers().unwrap().remove(0);

    // Configure printer for 3.5 mm PVC tube (code 35) and re-probe: width must stay 35, status ready.
    let (uc, ubody) = srv
        .admin(
            Method::PUT,
            format!("/api/printers/{}", printer.id),
            Some(json!({
                "name": printer.config.name,
                "manufacturer": printer.config.manufacturer,
                "model": "PT-E850TKW",
                "location": "",
                "adapter": models::ADAPTER_BROTHER_RASTER,
                "endpoint": printer.config.endpoint,
                "media_width_mm": 35,
                "enabled": true,
            })),
        )
        .await;
    assert_eq!(uc, StatusCode::OK, "{ubody}");

    let (pc, pbody) = probe_usb_via_api(
        &srv,
        &mut ws,
        &printer.id,
        models::ADAPTER_BROTHER_RASTER,
        &raw,
        RawStatusFormat::Brother32b,
        "PT-E850TKW",
        Some((0x30, 0x6D)),
    )
    .await;
    assert_eq!(pc, StatusCode::OK, "{pbody}");
    assert_eq!(pbody["status"], "ready");
    assert_eq!(
        srv.state
            .store
            .printer(&printer.id)
            .unwrap()
            .unwrap()
            .config
            .media_width_mm,
        Some(35)
    );

    // Submit a PVC tube native job (3.5 mm tube => 48 printable pins, 86 raster lines).
    let png_b64 = test_png_b64(86, 48);
    let (job_id, _preview) = submit_native_job_with_settings(
        &srv,
        &printer.id,
        &[png_b64],
        1,
        json!({
            "mode": "standard",
            "cut_mode": "none",
            "half_cut": true,
            "margin_mm": 2.0,
            "expected_media_type": 0x12,
        }),
        "agent-pvc-parity",
    )
    .await;

    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &raw,
        RawStatusFormat::Brother32b,
        "PT-E850TKW",
        Some((0x30, 0x6D)),
    )
    .await;
    assert_eq!(dispatch.job_id, job_id);
    let ExpectedMedia::Brother(ref expected) = dispatch.expected_media.clone().unwrap() else {
        panic!("expected Brother expected_media");
    };
    assert_eq!(expected.model_code, 0x6D);
    assert_eq!(expected.media_type, 0x00);
    assert_eq!(expected.media_width_code, 0);

    let payload = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
    let TransportPlan::BrotherUsb(ref plan) = dispatch.transport_plan else {
        panic!("expected BrotherUsb plan");
    };
    let page0 = &payload[plan.pages[0].offset..plan.pages[0].offset + plan.pages[0].len];
    // Verify real platform encoder emitted `200*0 + ESC @ + ESC i a 01 + ESC i z 86 12`.
    assert_eq!(&page0[206..211], &[0x1B, 0x69, 0x7A, 0x86, 0x12]);

    // Verify lp-agent-proto pre-check accepts the live empty-tape-bay / ready-tube-bay frame.
    let parsed = parse_brother_status(&raw).unwrap();
    assert_eq!(parsed.pt_media_precheck_error(true), None);
    assert!(parsed.matches_expected_media(expected));

    send_progress(
        &mut ws,
        &dispatch.job_id,
        &dispatch.device_key,
        JobPhase::PreCheckPassed,
        0,
        0,
        1,
    )
    .await;
    send_progress(
        &mut ws,
        &dispatch.job_id,
        &dispatch.device_key,
        JobPhase::WritingStarted,
        0,
        1,
        1,
    )
    .await;
    send_progress(
        &mut ws,
        &dispatch.job_id,
        &dispatch.device_key,
        JobPhase::PageConfirmed,
        1,
        1,
        1,
    )
    .await;
    send_result(
        &mut ws,
        &dispatch.job_id,
        &dispatch.device_key,
        JobOutcome::Completed,
        false,
        1,
        Some(1),
        1,
        None,
        None,
        Some(&raw),
    )
    .await;

    wait_until(|| async {
        srv.state
            .store
            .job(&job_id)
            .unwrap()
            .is_some_and(|j| j.status == "completed")
    })
    .await;
}
