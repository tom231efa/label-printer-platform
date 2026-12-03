//! Regression integration tests for WF3 Wi-Fi Direct platform fixes (W-03, W-05, W-06, W-12,
//! W-15, W-16).

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use harness::{AgentTestServer, ok_probe_result, recv_env, send_env, wait_until};
use label_printer_platform::{models, protocol::brother_tdrj};
use lp_agent_proto::{
    AgentInventory, IdentificationConfidence, JobOutcome, JobResult, MessageBody,
    PROTOCOL_FEATURE_WIFI_DIRECT, RawStatusFormat, TransportKind, TransportPlan,
    WifiCredentialState, WifiDirectHostStatus,
};
use reqwest::{Method, StatusCode};
use wd::{
    download_and_verify_payload, handshake_wifi, probe_wifi_via_api, submit_native_auto_size,
    wd_device, wifi_caps,
};

#[tokio::test]
async fn w06_tdrj_unknown_battery_byte_probes_ready_and_prints() {
    let srv = AgentTestServer::start(true).await;
    let (_, pair_code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&pair_code, "wf3-w06-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wf3-w06-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let rj_dev = wd_device(
        "wifi-020000008601",
        models::ADAPTER_BROTHER_TDRJ,
        "Brother",
        "RJ-4255WB",
        Some("RJ4255-W06-SN"),
        "DIRECT-8601_RJ-4255WB",
        "02:00:00:00:86:01",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![rj_dev],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
    let printer = srv.state.store.printers().unwrap().remove(0);

    // Build a valid 32-byte RJ-4255WB frame with undocumented battery byte 0x00.
    let spec = brother_tdrj::find_model("RJ-4255WB").unwrap();
    let mut raw = [0_u8; brother_tdrj::STATUS_FRAME_LEN];
    raw[0] = 0x80;
    raw[1] = 0x20;
    raw[2] = 0x42;
    raw[3] = spec.series_code;
    raw[4] = spec.model_code;
    raw[5] = 0x30;
    raw[6] = 0x00; // Undocumented for RjModernWithNoBattery -> BatteryStatus::Unknown
    raw[10] = 58;
    raw[11] = 0x4A; // Continuous
    raw[14] = 0x3F;
    raw[15] = spec.capabilities.expected_mode_byte.unwrap_or(0x00);

    let (sc, probe_body) = probe_wifi_via_api(
        &srv,
        &mut ws,
        &printer.id,
        &raw,
        RawStatusFormat::Brother32b,
        "RJ-4255WB",
        Some((spec.series_code, spec.model_code)),
    )
    .await;
    assert_eq!(sc, StatusCode::OK, "{probe_body}");
    assert_eq!(probe_body["status"], "ready");
    assert_eq!(probe_body["capabilities"]["native_print_allowed"], true);
    assert_eq!(probe_body["capabilities"]["battery"]["kind"], "unknown");
    assert_eq!(probe_body["capabilities"]["battery"]["raw"], 0);

    // Printing must succeed with this cached unknown-battery observation.
    let job_id = submit_native_auto_size(&srv, &printer.id, None, "wf3-w06-print").await;
    let dispatch = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &raw,
                        RawStatusFormat::Brother32b,
                        "RJ-4255WB",
                        Some((spec.series_code, spec.model_code)),
                    ),
                )
                .await;
            }
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame: {other:?}"),
        }
    };
    assert_eq!(dispatch.job_id, job_id);
    assert_eq!(dispatch.transport, TransportKind::WifiDirect);
    assert!(matches!(
        dispatch.transport_plan,
        TransportPlan::BrotherTdRjWifiDirect(_)
    ));
    let _payload = download_and_verify_payload(&srv, &enrolled.agent_token, &dispatch).await;
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_id.clone(),
            device_key: dispatch.device_key,
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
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

    let final_printer = srv.state.store.printer(&printer.id).unwrap().unwrap();
    assert_eq!(final_printer.status, "ready");
    let (pc, pbody) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(pc, StatusCode::OK, "{pbody}");
    let listed = pbody
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == printer.id)
        .unwrap();
    assert_eq!(listed["status"], "ready");
}

