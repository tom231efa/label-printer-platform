//! Regression integration tests for WF3 Wi-Fi Direct registration flows (W-05 race conditions and
//! W-03 passwordless / factory-default credential submission).

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use harness::{AgentTestServer, recv_env, send_env, wait_until};
use label_printer_platform::models;
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, DeviceEventKind, DeviceProbeResult, ErrorCode,
    IdentificationConfidence, MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, TransportKind,
    WifiCredentialState, WifiDirectHostStatus, WifiSetCredentialResult,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use wd::{handshake_wifi, usb_reported, wd_device, wifi_caps};

#[derive(Debug, PartialEq, Eq)]
struct CredentialVerifyOutcome {
    status: StatusCode,
    created: bool,
    response_name: String,
    db_name: String,
    db_count: usize,
    adapter_id: Option<String>,
    bssid: Option<String>,
    signal_percent: Option<u8>,
    connected: bool,
    credential_state: WifiCredentialState,
}

async fn run_credential_verify_race(event_before_result: bool) -> CredentialVerifyOutcome {
    let srv = AgentTestServer::start(false).await;
    let (_, pair_code) = srv.issue_pair_code().await;
    let host = if event_before_result {
        "wf3-w05-event-first"
    } else {
        "wf3-w05-result-first"
    };
    let enrolled = srv.enroll(&pair_code, host).await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        host,
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({
            "ssid": "WarehouseCustomAP",
            "password": "SynthManualSecret01",
            "adapter": "brother_ql",
            "model": "QL-810W",
        })),
    );

    let ws_flow = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        let key = req.device_key.clone();
        let mut confirmed_dev = wd_device(
            &key,
            models::ADAPTER_BROTHER_QL,
            "Brother",
            "QL-810W",
            Some("SN-W05-MANUAL"),
            "WarehouseCustomAP",
            "02:00:00:00:55:01",
            IdentificationConfidence::Confirmed,
            WifiCredentialState::Configured,
            true,
            Some("wifi:wlan1"),
        );
        if let Some(meta) = confirmed_dev.wifi_direct.as_mut() {
            meta.signal_percent = Some(88);
            meta.custom_ssid = true;
        }
        let updated_ev = MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            transport: TransportKind::WifiDirect,
            device_key: key.clone(),
            device: Some(confirmed_dev),
        });
        let cred_res = MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
            device_key: key.clone(),
            ok: true,
            credential_state: Some(WifiCredentialState::Configured),
            verified_model: Some("QL-810W".into()),
            verified_serial: Some("SN-W05-MANUAL".into()),
            error_code: None,
            error_message: None,
        });

        if event_before_result {
            // Simulate Updated arriving and auto-registering before WifiSetCredentialResult.
            send_env(&mut ws, None, updated_ev).await;
            wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
            send_env(&mut ws, env.req_id, cred_res).await;
        } else {
            send_env(&mut ws, env.req_id, cred_res).await;
            // Wait until HTTP created the printer, then send Updated in reverse order.
            wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
            send_env(&mut ws, None, updated_ev).await;
        }
        key
    };

    let ((sc, body), device_key) = tokio::join!(http, ws_flow);
    // Drain any background probe triggered by Updated so session reaches steady state.
    wait_until(|| async {
        srv.state
            .agents
            .reported_device(&enrolled.agent_id, TransportKind::WifiDirect, &device_key)
            .is_some_and(|d| d.adapter_id.as_deref() == Some("wifi:wlan1") || event_before_result)
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let reported = srv
        .state
        .agents
        .reported_device(&enrolled.agent_id, TransportKind::WifiDirect, &device_key)
        .unwrap();
    let meta = reported.wifi_direct.unwrap();

    CredentialVerifyOutcome {
        status: sc,
        created: body["created"].as_bool().unwrap_or(false),
        response_name: body["printer"]["name"].as_str().unwrap_or("").to_owned(),
        db_name: printers[0].config.name.clone(),
        db_count: printers.len(),
        adapter_id: reported.adapter_id,
        bssid: meta.bssid,
        signal_percent: meta.signal_percent,
        connected: meta.connected,
        credential_state: meta.credential_state,
    }
}

#[tokio::test]
async fn w05_credential_verify_both_event_orders_produce_identical_final_state() {
    let event_first = run_credential_verify_race(true).await;
    let result_first = run_credential_verify_race(false).await;

    assert_eq!(event_first.status, StatusCode::CREATED);
    assert!(event_first.created);
    assert!(!event_first.response_name.is_empty());
    assert_eq!(event_first.response_name, event_first.db_name);
    assert_eq!(event_first.db_count, 1);
    assert_eq!(event_first.adapter_id.as_deref(), Some("wifi:wlan1"));
    assert_eq!(event_first.bssid.as_deref(), Some("02:00:00:00:55:01"));
    assert_eq!(event_first.signal_percent, Some(88));
    assert!(event_first.connected);
    assert_eq!(
        event_first.credential_state,
        WifiCredentialState::Configured
    );

    assert_eq!(
        event_first, result_first,
        "event-before-result and result-before-event must converge to identical final state"
    );
}

#[tokio::test]
async fn w05_candidate_first_registration_vs_existing_and_usb_merge() {
    let srv = AgentTestServer::start(false).await;
    let (_, pair_code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&pair_code, "wf3-w05-cand").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wf3-w05-cand",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    // Seed one Candidate Wi-Fi Direct device (no adapter_id yet) and one Confirmed USB printer.
    let cand = wd_device(
        "wifi-020000005502",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-810W",
        None,
        "DIRECT-5502_QL-810W",
        "02:00:00:00:55:02",
        IdentificationConfidence::Candidate,
        WifiCredentialState::Required,
        false,
        None,
    );
    let usb_peer = usb_reported(
        "04f9-2085-sn-merge",
        0x04f9,
        0x2085,
        models::ADAPTER_BROTHER_RASTER,
        "Brother",
        "PT-P950NW",
        "SN-MERGE-950",
    );
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![cand, usb_peer],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;

    // 1. First credential verification of Candidate QL-810W where Updated arrives BEFORE Result:
    //    must return 201 Created (created=true) and retain adapter_id from Updated.
    let first_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({
            "device_key": "wifi-020000005502",
            "password": "SynthFirstPass001",
        })),
    );
    let first_ws = async {
        loop {
            let env = recv_env(&mut ws).await;
            match env.payload {
                MessageBody::DeviceProbe(preq) => {
                    send_env(
                        &mut ws,
                        env.req_id,
                        MessageBody::DeviceProbeResult(DeviceProbeResult {
                            device_key: preq.device_key,
                            ok: false,
                            error_code: Some(ErrorCode::DeviceNotFound),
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
                    let confirmed = wd_device(
                        &req.device_key,
                        models::ADAPTER_BROTHER_QL,
                        "Brother",
                        "QL-810W",
                        Some("SN-QL810-5502"),
                        "DIRECT-5502_QL-810W",
                        "02:00:00:00:55:02",
                        IdentificationConfidence::Confirmed,
                        WifiCredentialState::Configured,
                        true,
                        Some("wifi:wlan1"),
                    );
                    send_env(
                        &mut ws,
                        None,
                        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
                            kind: DeviceEventKind::Updated,
                            transport: TransportKind::WifiDirect,
                            device_key: req.device_key.clone(),
                            device: Some(confirmed),
                        }),
                    )
                    .await;
                    wait_until(|| async { srv.state.store.printers().unwrap().len() == 2 }).await;
                    send_env(
                        &mut ws,
                        env.req_id,
                        MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                            device_key: req.device_key,
                            ok: true,
                            credential_state: Some(WifiCredentialState::Configured),
                            verified_model: Some("QL-810W".into()),
                            verified_serial: Some("SN-QL810-5502".into()),
                            error_code: None,
                            error_message: None,
                        }),
                    )
                    .await;
                    break;
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    };
    let ((sc, body), ()) = tokio::join!(first_http, first_ws);
    assert_eq!(sc, StatusCode::CREATED, "{body}");
    assert_eq!(body["created"], true);
    let rep = srv
        .state
        .agents
        .reported_device(
            &enrolled.agent_id,
            TransportKind::WifiDirect,
            "wifi-020000005502",
        )
        .unwrap();
    assert_eq!(rep.adapter_id.as_deref(), Some("wifi:wlan1"));

    // 2. Re-verifying the already registered printer must return 200 OK (created=false).
    let second_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({
            "device_key": "wifi-020000005502",
            "password": "SynthSecondPass02",
        })),
    );
    let second_ws = async {
        loop {
            let env = recv_env(&mut ws).await;
            match env.payload {
                MessageBody::DeviceProbe(preq) => {
                    send_env(
                        &mut ws,
                        env.req_id,
                        MessageBody::DeviceProbeResult(DeviceProbeResult {
                            device_key: preq.device_key,
                            ok: false,
                            error_code: Some(ErrorCode::DeviceNotFound),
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
                        &mut ws,
                        env.req_id,
                        MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                            device_key: req.device_key,
                            ok: true,
                            credential_state: Some(WifiCredentialState::Configured),
                            verified_model: Some("QL-810W".into()),
                            verified_serial: Some("SN-QL810-5502".into()),
                            error_code: None,
                            error_message: None,
                        }),
                    )
                    .await;
                    break;
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    };
    let ((sc, body), ()) = tokio::join!(second_http, second_ws);
    assert_eq!(sc, StatusCode::OK, "{body}");
    assert_eq!(body["created"], false);

    // 3. Verifying a Wi-Fi Direct channel that serial-merges into the pre-existing USB printer
    //    must return 200 OK (created=false), even when Updated arrives first.
    let merge_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({
            "ssid": "DIRECT-5503_PT-P950NW",
            "password": "SynthMergePass003",
        })),
    );
    let merge_ws = async {
        loop {
            let env = recv_env(&mut ws).await;
            match env.payload {
                MessageBody::DeviceProbe(preq) => {
                    send_env(
                        &mut ws,
                        env.req_id,
                        MessageBody::DeviceProbeResult(DeviceProbeResult {
                            device_key: preq.device_key,
                            ok: false,
                            error_code: Some(ErrorCode::DeviceNotFound),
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
                    let confirmed = wd_device(
                        &req.device_key,
                        models::ADAPTER_BROTHER_RASTER,
                        "Brother",
                        "PT-P950NW",
                        Some("SN-MERGE-950"),
                        "DIRECT-5503_PT-P950NW",
                        "02:00:00:00:55:03",
                        IdentificationConfidence::Confirmed,
                        WifiCredentialState::Configured,
                        true,
                        Some("wifi:wlan1"),
                    );
                    send_env(
                        &mut ws,
                        None,
                        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
                            kind: DeviceEventKind::Updated,
                            transport: TransportKind::WifiDirect,
                            device_key: req.device_key.clone(),
                            device: Some(confirmed),
                        }),
                    )
                    .await;
                    wait_until(|| async {
                        srv.state
                            .agents
                            .printer_id_for_channel(
                                &enrolled.agent_id,
                                TransportKind::WifiDirect,
                                &req.device_key,
                            )
                            .is_some()
                    })
                    .await;
                    send_env(
                        &mut ws,
                        env.req_id,
                        MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                            device_key: req.device_key,
                            ok: true,
                            credential_state: Some(WifiCredentialState::Configured),
                            verified_model: Some("PT-P950NW".into()),
                            verified_serial: Some("SN-MERGE-950".into()),
                            error_code: None,
                            error_message: None,
                        }),
                    )
                    .await;
                    break;
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    };
    let ((sc, body), ()) = tokio::join!(merge_http, merge_ws);
    assert_eq!(sc, StatusCode::OK, "{body}");
    assert_eq!(body["created"], false);
    assert_eq!(srv.state.store.printers().unwrap().len(), 2);
}

#[tokio::test]
async fn w03_set_credential_allows_empty_password_only_for_open_and_factory_default() {
    let srv = AgentTestServer::start(false).await;
    let (_, pair_code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&pair_code, "wf3-w03-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wf3-w03-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let open_vc = wd_device(
        "wifi-020000000301",
        models::ADAPTER_BROTHER_VC500W,
        "Brother",
        "VC-500W",
        None,
        "Brother VC-500W 0301",
        "02:00:00:00:03:01",
        IdentificationConfidence::Candidate,
        WifiCredentialState::NotRequired,
        false,
        Some("wifi:wlan1"),
    );
    let default_ql = wd_device(
        "wifi-020000000302",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-820NWB",
        None,
        "DIRECT-03021_QL-820NWB",
        "02:00:00:00:03:02",
        IdentificationConfidence::Candidate,
        WifiCredentialState::FactoryDefaultAvailable,
        false,
        Some("wifi:wlan1"),
    );
    let default_fail_pt = wd_device(
        "wifi-020000000303",
        models::ADAPTER_BROTHER_RASTER,
        "Brother",
        "PT-P950NW",
        None,
        "DIRECT-03031_PT-P950NW",
        "02:00:00:00:03:03",
        IdentificationConfidence::Candidate,
        WifiCredentialState::FactoryDefaultAvailable,
        false,
        Some("wifi:wlan1"),
    );
    let required_rj = wd_device(
        "wifi-020000000304",
        models::ADAPTER_BROTHER_TDRJ,
        "Brother",
        "RJ-4255WB",
        None,
        "DIRECT-03041_RJ-4255WB",
        "02:00:00:00:03:04",
        IdentificationConfidence::Candidate,
        WifiCredentialState::Required,
        false,
        Some("wifi:wlan1"),
    );
    let configured_ql = wd_device(
        "wifi-020000000305",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-810W",
        Some("SN-CFG-0305"),
        "DIRECT-03051_QL-810W",
        "02:00:00:00:03:05",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                open_vc,
                default_ql,
                default_fail_pt,
                required_rj,
                configured_ql,
            ],
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .reported_device(
                &enrolled.agent_id,
                TransportKind::WifiDirect,
                "wifi-020000000305",
            )
            .is_some()
    })
    .await;

    // 1. NotRequired (VC-500W) without password -> succeeds and creates printer.
    let vc_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000000301" })),
    );
    let vc_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        assert!(req.password.is_empty());
        assert!(req.verify);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: true,
                credential_state: Some(WifiCredentialState::NotRequired),
                verified_model: Some("VC-500W".into()),
                verified_serial: Some("SN-VC-0301".into()),
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((sc, body), ()) = tokio::join!(vc_http, vc_ws);
    assert_eq!(sc, StatusCode::CREATED, "{body}");
    assert_eq!(body["created"], true);
    assert_eq!(body["printer"]["model"], "VC-500W");

    // 2. FactoryDefaultAvailable (QL-820NWB) without password -> succeeds and creates printer.
    let ql_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000000302" })),
    );
    let ql_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        assert!(req.password.is_empty());
        assert!(req.verify);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: true,
                credential_state: Some(WifiCredentialState::FactoryDefaultAvailable),
                verified_model: Some("QL-820NWB".into()),
                verified_serial: Some("SN-QL820-0302".into()),
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((sc, body), ()) = tokio::join!(ql_http, ql_ws);
    assert_eq!(sc, StatusCode::CREATED, "{body}");
    assert_eq!(body["created"], true);
    assert_eq!(body["printer"]["model"], "QL-820NWB");

    // 3. FactoryDefaultAvailable fails once -> AuthFailed -> subsequent empty-password call rejected.
    let fail_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000000303", "password": "" })),
    );
    let fail_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        assert!(req.password.is_empty());
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: false,
                credential_state: Some(WifiCredentialState::AuthFailed),
                verified_model: None,
                verified_serial: None,
                error_code: Some(ErrorCode::WifiAuthFailed),
                error_message: None,
            }),
        )
        .await;
    };
    let ((sc, body), ()) = tokio::join!(fail_http, fail_ws);
    assert_eq!(sc, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "连接密码错误");
    assert_eq!(
        srv.state
            .agents
            .reported_device(
                &enrolled.agent_id,
                TransportKind::WifiDirect,
                "wifi-020000000303",
            )
            .and_then(|d| d.wifi_direct)
            .map(|m| m.credential_state),
        Some(WifiCredentialState::AuthFailed)
    );

    // Retrying empty password on AuthFailed, Required, and Configured must all be rejected with 400.
    for key in [
        "wifi-020000000303", // AuthFailed
        "wifi-020000000304", // Required
        "wifi-020000000305", // Configured
    ] {
        let (sc, body) = srv
            .admin(
                Method::POST,
                format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
                Some(json!({ "device_key": key })),
            )
            .await;
        assert_eq!(sc, StatusCode::BAD_REQUEST, "key={key}: {body}");
        assert_eq!(body["error"], "请输入设备连接密码", "key={key}");
    }
}
