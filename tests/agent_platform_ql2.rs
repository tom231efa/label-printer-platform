//! Platform-side local-agent integration tests for Brother next-generation QL2 (`brother_ql2` /
//! `ql2-bson`) over USB: auto-registration (including USB-only `QL-2010`/`QL-2110`/`QL-4110` and
//! BT Classic rejection), 32-byte status + 159-byte DC1 media-chip probe decoding, continuous
//! width alignment & die-cut capability locking, complete native printing with automatic Mode 9 /
//! TIFF compression selection, mid-print interruption -> `needs_review`, and device cancel RPC.

#[path = "common/agent_harness.rs"]
mod harness;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, ok_probe_result, recv_dispatch_answering_probes, recv_env, send_env,
    test_png_b64, wait_until,
};
use label_printer_platform::{
    model::{Printer, PrinterInput},
    print_profiles,
    protocol::brother_ql2::{
        self, QL2_INVALIDATE_BYTES, QL2_SERIES_CODE, Ql2MediaChipV1, V1_BINARY_LEN,
    },
};
use lp_agent_proto::{
    AgentInventory, DeviceCancelResult, DeviceProbeResult, ErrorCode, ExpectedMedia,
    IdentificationConfidence, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
    MessageBody, RawStatusFormat, ReportedDevice, TransportKind, TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn ql2_status_32b(
    model_code: u8,
    width_code: u8,
    media_type: u8,
    length_code: u8,
    mode_flags: u8,
    remaining_raw: u8,
    color_mode: u8,
) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = QL2_SERIES_CODE;
    f[4] = model_code;
    f[5] = 0x30;
    f[10] = width_code;
    f[11] = media_type;
    f[15] = mode_flags;
    f[16] = remaining_raw;
    f[17] = length_code;
    f[23] = 0x00;
    f[25] = color_mode;
    f
}

fn sample_ql2_chip_dc1(paper_size_id: u16, name_mm: &str, width_mm: u8, length_mm: u8) -> Vec<u8> {
    let mut bin = [0u8; V1_BINARY_LEN];
    bin[0x00..0x02].copy_from_slice(&paper_size_id.to_le_bytes());
    bin[0x02..0x02 + name_mm.len()].copy_from_slice(name_mm.as_bytes());
    bin[0x46..0x48].copy_from_slice(&30_480_u16.to_le_bytes());
    bin[0x49] = 1; // Standard shape
    bin[0x4C..0x4E].copy_from_slice(&720_u16.to_le_bytes());
    bin[0x55..0x58].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    bin[0x66..0x68].copy_from_slice(&12_i16.to_le_bytes());
    bin[0x6C..0x6E].copy_from_slice(&709_i16.to_le_bytes());
    bin[0x8A] = 1;
    bin[0x8B] = width_mm;
    bin[0x8C] = length_mm;
    let chip = Ql2MediaChipV1::from_bytes(&bin).unwrap();
    brother_ql2::encode_dc1_response(&chip).unwrap().to_vec()
}