#[tokio::test]
async fn w12_rpc_errors_preserve_real_meaning_under_host_statuses() {
    use lp_agent_proto::{ErrorCode, WifiSetCredentialResult};
    use serde_json::json;

    let srv = AgentTestServer::start(false).await;
    let (_, pair_code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&pair_code, "wf3-w12-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wf3-w12-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(
            WifiDirectHostStatus::LocationPermissionDenied,
            &["wifi:wlan1"],
        )),
    )
    .await;

    // 1. Under LocationPermissionDenied, DeviceNotFound on credential connect must stay "设备未连接".
    let not_found_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({
            "ssid": "MissingPrinterAP",
            "password": "SynthTestPassword12",
            "adapter": "brother_ql",
            "model": "QL-810W",
        })),
    );
    let not_found_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: false,
                credential_state: None,
                verified_model: None,
                verified_serial: None,
                error_code: Some(ErrorCode::DeviceNotFound),
                error_message: None,
            }),
        )
        .await;
    };
    let ((sc, body), ()) = tokio::join!(not_found_http, not_found_ws);
    assert_eq!(sc, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "设备未连接");

    // 2. Under UserWifiBusy, WifiNoDedicatedNic must report "无线网卡已被占用".
    send_env(
        &mut ws,
        None,
        MessageBody::AgentCapabilities(wifi_caps(WifiDirectHostStatus::UserWifiBusy, &[])),
    )
    .await;
    wait_until(|| async {
        srv.state.agents.wifi_direct_status(&enrolled.agent_id)
            == Some(WifiDirectHostStatus::UserWifiBusy)
    })
    .await;

    let busy_nic_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({
            "ssid": "DIRECT-99999_QL-810W",
            "password": "SynthTestPassword12",
        })),
    );
    let busy_nic_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: false,
                credential_state: None,
                verified_model: None,
                verified_serial: None,
                error_code: Some(ErrorCode::WifiNoDedicatedNic),
                error_message: None,
            }),
        )
        .await;
    };
    let ((sc, body), ()) = tokio::join!(busy_nic_http, busy_nic_ws);
    assert_eq!(sc, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "无线网卡已被占用");
}

