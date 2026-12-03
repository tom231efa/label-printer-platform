//! Platform-side end-to-end integration test for Brother VC-500W (`brother_vc500w` / `vc-zink`)
//! over agent USB (`04f9:20b0`): auto-registration, `<config.xml>\0<status.xml>` probe, roll width
//! alignment, full-color RGB24 multi-copy dispatch, status-only update preserving cached config,
//! and mid-print `needs_review`.

#[path = "common/agent_harness.rs"]
mod harness;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use label_printer_platform::{model::Printer, models, print_profiles};
use lp_agent_proto::{
    AgentInventory, ErrorCode, ExpectedBrotherVc500wMedia, ExpectedMedia, IdentificationConfidence,
    JobOutcome, JobPhase, JobProgress, JobResult, MessageBody, RawStatusFormat, ReportedDevice,
    TransportKind, TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn vc500w_config_xml(cassette: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><config><model_name>Brother VC-500W</model_name><serial_number>VC987654</serial_number><fw_version_number>1.12</fw_version_number><crossweb_dpi>313</crossweb_dpi><cassette_type>{cassette}</cassette_type><width_inches>1.0</width_inches><mediaModes><mediaMode><mode>vivid</mode><speed>1</speed><lpi>313</lpi></mediaMode><mediaMode><mode>color</mode><speed>2</speed><lpi>313</lpi></mediaMode></mediaModes></config>"#
    )
    .into_bytes()
}

fn vc500w_status_xml(state: &str, stage: &str, err: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><status><print_state>{state}</print_state><print_job_stage>{stage}</print_job_stage><print_job_error>{err}</print_job_error><remain>80.5</remain></status>"#
    )
    .into_bytes()
}

fn vc500w_probe_bytes(cassette: &str) -> Vec<u8> {
    let mut out = vc500w_config_xml(cassette);
    out.push(0x00);
    out.extend_from_slice(&vc500w_status_xml("IDLE", "READY FOR PRINT", "NONE"));
    out
}