fn reported_ql2(
    transport: TransportKind,
    key: &str,
    pid: Option<u16>,
    model: &str,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport,
        online: true,
        vid: pid.map(|_| 0x04F9),
        pid,
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: Some(format!("Brother {model}")),
        serial: Some(format!("SN-{model}")),
        port_path: Some("1-2".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some(model.into()),
        adapter: Some("brother_ql2".into()),
        protocol_family: Some("ql2-bson".into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: None,
        wifi_direct: None,
    }
}

fn ok_ql2_probe_result(
    device_key: impl Into<String>,
    raw_status: &[u8],
    raw_chip_dc1: Option<&[u8]>,
    model_hint: &str,
    model_code: u8,
) -> MessageBody {
    MessageBody::DeviceProbeResult(DeviceProbeResult {
        device_key: device_key.into(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(STANDARD.encode(raw_status)),
        raw_media_chip_b64: raw_chip_dc1.map(|b| STANDARD.encode(b)),
        status_format: Some(RawStatusFormat::Brother32b),
        model_hint: Some(model_hint.into()),
        series_code: Some(QL2_SERIES_CODE),
        model_code: Some(model_code),
        editor_lite: false,
        observed_at: label_printer_platform::model::now(),
    })
}

async fn submit_ql2_job(
    srv: &AgentTestServer,
    printer: &Printer,
    pages: &[String],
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
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    assert!(
        preview["media_signature"].as_str().is_some(),
        "QL2 USB agent printer must produce a valid media_signature"
    );
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer.id,
                "name": format!("QL2 Agent Job {key}"),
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

async fn download_dispatch_payload(
    srv: &AgentTestServer,
    agent_token: &str,
    dispatch: &JobDispatch,
) -> Vec<u8> {
    let resp = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .header("authorization", format!("Bearer {agent_token}"))
        .header("x-payload-ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.bytes().await.unwrap().to_vec();
    assert_eq!(bytes.len(), dispatch.payload_bytes);
    let actual_sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(actual_sha, dispatch.payload_sha256);
    bytes
}

#[tokio::test]
async fn ql2_usb_autoregister_probe_with_chip_width_align_and_bt_rejection() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql2-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "ql2-host").await;

    // Report 4 USB QL2 printers (3 USB-only + 1 networked) and 1 BT Classic QL-2010 (USB-only, must NOT register).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                reported_ql2(
                    TransportKind::Usb,
                    "04f9-2227-sn-2010",
                    Some(0x2227),
                    "QL-2010",
                ),
                reported_ql2(
                    TransportKind::Usb,
                    "04f9-2228-sn-2110",
                    Some(0x2228),
                    "QL-2110",
                ),
                reported_ql2(
                    TransportKind::Usb,
                    "04f9-222b-sn-4110",
                    Some(0x222B),
                    "QL-4110",
                ),
                reported_ql2(
                    TransportKind::Usb,
                    "04f9-222a-sn-2150",
                    Some(0x222A),
                    "QL-2150NWB",
                ),
                reported_ql2(TransportKind::BtClassic, "020000002010", None, "QL-2010"),
            ],
        }),
    )
    .await;

    let s2010 = ql2_status_32b(0x32, 29, 0x0B, 90, 0x01, 0x5F, 0x01); // 29x90 die-cut
    let s2110 = ql2_status_32b(0x33, 62, 0x0A, 0, 0x01, 0x5F, 0x01);
    let s4110 = ql2_status_32b(0x36, 104, 0x0A, 0, 0x01, 0x5F, 0x01); // 103.6 mm continuous
    let s2150 = ql2_status_32b(0x35, 62, 0x0A, 0, 0x01, 0x5F, 0x01); // 80.0% remaining
    let chip_2150 = sample_ql2_chip_dc1(258, "DK-22205 62mm", 62, 0);

    for _ in 0..4 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::Usb);
        let reply = match req.device_key.as_str() {
            "04f9-2227-sn-2010" => {
                ok_ql2_probe_result(req.device_key, &s2010, None, "QL-2010", 0x32)
            }
            "04f9-2228-sn-2110" => {
                ok_ql2_probe_result(req.device_key, &s2110, None, "QL-2110", 0x33)
            }
            "04f9-222b-sn-4110" => {
                ok_ql2_probe_result(req.device_key, &s4110, None, "QL-4110", 0x36)
            }
            "04f9-222a-sn-2150" => {
                ok_ql2_probe_result(req.device_key, &s2150, Some(&chip_2150), "QL-2150NWB", 0x35)
            }
            other => panic!("unexpected probe key {other}"),
        };
        send_env(&mut ws, env.req_id, reply).await;
    }

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 4 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    assert_eq!(printers.len(), 4, "BT Classic QL2 must not auto-register");
    assert!(printers.iter().all(|p| p.config.endpoint.contains("/usb/")));

    // 1. QL-2150NWB decoded 32B status + 159B DC1 media chip identically to networked QL2.
    let p2150 = printers
        .iter()
        .find(|p| p.config.model == "QL-2150NWB")
        .unwrap();
    assert_eq!(p2150.capabilities["source"], "brother_ql2_status");
    assert_eq!(p2150.capabilities["supports_mode9"], true);
    assert_eq!(p2150.capabilities["remaining_percent"], 80.0);
    assert_eq!(p2150.capabilities["loaded_media"]["matched_code"], "62");
    assert_eq!(
        p2150.capabilities["loaded_media"]["chip_name"],
        "DK-22205 62mm"
    );
    assert_eq!(p2150.capabilities["media_chip"]["paper_size_id"], 258);
    assert_eq!(p2150.capabilities["native_print_allowed"], true);
    assert!(print_profiles::media_signature(p2150).unwrap().is_some());

    // 2. QL-4110 continuous roll aligned configured media_width_mm from default 62 -> 104.
    let p4110 = printers
        .iter()
        .find(|p| p.config.model == "QL-4110")
        .unwrap();
    assert_eq!(p4110.config.media_width_mm, Some(104));

    // 3. QL-2010 die-cut 29x90 keeps width=62 and locks die-cut & no-cutter UI capabilities.
    let p2010 = printers
        .iter()
        .find(|p| p.config.model == "QL-2010")
        .unwrap();
    assert_eq!(p2010.config.media_width_mm, Some(62));
    let (cap_code, cap2010) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{}/print-capabilities", p2010.id),
            None,
        )
        .await;
    assert_eq!(cap_code, StatusCode::OK, "{cap2010}");
    assert_eq!(cap2010["fields"]["media_code"]["locked"], true);
    assert_eq!(cap2010["fields"]["margin_mm"]["fixed"].as_f64(), Some(0.0));
    assert_eq!(cap2010["fields"]["cut_mode"]["supported"], false);
    assert_eq!(cap2010["fields"]["cut_mode"]["values"], json!(["none"]));

    // 4. Manual BT Classic endpoint for a USB-only QL2 model (QL-2010) is rejected.
    let bt_bad = srv.state.config.printer(&PrinterInput {
        name: "QL2-BT-BAD".into(),
        manufacturer: "Brother".into(),
        model: "QL-2010".into(),
        location: String::new(),
        adapter: "brother_ql2".into(),
        endpoint: format!("agent://{}/bt_classic/020000002010", enrolled.agent_id),
        web_url: None,
        media_width_mm: Some(62),
        enabled: true,
    });
    assert!(bt_bad.is_err());
}

