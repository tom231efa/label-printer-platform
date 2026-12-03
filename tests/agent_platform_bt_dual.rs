//! Dual-channel (USB + Bluetooth Classic) coexistence integration tests:
//! same-device merge by verified serial, no-guess separation without serial, USB-preferred
//! automatic channel switching, mid-print channel pinning (never switch during a job), and
//! transport-aware Epson tape-feed gating.

#[path = "common/agent_harness.rs"]
mod harness;

use base64::{Engine, engine::general_purpose::STANDARD};
use harness::{
    AgentTestServer, brother_status_32b, epson_status_8b, ok_probe_result,
    recv_dispatch_answering_probes, recv_env, send_env, test_png_b64, wait_until,
};
use lp_agent_proto::{
    AgentDeviceEvent, AgentHello, AgentInventory, DeviceEventKind, DeviceTapeFeedResult, ErrorCode,
    IdentificationConfidence, JobOutcome, JobPhase, JobProgress, JobResult, MessageBody,
    RawStatusFormat, ReportedDevice, TransportKind, TransportPlan,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

fn epson_ascii_bdc_st_64b(tw: u8, tr: u8, st: u8, er: u8) -> Vec<u8> {
    let body = format!("@BDC ST\r\nST:{st:02X};ER:{er:02X};TW:{tw:02X};TR:{tr:02X};EI:00;\r\n");
    let mut frame = body.into_bytes();
    frame.resize(63, b' ');
    frame.push(0xFF);
    frame
}

fn bt_device(
    mac_key: &str,
    port_mac: &str,
    manufacturer: &str,
    adapter: &str,
    model: &str,
    serial: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: mac_key.into(),
        transport: TransportKind::BtClassic,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: serial.map(str::to_owned),
        port_path: Some(port_mac.into()),
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: None,
        wifi_direct: None,
    }
}

fn usb_device(
    device_key: &str,
    vid: u16,
    pid: u16,
    manufacturer: &str,
    adapter: &str,
    model: &str,
    serial: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(vid),
        pid: Some(pid),
        ieee1284_mfg: Some(manufacturer.into()),
        ieee1284_mdl: Some(model.into()),
        serial: serial.map(str::to_owned),
        port_path: Some("1-1".into()),
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: None,
        wifi_direct: None,
    }
}

