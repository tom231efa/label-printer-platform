//! Rejection-matrix integration tests for manual USB + Bluetooth Classic channel linking:
//! - Auth (401), LAN printer, cross-agent, self-link, same-transport, model mismatch,
//!   single-transport models, unconfirmed Candidate device, auto-merged dual protection,
//!   in-progress queued job, and active device_lock during both link and unlink.

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{
    AgentTestServer, brother_status_32b, epson_status_8b, ok_probe_result, recv_env, send_env,
    wait_until,
};
use label_printer_platform::{
    model::{Job, PrinterInput, default_priority, digest_hex, now},
    print_profiles,
    print_settings::{NativeJob, PrintSettings},
};
use lp_agent_proto::{
    AgentHello, AgentInventory, IdentificationConfidence, MessageBody, RawStatusFormat,
    ReportedDevice, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn usb_dev(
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

fn bt_dev(
    mac_key: &str,
    manufacturer: &str,
    adapter: &str,
    model: &str,
    serial: Option<&str>,
    confidence: IdentificationConfidence,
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
        port_path: Some(mac_key.into()),
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: confidence,
        adapter_id: None,
        wifi_direct: None,
    }
}

async fn handshake_dual(srv: &AgentTestServer, token: &str, host: &str) -> harness::WsClient {
    let mut ws = srv.connect_ws(token).await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.2.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: host.into(),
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
    ws
}

fn assert_short_error(body: &Value) {
    let msg = body["error"].as_str().expect("error string");
    let chars = msg.chars().count();
    assert!((1..=20).contains(&chars), "error too long ({chars}): {msg}");
    for banned in ["序列号", "通道", "端点"] {
        assert!(
            !msg.contains(banned),
            "error contains jargon '{banned}': {msg}"
        );
    }
}

#[tokio::test]
async fn manual_link_rejects_invalid_conditions_and_protects_auto_merged_printers() {
    let srv = AgentTestServer::start(false).await;
    let (_, code1) = srv.issue_pair_code().await;
    let ag1 = srv.enroll(&code1, "host-1").await;
    let (_, code2) = srv.issue_pair_code().await;
    let ag2 = srv.enroll(&code2, "host-2").await;

    let mut ws1 = handshake_dual(&srv, &ag1.agent_token, "host-1").await;
    let mut ws2 = handshake_dual(&srv, &ag2.agent_token, "host-2").await;

    send_env(
        &mut ws1,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_dev(
                    "04f9-209d-sn-AUTO1",
                    0x04F9,
                    0x209D,
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    Some("AUTO1"),
                ),
                bt_dev(
                    "020000002001",
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    Some("AUTO1"),
                    IdentificationConfidence::Confirmed,
                ),
                usb_dev(
                    "04f9-209d-sn-SOLO1",
                    0x04F9,
                    0x209D,
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    Some("SOLO1"),
                ),
                bt_dev(
                    "020000002002",
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    None,
                    IdentificationConfidence::Confirmed,
                ),
                usb_dev(
                    "04f9-2091-sn-P950",
                    0x04F9,
                    0x2091,
                    "Brother",
                    "brother_raster",
                    "PT-P950NW",
                    Some("P950"),
                ),
                bt_dev(
                    "020000002003",
                    "Brother",
                    "brother_raster",
                    "PT-P300BT",
                    None,
                    IdentificationConfidence::Confirmed,
                ),
                bt_dev(
                    "020000002004",
                    "Brother",
                    "brother_raster",
                    "PT-P910BT",
                    None,
                    IdentificationConfidence::Confirmed,
                ),
                usb_dev(
                    "04b8-0705-sn-LW600",
                    0x04B8,
                    0x0705,
                    "Epson",
                    "epson_labelworks",
                    "LW-600P",
                    Some("LW600"),
                ),
                bt_dev(
                    "020000002005",
                    "Brother",
                    "brother_raster",
                    "PT-P710BT",
                    None,
                    IdentificationConfidence::Candidate,
                ),
            ],
        }),
    )
    .await;
    for _ in 0..7 {
        let env = recv_env(&mut ws1).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected probe");
        };
        let reply = match req.device_key.as_str() {
            "04b8-0705-sn-LW600" => ok_probe_result(
                req.device_key,
                &epson_status_8b(3, 0, 0, 0),
                RawStatusFormat::EpsonBinary8b,
                "LW-600P",
                None,
            ),
            "04f9-2091-sn-P950" => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x70, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P950NW",
                Some((0x30, 0x70)),
            ),
            "020000002003" => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x72, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P300BT",
                Some((0x30, 0x72)),
            ),
            "020000002004" => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x78, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P910BT",
                Some((0x30, 0x78)),
            ),
            _ => ok_probe_result(
                req.device_key,
                &brother_status_32b(0x76, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P710BT",
                Some((0x30, 0x76)),
            ),
        };
        send_env(&mut ws1, env.req_id, reply).await;
    }

    // Manually register the unconfirmed Candidate BT device to test unconfirmed-model rejection.
    let reg_fut = srv.admin(
        Method::POST,
        format!("/api/agents/{}/devices/register", ag1.agent_id),
        Some(json!({
            "device_key": "020000002005",
            "transport": "bt_classic",
            "adapter": "brother_raster",
            "model": "PT-P710BT"
        })),
    );
    let probe_fut = async {
        let cand_probe = recv_env(&mut ws1).await;
        if let MessageBody::DeviceProbe(req) = cand_probe.payload {
            send_env(
                &mut ws1,
                cand_probe.req_id,
                ok_probe_result(
                    req.device_key,
                    &brother_status_32b(0x76, 12, 1),
                    RawStatusFormat::Brother32b,
                    "PT-P710BT",
                    Some((0x30, 0x76)),
                ),
            )
            .await;
        }
    };
    let ((reg_st, reg_body), ()) = tokio::join!(reg_fut, probe_fut);
    assert_eq!(reg_st, StatusCode::CREATED, "{reg_body}");
    let unconfirmed_bt_id = reg_body["id"].as_str().unwrap().to_owned();

    // Agent 2 has a BT PT-P710BT on a different agent.
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![bt_dev(
                "020000002099",
                "Brother",
                "brother_raster",
                "PT-P710BT",
                None,
                IdentificationConfidence::Confirmed,
            )],
        }),
    )
    .await;
    let p2 = recv_env(&mut ws2).await;
    if let MessageBody::DeviceProbe(req) = p2.payload {
        send_env(
            &mut ws2,
            p2.req_id,
            ok_probe_result(
                req.device_key,
                &brother_status_32b(0x76, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P710BT",
                Some((0x30, 0x76)),
            ),
        )
        .await;
    }

    let lan = srv
        .state
        .store
        .add_printer(PrinterInput {
            name: "LAN-P950".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.10:9100".into(),
            web_url: None,
            media_width_mm: Some(24),
            enabled: true,
        })
        .unwrap();

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 10
            && list
                .iter()
                .filter(|p| p.config.endpoint.starts_with("agent://"))
                .all(|p| p.status == "ready")
    })
    .await;

    let (_, plist_val) = srv.admin(Method::GET, "/api/printers", None).await;
    let plist = plist_val.as_array().unwrap();
    let find_id = |needle: &str| {
        plist
            .iter()
            .find(|p| p["endpoint"].as_str().unwrap().contains(needle))
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let auto_dual_id = find_id("AUTO1");
    let solo_usb_id = find_id("SOLO1");
    let solo_bt_id = find_id("020000002002");
    let usb_only_id = find_id("P950");
    let bt_only_id = find_id("020000002003");
    let diff_model_bt_id = find_id("020000002004");
    let lw600_usb_id = find_id("LW600");
    let other_agent_bt_id = find_id("020000002099");

    // Unconfirmed Candidate BT must not appear in solo USB's candidates.
    let solo_usb_view = plist.iter().find(|p| p["id"] == solo_usb_id).unwrap();
    let cand_ids: Vec<&str> = solo_usb_view["channel_link_candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(cand_ids, vec![solo_bt_id.as_str()]);

    // 1. Unauthenticated request is rejected with 401.
    let unauth = srv
        .client
        .post(format!(
            "{}/api/printers/{solo_usb_id}/channel-link",
            srv.base
        ))
        .header("content-type", "application/json")
        .body(json!({ "target_printer_id": solo_bt_id }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Auto-merged dual-channel printer: channel_link_manual=false, cannot unlink, cannot link again.
    let auto_view = plist.iter().find(|p| p["id"] == auto_dual_id).unwrap();
    assert_eq!(auto_view["channel_link_manual"], false);
    assert!(
        auto_view["channel_link_candidates"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let (st, body) = srv
        .admin(
            Method::DELETE,
            format!("/api/printers/{auto_dual_id}/channel-link"),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_short_error(&body);

    let (st, body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{auto_dual_id}/channel-link"),
            Some(json!({ "target_printer_id": solo_bt_id })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_short_error(&body);

    // 3. Reject self, LAN, cross-agent, same-transport, model mismatch, single-transport, unconfirmed.
    for (a, b, expected) in [
        (
            solo_usb_id.as_str(),
            solo_usb_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            solo_usb_id.as_str(),
            lan.id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            solo_usb_id.as_str(),
            other_agent_bt_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            solo_usb_id.as_str(),
            usb_only_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            solo_bt_id.as_str(),
            diff_model_bt_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            solo_usb_id.as_str(),
            diff_model_bt_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            usb_only_id.as_str(),
            bt_only_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            lw600_usb_id.as_str(),
            solo_bt_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
        (
            solo_usb_id.as_str(),
            unconfirmed_bt_id.as_str(),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (st, body) = srv
            .admin(
                Method::POST,
                format!("/api/printers/{a}/channel-link"),
                Some(json!({ "target_printer_id": b })),
            )
            .await;
        assert_eq!(st, expected, "pair ({a}, {b}): {body}");
        assert_short_error(&body);
    }

    // 4. Reject when an in-progress (queued) job exists on either printer.
    let bt_p = srv.state.store.printer(&solo_bt_id).unwrap().unwrap();
    let ts = now();
    let queued = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: solo_bt_id.clone(),
        name: "待打".into(),
        document_format: "image/png".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(b"png"),
        payload_bytes: 3,
        target_fingerprint: bt_p.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings: PrintSettings::default(),
            source_pages: 1,
            output_pages: 1,
            codec_version: 1,
            media_signature: print_profiles::media_signature(&bt_p).unwrap(),
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority: default_priority(),
        queue_order: 1,
        batch_id: None,
    };
    srv.state
        .store
        .enqueue(queued.clone(), b"png", "block-link-job", "fp-blk")
        .unwrap();
    let (st, body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{solo_usb_id}/channel-link"),
            Some(json!({ "target_printer_id": solo_bt_id })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_short_error(&body);

    srv.state
        .store
        .transition(
            &queued.id,
            &["queued"],
            "canceled",
            None,
            "取消",
            "job.canceled",
        )
        .unwrap();

    // 5. Reject when a device operation holds device_lock on either printer.
    let usb_ep = srv
        .state
        .store
        .printer(&solo_usb_id)
        .unwrap()
        .unwrap()
        .config
        .endpoint;
    let gate = srv.state.device_lock(&usb_ep).await;
    let hold = gate.clone().lock_owned().await;
    let (st, body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{solo_usb_id}/channel-link"),
            Some(json!({ "target_printer_id": solo_bt_id })),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_short_error(&body);
    drop(hold);

    // 6. Now linking succeeds, and unlinking while device_lock is held is rejected too.
    let (st, _) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{solo_usb_id}/channel-link"),
            Some(json!({ "target_printer_id": solo_bt_id })),
        )
        .await;
    assert_eq!(st, StatusCode::OK);

    let hold2 = gate.lock_owned().await;
    let (st, body) = srv
        .admin(
            Method::DELETE,
            format!("/api/printers/{solo_usb_id}/channel-link"),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT, "{body}");
    assert_short_error(&body);
    drop(hold2);
}