#[tokio::test]
async fn ql2_usb_print_auto_selects_mode9_vs_tiff_and_mid_print_interruption_marks_needs_review() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql2-print-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "ql2-print-host").await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![reported_ql2(
                TransportKind::Usb,
                "04f9-2228-sn-PR2110",
                Some(0x2228),
                "QL-2110",
            )],
        }),
    )
    .await;

    let status_mode9 = ql2_status_32b(0x33, 62, 0x0A, 0, 0x01, 0x5F, 0x01);
    let status_tiff = ql2_status_32b(0x33, 62, 0x0A, 0, 0x00, 0x5F, 0x01);
    let init_probe = recv_env(&mut ws).await;
    assert!(matches!(init_probe.payload, MessageBody::DeviceProbe(_)));
    send_env(
        &mut ws,
        init_probe.req_id,
        ok_probe_result(
            "04f9-2228-sn-PR2110",
            &status_mode9,
            RawStatusFormat::Brother32b,
            "QL-2110",
            Some((QL2_SERIES_CODE, 0x33)),
        ),
    )
    .await;

    wait_until(|| async {
        srv.state
            .store
            .printers()
            .unwrap()
            .first()
            .is_some_and(|p| p.status == "ready")
    })
    .await;
    let printer = srv.state.store.printers().unwrap().pop().unwrap();
    let page_png = test_png_b64(400, 697);
    let std_settings = json!({
        "mode": "standard", "cut_mode": "each_label", "media_code": "62", "cut_at_end": true
    });

    // 1. Complete print with Mode 9 auto-selected (`supports_mode9 == true`).
    let job1_id = submit_ql2_job(
        &srv,
        &printer,
        std::slice::from_ref(&page_png),
        std_settings.clone(),
        "ql2-mode9",
    )
    .await;
    let dispatch1 = recv_dispatch_answering_probes(
        &mut ws,
        &status_mode9,
        RawStatusFormat::Brother32b,
        "QL-2110",
        Some((QL2_SERIES_CODE, 0x33)),
    )
    .await;
    assert_eq!(dispatch1.job_id, job1_id);
    assert!(matches!(
        dispatch1.transport_plan,
        TransportPlan::BrotherQl2Usb(ref p)
            if p.chunk_size == 10_240
                && p.status_timeout_ms == 10_000
                && p.write_timeout_ms == 60_000
                && p.pages.len() == 1
    ));
    assert!(matches!(
        dispatch1.expected_media,
        Some(ExpectedMedia::BrotherQl2(ref m))
            if m.series_code == QL2_SERIES_CODE
                && m.model_code == 0x33
                && m.media_width_code == 62
                && m.require_mode9
                && !m.require_two_color
    ));
    let wire1 = download_dispatch_payload(&srv, &enrolled.agent_token, &dispatch1).await;
    assert!(wire1[..QL2_INVALIDATE_BYTES].iter().all(|&b| b == 0x00));
    assert_eq!(
        &wire1[QL2_INVALIDATE_BYTES..QL2_INVALIDATE_BYTES + 2],
        &[0x1B, 0x40]
    );
    assert!(wire1.windows(4).any(|w| w == [0x1B, 0x69, 0x21, 0x00]));
    assert!(wire1.windows(2).any(|w| w == [0x4D, 0x06]));

    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job1_id.clone(),
            device_key: dispatch1.device_key.clone(),
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&status_mode9)),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .job(&job1_id)
            .unwrap()
            .is_some_and(|j| j.status == "completed")
    })
    .await;

    // 2. Complete print with TIFF fallback when live probe reports `supports_mode9 == false`.
    let job2_id = submit_ql2_job(
        &srv,
        &printer,
        std::slice::from_ref(&page_png),
        std_settings.clone(),
        "ql2-tiff",
    )
    .await;
    let dispatch2 = recv_dispatch_answering_probes(
        &mut ws,
        &status_tiff,
        RawStatusFormat::Brother32b,
        "QL-2110",
        Some((QL2_SERIES_CODE, 0x33)),
    )
    .await;
    assert!(matches!(
        dispatch2.expected_media,
        Some(ExpectedMedia::BrotherQl2(ref m)) if !m.require_mode9
    ));
    let wire2 = download_dispatch_payload(&srv, &enrolled.agent_token, &dispatch2).await;
    assert!(wire2.windows(2).any(|w| w == [0x4D, 0x02]));
    assert!(!wire2.windows(2).any(|w| w == [0x4D, 0x06]));

    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job2_id.clone(),
            device_key: dispatch2.device_key.clone(),
            outcome: JobOutcome::Completed,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&status_tiff)),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .job(&job2_id)
            .unwrap()
            .is_some_and(|j| j.status == "completed")
    })
    .await;

    // 3. Mid-print interruption on 2-page job -> `needs_review` with exact `confirmed_pages = 1`.
    let job3_id = submit_ql2_job(
        &srv,
        &printer,
        &[page_png.clone(), page_png],
        std_settings,
        "ql2-uncertain",
    )
    .await;
    let dispatch3 = recv_dispatch_answering_probes(
        &mut ws,
        &status_mode9,
        RawStatusFormat::Brother32b,
        "QL-2110",
        Some((QL2_SERIES_CODE, 0x33)),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: job3_id.clone(),
            device_key: dispatch3.device_key.clone(),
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
            job_id: job3_id.clone(),
            device_key: dispatch3.device_key.clone(),
            outcome: JobOutcome::Uncertain,
            busy: false,
            confirmed_pages: 1,
            transmitted_pages: Some(2),
            total_pages: 2,
            error_code: Some(ErrorCode::DeviceDetached),
            message: Some("第2/2页发送失败".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .job(&job3_id)
            .unwrap()
            .is_some_and(|j| j.status == "needs_review")
    })
    .await;
    let job3 = srv.state.store.job(&job3_id).unwrap().unwrap();
    let confirmed = job3.native.as_ref().and_then(|n| {
        n.recovery
            .as_ref()
            .and_then(|r| r.confirmed_completed_pages)
            .or(n.confirmed_pages)
    });
    assert_eq!(confirmed, Some(1));
}