async fn submit_native(
    srv: &AgentTestServer,
    printer: &Printer,
    pages: &[String],
    copies: u16,
    settings: Value,
    key: &str,
) -> String {
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer.id,
                "pages_base64": pages,
                "copies": copies,
                "settings": settings,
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
                "name": format!("VC-500W {key}"),
                "pages_base64": pages,
                "copies": copies,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": format!("vc500w-{key}-00000001"),
            })),
        )
        .await;
    assert_eq!(c_code, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn vc500w_usb_autoregister_probe_width_align_multicopy_print_and_uncertain() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "vc500w-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "vc500w-host").await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![ReportedDevice {
                device_key: "04f9-20b0-sn-VC987654".into(),
                transport: TransportKind::Usb,
                online: true,
                vid: Some(0x04F9),
                pid: Some(0x20B0),
                ieee1284_mfg: Some("Brother".into()),
                ieee1284_mdl: Some("VC-500W".into()),
                serial: Some("VC987654".into()),
                port_path: Some("1-3".into()),
                location_warning: None,
                manufacturer: Some("Brother".into()),
                model: Some("VC-500W".into()),
                adapter: Some(models::ADAPTER_BROTHER_VC500W.into()),
                adapter_id: None,
                protocol_family: Some("vc-zink".into()),
                editor_lite: false,
                identification_confidence: IdentificationConfidence::Confirmed,
                wifi_direct: None,
            }],
        }),
    )
    .await;

    // Initial probe reports 25 mm cassette ("1") -> aligns width from default 50 mm to 25 mm.
    let probe_25 = vc500w_probe_bytes("1");
    let env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(req) = env.payload else {
        panic!("expected DeviceProbe, got {:?}", env.payload);
    };
    assert_eq!(req.transport, TransportKind::Usb);
    assert_eq!(req.adapter.as_deref(), Some(models::ADAPTER_BROTHER_VC500W));
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            req.device_key,
            &probe_25,
            RawStatusFormat::BrotherVc500wXml,
            "VC-500W",
            None,
        ),
    )
    .await;

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 1 && list[0].status == "ready"
    })
    .await;

    let printer = srv.state.store.printers().unwrap().pop().unwrap();
    assert_eq!(printer.config.model, "VC-500W");
    assert_eq!(printer.config.media_width_mm, Some(25));
    assert_eq!(printer.capabilities["source"], "brother_vc500w_agent_usb");
    assert_eq!(
        printer.capabilities["loaded_roll"]["part_number"],
        "CZ-1004"
    );
    assert!(print_profiles::media_signature(&printer).unwrap().is_some());

    // 2-copy full-color native print: RGB24 buffer is deduplicated across dispatches.
    let (_, cap) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", printer.id),
            None,
        )
        .await;
    let png = test_png_b64(360, 325);
    let job_id = submit_native(
        &srv,
        &printer,
        std::slice::from_ref(&png),
        2,
        cap["default_settings"].clone(),
        "ok",
    )
    .await;
    let dispatch = recv_dispatch_answering_probes(
        &mut ws,
        &probe_25,
        RawStatusFormat::BrotherVc500wXml,
        "VC-500W",
        None,
    )
    .await;
    assert_eq!(dispatch.transport, TransportKind::Usb);
    assert_eq!(dispatch.total_pages, 2);
    assert_eq!(
        dispatch.expected_media,
        Some(ExpectedMedia::BrotherVc500w(ExpectedBrotherVc500wMedia {
            cassette_type: "1".into()
        }))
    );
    let TransportPlan::BrotherVc500wUsb(ref plan) = dispatch.transport_plan else {
        panic!(
            "expected BrotherVc500wUsb, got {:?}",
            dispatch.transport_plan
        );
    };
    assert_eq!(plan.dispatches.len(), 2);
    assert_eq!(plan.dispatches[0].raw_rgb, plan.dispatches[1].raw_rgb);

    // Post-job status-only XML preserves cached `/config.xml`.
    let done_status_xml = vc500w_status_xml("IDLE", "SUCCESS", "NONE");
    send_env(
        &mut ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: dispatch.job_id.clone(),
            device_key: dispatch.device_key.clone(),
            phase: JobPhase::WritingStarted,
            confirmed_pages: 0,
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
            job_id: dispatch.job_id,
            device_key: dispatch.device_key,
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 2,
            transmitted_pages: Some(2),
            total_pages: 2,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&done_status_xml)),
        }),
    )
    .await;

    wait_until(|| async { srv.state.store.job(&job_id).unwrap().unwrap().status == "completed" })
        .await;
    let updated = srv.state.store.printer(&printer.id).unwrap().unwrap();
    assert_eq!(updated.status, "ready");
    assert_eq!(
        updated.capabilities["loaded_roll"]["part_number"],
        "CZ-1004"
    );
    assert_eq!(updated.capabilities["source"], "brother_vc500w_agent_usb");

    // Mid-print uncertain error -> job transitions to `needs_review` with preserved config.
    let job_err = submit_native(
        &srv,
        &updated,
        &[png],
        1,
        cap["default_settings"].clone(),
        "err",
    )
    .await;
    let d_err = recv_dispatch_answering_probes(
        &mut ws,
        &probe_25,
        RawStatusFormat::BrotherVc500wXml,
        "VC-500W",
        None,
    )
    .await;
    let door_open = vc500w_status_xml("ERROR", "IDLE", "DOOR OPEN");
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: d_err.job_id,
            device_key: d_err.device_key,
            outcome: JobOutcome::Uncertain,
            busy: false,
            confirmed_pages: 0,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: Some(ErrorCode::DeviceErrorState),
            message: Some("舱盖未关".into()),
            final_raw_status_b64: Some(STANDARD.encode(&door_open)),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_err).unwrap().unwrap().status == "needs_review"
    })
    .await;
    let after_err = srv.state.store.printer(&printer.id).unwrap().unwrap();
    assert_eq!(after_err.status, "stopped");
    assert_eq!(
        after_err.capabilities["loaded_roll"]["part_number"],
        "CZ-1004"
    );
}