#[tokio::test]
async fn w15_marking_device_connected_disconnects_peers_on_same_nic_only() {
    use lp_agent_proto::WifiSetCredentialResult;
    use serde_json::json;

    let srv = AgentTestServer::start(false).await;
    let (_, code1) = srv.issue_pair_code().await;
    let ag1 = srv.enroll(&code1, "wf3-w15-dual-nic").await;
    let (mut ws1, _) = handshake_wifi(
        &srv,
        &ag1.agent_token,
        "wf3-w15-dual-nic",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(
            WifiDirectHostStatus::Ready,
            &["wifi:wlan1", "wifi:wlan2"],
        )),
    )
    .await;

    let (_, code2) = srv.issue_pair_code().await;
    let ag2 = srv.enroll(&code2, "wf3-w15-single-nic").await;
    let (mut ws2, _) = handshake_wifi(
        &srv,
        &ag2.agent_token,
        "wf3-w15-single-nic",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    // Agent 1 (2 NICs): dev_a1 & dev_b1 share wifi:wlan1; dev_c2 is on wifi:wlan2.
    send_env(
        &mut ws1,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                wd_device(
                    "wifi-a1",
                    models::ADAPTER_BROTHER_QL,
                    "Brother",
                    "QL-810W",
                    Some("SN-A1"),
                    "DIRECT-00001_QL-810W",
                    "02:00:00:00:95:01",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    true,
                    Some("wifi:wlan1"),
                ),
                wd_device(
                    "wifi-b1",
                    models::ADAPTER_BROTHER_TDRJ,
                    "Brother",
                    "RJ-4255WB",
                    Some("SN-B1"),
                    "DIRECT-00002_RJ-4255WB",
                    "02:00:00:00:95:02",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    Some("wifi:wlan1"),
                ),
                wd_device(
                    "wifi-c2",
                    models::ADAPTER_BROTHER_RASTER,
                    "Brother",
                    "PT-P950NW",
                    Some("SN-C2"),
                    "DIRECT-00003_PT-P950NW",
                    "02:00:00:00:95:03",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    true,
                    Some("wifi:wlan2"),
                ),
            ],
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .is_wifi_direct_connected(&ag1.agent_id, "wifi-a1")
            && srv
                .state
                .agents
                .is_wifi_direct_connected(&ag1.agent_id, "wifi-c2")
    })
    .await;

    // Agent 2 (1 NIC): dev_x on wifi:wlan1 connected=true (must stay unaffected by Agent 1).
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![wd_device(
                "wifi-x",
                models::ADAPTER_BROTHER_QL,
                "Brother",
                "QL-810W",
                Some("SN-X1"),
                "DIRECT-00004_QL-810W",
                "02:00:00:00:95:04",
                IdentificationConfidence::Confirmed,
                WifiCredentialState::Configured,
                true,
                Some("wifi:wlan1"),
            )],
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .is_wifi_direct_connected(&ag2.agent_id, "wifi-x")
    })
    .await;

    // 1. Mark wifi-b1 connected on wifi:wlan1 -> wifi-a1 (same NIC) becomes disconnected,
    //    wifi-c2 (different NIC wifi:wlan2) and ag2/wifi-x (other agent) remain connected.
    srv.state.agents.update_wifi_direct_credential_state(
        &ag1.agent_id,
        "wifi-b1",
        WifiCredentialState::Configured,
        Some(true),
    );
    assert!(
        srv.state
            .agents
            .is_wifi_direct_connected(&ag1.agent_id, "wifi-b1")
    );
    assert!(
        !srv.state
            .agents
            .is_wifi_direct_connected(&ag1.agent_id, "wifi-a1"),
        "peer on same adapter_id must be marked disconnected"
    );
    assert!(
        srv.state
            .agents
            .is_wifi_direct_connected(&ag1.agent_id, "wifi-c2"),
        "device on different adapter_id must remain connected"
    );
    assert!(
        srv.state
            .agents
            .is_wifi_direct_connected(&ag2.agent_id, "wifi-x"),
        "device on different agent must remain connected"
    );

    // 1b. The agent switches the adapter on its own (a print job) and only reports the newly
    //     connected device: the peer on the same adapter is marked disconnected as well.
    send_env(
        &mut ws1,
        None,
        MessageBody::AgentDeviceEvent(lp_agent_proto::AgentDeviceEvent {
            kind: lp_agent_proto::DeviceEventKind::Updated,
            transport: TransportKind::WifiDirect,
            device_key: "wifi-a1".into(),
            device: Some(wd_device(
                "wifi-a1",
                models::ADAPTER_BROTHER_QL,
                "Brother",
                "QL-810W",
                Some("SN-A1"),
                "DIRECT-00001_QL-810W",
                "02:00:00:00:95:01",
                IdentificationConfidence::Confirmed,
                WifiCredentialState::Configured,
                true,
                Some("wifi:wlan1"),
            )),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .is_wifi_direct_connected(&ag1.agent_id, "wifi-a1")
            && !srv
                .state
                .agents
                .is_wifi_direct_connected(&ag1.agent_id, "wifi-b1")
    })
    .await;
    assert!(
        srv.state
            .agents
            .is_wifi_direct_connected(&ag1.agent_id, "wifi-c2"),
        "device on different adapter_id must remain connected"
    );

    // 2. When both devices have empty adapter_id (None), treat as single Wi-Fi Direct NIC.
    let (_, code3) = srv.issue_pair_code().await;
    let ag3 = srv.enroll(&code3, "wf3-w15-empty-aid").await;
    let (mut ws3, _) = handshake_wifi(
        &srv,
        &ag3.agent_token,
        "wf3-w15-empty-aid",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        None,
    )
    .await;
    send_env(
        &mut ws3,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                wd_device(
                    "wifi-n1",
                    models::ADAPTER_BROTHER_QL,
                    "Brother",
                    "QL-810W",
                    Some("SN-N1"),
                    "DIRECT-00005_QL-810W",
                    "02:00:00:00:95:05",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    true,
                    None,
                ),
                wd_device(
                    "wifi-n2",
                    models::ADAPTER_BROTHER_TDRJ,
                    "Brother",
                    "RJ-4255WB",
                    Some("SN-N2"),
                    "DIRECT-00006_RJ-4255WB",
                    "02:00:00:00:95:06",
                    IdentificationConfidence::Confirmed,
                    WifiCredentialState::Configured,
                    false,
                    None,
                ),
            ],
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .is_wifi_direct_connected(&ag3.agent_id, "wifi-n1")
    })
    .await;
    srv.state.agents.update_wifi_direct_credential_state(
        &ag3.agent_id,
        "wifi-n2",
        WifiCredentialState::Configured,
        Some(true),
    );
    assert!(
        srv.state
            .agents
            .is_wifi_direct_connected(&ag3.agent_id, "wifi-n2")
    );
    assert!(
        !srv.state
            .agents
            .is_wifi_direct_connected(&ag3.agent_id, "wifi-n1"),
        "peers with both adapter_id empty must be treated as single NIC"
    );

    // 3. Brand-new credential verification on single-NIC agent 2 marks previously connected
    //    wifi-x as disconnected even when the new device was not yet in session.devices.
    let add_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", ag2.agent_id),
        Some(json!({
            "ssid": "Brother VC-500W 9507",
            "password": "",
        })),
    );
    let add_ws = async {
        loop {
            let env = recv_env(&mut ws2).await;
            match env.payload {
                MessageBody::DeviceProbe(preq) => {
                    send_env(
                        &mut ws2,
                        env.req_id,
                        MessageBody::DeviceProbeResult(lp_agent_proto::DeviceProbeResult {
                            device_key: preq.device_key,
                            ok: false,
                            error_code: Some(lp_agent_proto::ErrorCode::DeviceNotFound),
                            error_message: None,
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
                }
                MessageBody::WifiSetCredential(req) => {
                    send_env(
                        &mut ws2,
                        env.req_id,
                        MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                            device_key: req.device_key,
                            ok: true,
                            credential_state: Some(WifiCredentialState::NotRequired),
                            verified_model: Some("VC-500W".into()),
                            verified_serial: Some("SN-VC-9507".into()),
                            error_code: None,
                            error_message: None,
                        }),
                    )
                    .await;
                    break;
                }
                other => panic!("expected WifiSetCredential, got {other:?}"),
            }
        }
    };
    let ((sc, body), ()) = tokio::join!(add_http, add_ws);
    assert_eq!(sc, StatusCode::CREATED, "{body}");
    let new_key = body["device_key"].as_str().unwrap();
    assert!(
        srv.state
            .agents
            .is_wifi_direct_connected(&ag2.agent_id, new_key)
    );
    assert!(
        !srv.state
            .agents
            .is_wifi_direct_connected(&ag2.agent_id, "wifi-x"),
        "connecting new manual device on single-NIC agent must disconnect previous peer"
    );
}