#[tokio::test]
async fn ql2_usb_cancel_routes_device_cancel_rpc_audits_and_reprobes() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "ql2-cancel-host").await;
    let (mut ws, _) = srv
        .handshake(&enrolled.agent_token, "ql2-cancel-host")
        .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![reported_ql2(
                TransportKind::Usb,
                "04f9-222b-sn-CAN4110",
                Some(0x222B),
                "QL-4110",
            )],
        }),
    )
    .await;
    let s4110 = ql2_status_32b(0x36, 104, 0x0A, 0, 0x01, 0x5F, 0x01);
    let init_probe = recv_env(&mut ws).await;
    send_env(
        &mut ws,
        init_probe.req_id,
        ok_probe_result(
            "04f9-222b-sn-CAN4110",
            &s4110,
            RawStatusFormat::Brother32b,
            "QL-4110",
            Some((QL2_SERIES_CODE, 0x36)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printers()
            .unwrap()
            .first()
            .is_some_and(|p| p.status == "ready")
    })
    .await;
    let printer = srv.state.store.printers().unwrap().pop().unwrap();

    // 1. Successful cancel over USB agent -> sends DeviceCancel, re-probes, audits `printer.cancel_job`.
    let cancel_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/cancel", printer.id),
        None,
    );
    let cancel_ws = async {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceCancel(req) => {
                assert_eq!(req.device_key, "04f9-222b-sn-CAN4110");
                assert_eq!(req.transport, TransportKind::Usb);
                assert_eq!(req.adapter.as_deref(), Some("brother_ql2"));
                assert_eq!(req.model.as_deref(), Some("QL-4110"));
                send_env(
                    &mut ws,
                    env.req_id,
                    MessageBody::DeviceCancelResult(DeviceCancelResult {
                        device_key: req.device_key,
                        ok: true,
                        error_code: None,
                        error_message: None,
                    }),
                )
                .await;
            }
            other => panic!("expected DeviceCancel, got {other:?}"),
        }
        let post_probe = recv_env(&mut ws).await;
        assert!(matches!(post_probe.payload, MessageBody::DeviceProbe(_)));
        send_env(
            &mut ws,
            post_probe.req_id,
            ok_probe_result(
                "04f9-222b-sn-CAN4110",
                &s4110,
                RawStatusFormat::Brother32b,
                "QL-4110",
                Some((QL2_SERIES_CODE, 0x36)),
            ),
        )
        .await;
    };
    let ((st, body), ()) = tokio::join!(cancel_http, cancel_ws);
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(body["canceled"], true);

    let (aud_st, audits) = srv.admin(Method::GET, "/api/audit?limit=10", None).await;
    assert_eq!(aud_st, StatusCode::OK);
    assert!(
        audits["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["action"] == "printer.cancel_job" && a["subject"] == printer.id),
        "audit log must record printer.cancel_job: {audits}"
    );

    // 2. Agent returning busy error -> HTTP 409 and `printer.cancel_job_failed` audit.
    let fail_http = srv.admin(
        Method::POST,
        format!("/api/printers/{}/cancel", printer.id),
        None,
    );
    let fail_ws = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(env.payload, MessageBody::DeviceCancel(_)));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceCancelResult(DeviceCancelResult {
                device_key: "04f9-222b-sn-CAN4110".into(),
                ok: false,
                error_code: Some(ErrorCode::DeviceBusyExternal),
                error_message: Some("设备忙碌".into()),
            }),
        )
        .await;
    };
    let ((st_fail, body_fail), ()) = tokio::join!(fail_http, fail_ws);
    assert_eq!(st_fail, StatusCode::CONFLICT, "{body_fail}");
    let (_, audits2) = srv.admin(Method::GET, "/api/audit?limit=10", None).await;
    assert!(
        audits2["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["action"] == "printer.cancel_job_failed" && a["subject"] == printer.id),
        "audit log must record printer.cancel_job_failed: {audits2}"
    );
}