async fn submit_native_job(
    srv: &AgentTestServer,
    printer_id: &str,
    pages: &[String],
    key: &str,
) -> String {
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({ "printer_id": printer_id, "pages_base64": pages, "copies": 1 })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer_id,
                "name": format!("Dual Job {key}"),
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
async fn dual_channel_merge_usb_preferred_auto_switch_no_guess_and_no_mid_print_switch() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "dual-host").await;
    let mut ws = srv.connect_ws(&enrolled.agent_token).await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.2.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "dual-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    assert!(matches!(
        recv_env(&mut ws).await.payload,
        MessageBody::PlatformWelcome(_)
    ));

    // - PT-P710BT unit A on USB + BT Classic with loose-matching serial ("000DUAL01" / "dual01") -> 1 merged printer.
    // - PT-P710BT unit B on BT Classic with NO serial -> separate printer (never guess).
    // - LW-600P on USB + BT Classic with matching serial ("EPS600") -> 1 merged printer.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device(
                    "020000000201",
                    "02:00:00:00:02:01",
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    Some("dual01"),
                ),
                usb_device(
                    "04f9-209d-sn-000DUAL01",
                    0x04F9,
                    0x209D,
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    Some("000DUAL01"),
                ),
                bt_device(
                    "020000000202",
                    "02:00:00:00:02:02",
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    None,
                ),
                usb_device(
                    "04b8-0705-sn-EPS600",
                    0x04B8,
                    0x0705,
                    "Epson",
                    "epson_labelworks",
                    "LW-600P",
                    Some("EPS600"),
                ),
                bt_device(
                    "020000000203",
                    "02:00:00:00:02:03",
                    "Epson",
                    "epson_labelworks",
                    "LW-600P",
                    Some("EPS600"),
                ),
            ],
        }),
    )
    .await;

    for _ in 0..3 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
        let reply = match (req.transport, req.device_key.as_str()) {
            (TransportKind::Usb, "04f9-209d-sn-000DUAL01") => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x76, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P710BT",
                Some((0x30, 0x76)),
            ),
            (TransportKind::BtClassic, "020000000202") => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x76, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P710BT",
                Some((0x30, 0x76)),
            ),
            (TransportKind::Usb, "04b8-0705-sn-EPS600") => ok_probe_result(
                req.device_key,
                &epson_status_8b(3, 0, 0, 0),
                RawStatusFormat::EpsonBinary8b,
                "LW-600P",
                None,
            ),
            other => panic!("unexpected initial probe target {other:?}"),
        };
        send_env(&mut ws, env.req_id, reply).await;
    }

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 3 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let (_, printers) = srv.admin(Method::GET, "/api/printers", None).await;
    let plist = printers.as_array().unwrap();
    assert_eq!(plist.len(), 3);
    let dual_bt = plist
        .iter()
        .find(|p| p["endpoint"].as_str().unwrap().contains("000DUAL01"))
        .unwrap();
    let dual_id = dual_bt["id"].as_str().unwrap().to_owned();
    assert_eq!(dual_bt["active_transport"], "usb");
    assert_eq!(dual_bt["agent_channels"].as_array().unwrap().len(), 2);
    assert_eq!(dual_bt["agent_channels"][0]["transport"], "usb");
    assert_eq!(dual_bt["agent_channels"][0]["active"], true);
    assert_eq!(dual_bt["agent_channels"][1]["transport"], "bt_classic");
    assert_eq!(dual_bt["agent_channels"][1]["active"], false);

    let (_, agents_body) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(agents_body["items"][0]["printer_count"], 3);
    assert_eq!(agents_body["items"][0]["pending_device_count"], 0);

    // 1. Unplug USB on merged PT-P710BT -> stays online, switches to BT Classic, probes over BT.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: "04f9-209d-sn-000DUAL01".into(),
            transport: TransportKind::Usb,
            device: None,
        }),
    )
    .await;
    let switch_probe = recv_env(&mut ws).await;
    match &switch_probe.payload {
        MessageBody::DeviceProbe(req) => {
            assert_eq!(req.transport, TransportKind::BtClassic);
            assert_eq!(req.device_key, "020000000201");
        }
        other => panic!("expected BT switch probe, got {other:?}"),
    }
    send_env(
        &mut ws,
        switch_probe.req_id,
        ok_probe_result(
            "020000000201",
            &brother_status_32b(0x76, 12, 1),
            RawStatusFormat::Brother32b,
            "PT-P710BT",
            Some((0x30, 0x76)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&dual_id)
            .unwrap()
            .unwrap()
            .capabilities["source"]
            == "brother_agent_bt"
    })
    .await;

    // 2. Re-attach USB -> automatically switches back to USB.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            device_key: "04f9-209d-sn-000DUAL01".into(),
            transport: TransportKind::Usb,
            device: Some(usb_device(
                "04f9-209d-sn-000DUAL01",
                0x04F9,
                0x209D,
                "Brother",
                "brother_raster",
                "PT-P710BT",
                Some("000DUAL01"),
            )),
        }),
    )
    .await;
    let back_probe = recv_env(&mut ws).await;
    match &back_probe.payload {
        MessageBody::DeviceProbe(req) => {
            assert_eq!(req.transport, TransportKind::Usb);
            assert_eq!(req.device_key, "04f9-209d-sn-000DUAL01");
        }
        other => panic!("expected USB probe on re-attach, got {other:?}"),
    }
    send_env(
        &mut ws,
        back_probe.req_id,
        ok_probe_result(
            "04f9-209d-sn-000DUAL01",
            &brother_status_32b(0x76, 12, 1),
            RawStatusFormat::Brother32b,
            "PT-P710BT",
            Some((0x30, 0x76)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&dual_id)
            .unwrap()
            .unwrap()
            .capabilities["source"]
            == "brother_agent_usb"
    })
    .await;

    // 3. Mid-print channel stability: unplug USB mid-print while BT is online ->
    //    MUST NOT switch mid-print; job goes to needs_review; next job uses BT after resolve.
    let page = test_png_b64(120, 70);
    let job_mid =
        submit_native_job(&srv, &dual_id, std::slice::from_ref(&page), "dual-mid-1").await;
    let b_raw = brother_status_32b(0x76, 12, 1);
    let dispatch_usb = recv_dispatch_answering_probes(
        &mut ws,
        &b_raw,
        RawStatusFormat::Brother32b,
        "PT-P710BT",
        Some((0x30, 0x76)),
    )
    .await;
    assert_eq!(dispatch_usb.job_id, job_mid);
    assert_eq!(dispatch_usb.transport, TransportKind::Usb);

    send_env(
        &mut ws,
        None,
        MessageBody::JobProgress(JobProgress {
            job_id: job_mid.clone(),
            device_key: "04f9-209d-sn-000DUAL01".into(),
            phase: JobPhase::WritingStarted,
            confirmed_pages: 0,
            transmitted_pages: 1,
            total_pages: 1,
            raw_status_b64: None,
            detail: None,
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: "04f9-209d-sn-000DUAL01".into(),
            transport: TransportKind::Usb,
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        let (_, live_printers) = srv.admin(Method::GET, "/api/printers", None).await;
        live_printers
            .as_array()
            .and_then(|list| list.iter().find(|p| p["id"] == dual_id))
            .and_then(|p| p["agent_channels"].as_array())
            .is_some_and(|chs| {
                chs.iter()
                    .any(|c| c["transport"] == "usb" && c["online"] == false)
            })
    })
    .await;
    let (_, live_printers) = srv.admin(Method::GET, "/api/printers", None).await;
    let live_dual = live_printers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == dual_id)
        .unwrap();
    assert_eq!(live_dual["active_transport"], "usb");

    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_mid.clone(),
            device_key: "04f9-209d-sn-000DUAL01".into(),
            outcome: JobOutcome::Uncertain,
            confirmed_pages: 0,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: Some(ErrorCode::DeviceDetached),
            message: Some("USB 连接中断".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state.store.job(&job_mid).unwrap().unwrap().status == "needs_review"
    })
    .await;

    let (rc, _) = srv
        .admin(
            Method::POST,
            format!("/api/jobs/{job_mid}/resolve"),
            Some(json!({"outcome": "failed", "note": "已核对"})),
        )
        .await;
    assert_eq!(rc, StatusCode::OK);

    let job_bt = submit_native_job(&srv, &dual_id, &[page], "dual-after-bt").await;
    let dispatch_bt = recv_dispatch_answering_probes(
        &mut ws,
        &b_raw,
        RawStatusFormat::Brother32b,
        "PT-P710BT",
        Some((0x30, 0x76)),
    )
    .await;
    assert_eq!(dispatch_bt.job_id, job_bt);
    assert_eq!(dispatch_bt.transport, TransportKind::BtClassic);
    assert_eq!(dispatch_bt.device_key, "020000000201");
    assert!(matches!(
        dispatch_bt.transport_plan,
        TransportPlan::BrotherBtClassic(ref p) if p.insecure_rfcomm
    ));
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_bt.clone(),
            device_key: "020000000201".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: Some(STANDARD.encode(&b_raw)),
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_bt).unwrap().unwrap().status == "completed" })
        .await;

    // 4. Dual-channel Epson LW-600P: tape-feed succeeds on USB, rejected after fallback to BT.
    let lw600_id = plist.iter().find(|p| p["model"] == "LW-600P").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let feed_usb_http = srv.admin(
        Method::POST,
        format!("/api/printers/{lw600_id}/tape-feed"),
        Some(json!({"cut": false})),
    );
    let feed_usb_ws = async {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceTapeFeed(req) => assert_eq!(req.transport, TransportKind::Usb),
            other => panic!("expected USB DeviceTapeFeed, got {other:?}"),
        }
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::DeviceTapeFeedResult(DeviceTapeFeedResult {
                device_key: "04b8-0705-sn-EPS600".into(),
                ok: true,
                error_code: None,
                error_message: None,
                final_raw_status_b64: Some(STANDARD.encode(epson_status_8b(3, 0, 0, 0))),
            }),
        )
        .await;
    };
    let ((feed_ok, _), ()) = tokio::join!(feed_usb_http, feed_usb_ws);
    assert_eq!(feed_ok, StatusCode::OK);

    // Unplug USB -> falls back to BT -> tape-feed is now rejected with 400.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: "04b8-0705-sn-EPS600".into(),
            transport: TransportKind::Usb,
            device: None,
        }),
    )
    .await;
    let lw_probe = recv_env(&mut ws).await;
    send_env(
        &mut ws,
        lw_probe.req_id,
        ok_probe_result(
            "020000000203",
            &epson_ascii_bdc_st_64b(3, 0, 0, 0),
            RawStatusFormat::EpsonAsciiBdcSt,
            "LW-600P",
            None,
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&lw600_id)
            .unwrap()
            .unwrap()
            .capabilities["source"]
            == "epson_agent_bt"
    })
    .await;
    let (feed_bt_code, _) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{lw600_id}/tape-feed"),
            Some(json!({"cut": false})),
        )
        .await;
    assert_eq!(feed_bt_code, StatusCode::BAD_REQUEST);
}
