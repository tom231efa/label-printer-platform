//! Platform-side end-to-end integration tests for local-agent Wi-Fi Direct lifecycle:
//! - Handshake feature negotiation (`supported_features` / `PlatformWelcome.features`) and dynamic
//!   `wifi_direct_status` updates via `agent.capabilities`
//! - Auto-registration of `Confirmed` devices, `Candidate` retention, offline-on-vanish without
//!   deletion, and AP return recovery without forcing a Wi-Fi switch
//! - Full-serial auto-merge (`Usb > BtClassic > WifiDirect > Ble`) and strict prohibition of
//!   SSID-suffix merging

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use harness::{AgentTestServer, epson_status_78b, ok_probe_result, recv_env, send_env, wait_until};
use label_printer_platform::{model::PrinterInput, models, protocol::brother_ql};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, DeviceEventKind, IdentificationConfidence, MessageBody,
    PROTOCOL_FEATURE_WIFI_DIRECT, RawStatusFormat, TransportKind, WifiCredentialState,
    WifiDirectHostStatus,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;
use wd::{assert_no_ws_message, bt_reported, handshake_wifi, usb_reported, wd_device, wifi_caps};

#[tokio::test]
async fn wifi_direct_handshake_negotiation_and_dynamic_capabilities() {
    let srv = AgentTestServer::start(false).await;

    // 1. Legacy agent omits `supported_features` -> empty `PlatformWelcome.features`, Wi-Fi routes rejected.
    let (_, code_legacy) = srv.issue_pair_code().await;
    let legacy = srv.enroll(&code_legacy, "legacy-host").await;
    let (_ws_legacy, welcome_legacy) =
        handshake_wifi(&srv, &legacy.agent_token, "legacy-host", vec![], None).await;
    assert!(welcome_legacy.features.is_empty());

    let (scan_code, scan_body) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/wifi-direct/scan", legacy.agent_id),
            None,
        )
        .await;
    assert_eq!(scan_code, StatusCode::CONFLICT, "{scan_body}");
    assert_eq!(scan_body["error"], "该代理不支持无线直连");

    // 2. Wi-Fi Direct-capable agent starting with NoDedicatedNic -> negotiated feature + status reported.
    let (_, code_new) = srv.issue_pair_code().await;
    let modern = srv.enroll(&code_new, "wd-host").await;
    let (mut ws_new, welcome_new) = handshake_wifi(
        &srv,
        &modern.agent_token,
        "wd-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::NoDedicatedNic, &[])),
    )
    .await;
    assert_eq!(welcome_new.features, vec![PROTOCOL_FEATURE_WIFI_DIRECT]);

    let (list_code, agents) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(list_code, StatusCode::OK);
    let items = agents["items"].as_array().unwrap();
    let legacy_row = items
        .iter()
        .find(|a| a["agent_id"] == legacy.agent_id)
        .unwrap();
    assert_eq!(legacy_row["features"], json!([]));
    assert!(legacy_row["wifi_direct_status"].is_null());

    let modern_row = items
        .iter()
        .find(|a| a["agent_id"] == modern.agent_id)
        .unwrap();
    assert_eq!(
        modern_row["features"],
        json!([PROTOCOL_FEATURE_WIFI_DIRECT])
    );
    assert_eq!(modern_row["wifi_direct_status"], "no_dedicated_nic");

    // 3. Hotplugging a USB Wi-Fi NIC updates capabilities dynamically to Ready (1 slot).
    send_env(
        &mut ws_new,
        None,
        MessageBody::AgentCapabilities(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;
    wait_until(|| async {
        let (_, body) = srv.admin(Method::GET, "/api/agents", None).await;
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["agent_id"] == modern.agent_id)
            .is_some_and(|a| a["wifi_direct_status"] == "ready")
    })
    .await;

    let (_, agents2) = srv.admin(Method::GET, "/api/agents", None).await;
    let modern_row2 = agents2["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent_id"] == modern.agent_id)
        .unwrap();
    let wd_cap = modern_row2["capacity"]["transports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["transport"] == "wifi_direct")
        .expect("wifi_direct transport capacity must be present");
    assert_eq!(wd_cap["limit"], 1);
    assert_eq!(wd_cap["adapters"][0]["adapter_id"], "wifi:wlan1");
}

#[tokio::test]
async fn wifi_direct_inventory_candidate_vanish_offline_and_return_without_switch() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "wd-inv-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-inv-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    let vc_confirmed = wd_device(
        "wifi-020000001001",
        models::ADAPTER_BROTHER_VC500W,
        "Brother",
        "VC-500W",
        Some("VC-WD-0001"),
        "Brother VC-500W 1001",
        "02:00:00:00:10:01",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::NotRequired,
        false,
        Some("wifi:wlan1"),
    );
    let ql_candidate = wd_device(
        "wifi-020000001002",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-810W",
        None,
        "DIRECT-12345_QL-810W",
        "02:00:00:00:10:02",
        IdentificationConfidence::Candidate,
        WifiCredentialState::Required,
        false,
        Some("wifi:wlan1"),
    );

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![vc_confirmed.clone(), ql_candidate],
        }),
    )
    .await;

    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
    assert_no_ws_message(&mut ws, Duration::from_millis(200)).await;

    let printers = srv.state.store.printers().unwrap();
    let vc_id = printers[0].id.clone();
    assert_eq!(printers[0].config.model, "VC-500W");
    assert_eq!(
        printers[0].config.endpoint,
        format!(
            "agent://{}/wifi_direct/wifi-020000001001",
            enrolled.agent_id
        )
    );

    // Candidate stays unregistered and visible in `/api/agents` for password setup.
    let (_, agents) = srv.admin(Method::GET, "/api/agents", None).await;
    let row = &agents["items"][0];
    assert_eq!(row["pending_device_count"], 1);
    let cand = row["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["device_key"] == "wifi-020000001002")
        .unwrap();
    assert!(cand["printer_id"].is_null());
    assert_eq!(cand["identification_confidence"], "candidate");
    assert_eq!(cand["wifi_direct"]["credential_state"], "required");
    assert_eq!(cand["wifi_direct"]["ssid"], "DIRECT-12345_QL-810W");

    // Vanish via empty inventory -> marked offline, NEVER deleted (unlike BT unpair).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory { devices: vec![] }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&vc_id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;
    assert_eq!(srv.state.store.printers().unwrap().len(), 1);

    // Reappear in scan range (`online: true, connected: false`) -> recovers without probing.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            transport: TransportKind::WifiDirect,
            device_key: "wifi-020000001001".into(),
            device: Some(vc_confirmed),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&vc_id)
            .unwrap()
            .is_some_and(|p| p.status != "offline")
    })
    .await;
    assert_no_ws_message(&mut ws, Duration::from_millis(200)).await;

    // Detached event also marks offline without deleting the printer record.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            transport: TransportKind::WifiDirect,
            device_key: "wifi-020000001001".into(),
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&vc_id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;
    assert_eq!(srv.state.store.printers().unwrap().len(), 1);
}

#[tokio::test]
async fn wifi_direct_serial_automerge_d4_priority_and_no_ssid_suffix_merge() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "wd-merge-host").await;
    let (mut ws, _) = handshake_wifi(
        &srv,
        &enrolled.agent_token,
        "wd-merge-host",
        vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        Some(wifi_caps(WifiDirectHostStatus::Ready, &["wifi:wlan1"])),
    )
    .await;

    // Pre-existing unplugged USB VC-500W printer in DB (serial encoded in endpoint key).
    let stored_vc = srv
        .state
        .store
        .add_printer(PrinterInput {
            name: "Stored-VC500W".into(),
            manufacturer: "Brother".into(),
            model: "VC-500W".into(),
            location: String::new(),
            adapter: models::ADAPTER_BROTHER_VC500W.into(),
            endpoint: format!("agent://{}/usb/04f9-20b0-sn-VC556677", enrolled.agent_id),
            web_url: None,
            media_width_mm: Some(50),
            enabled: true,
        })
        .unwrap();

    let ql_usb = usb_reported(
        "04f9-209d-sn-A1B2C3D4E5",
        0x04F9,
        0x209D,
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-820NWB",
        "A1B2C3D4E5",
    );
    let ql_bt = bt_reported(
        "02:00:00:00:20:01",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-820NWB",
        "A1B2C3D4E5",
    );
    let ql_wd = wd_device(
        "wifi-020000002002",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-820NWB",
        Some("A1B2C3D4E5"),
        "DIRECT-D4E5_QL-820NWB",
        "02:00:00:00:20:02",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );
    let vc_wd = wd_device(
        "wifi-020000002003",
        models::ADAPTER_BROTHER_VC500W,
        "Brother",
        "VC-500W",
        Some("VC556677"),
        "Brother VC-500W 6677",
        "02:00:00:00:20:03",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::NotRequired,
        false,
        Some("wifi:wlan1"),
    );
    let epson_usb = usb_reported(
        "04b8-0705-sn-LWZ5000SN12345",
        0x04B8,
        0x0705,
        models::ADAPTER_EPSON_LABELWORKS,
        "Epson",
        "LW-Z5000",
        "LWZ5000SN12345",
    );
    // Serial-less Epson Wi-Fi Direct whose SSID suffix happens to match USB serial's tail:
    // MUST stay a separate printer.
    let epson_wd = wd_device(
        "wifi-020000002004",
        models::ADAPTER_EPSON_LABELWORKS,
        "Epson",
        "LW-Z5000",
        None,
        "DIRECT-Z5000-12345",
        "02:00:00:00:20:04",
        IdentificationConfidence::Confirmed,
        WifiCredentialState::Configured,
        false,
        Some("wifi:wlan1"),
    );

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![ql_usb, ql_bt, ql_wd, vc_wd, epson_usb, epson_wd],
        }),
    )
    .await;

    // Answer the 2 USB auto-probes (QL-820NWB + LW-Z5000).
    let ql820 = &brother_ql::QL_820NWB;
    let mut raw_ql820 = vec![0u8; 32];
    raw_ql820[0] = 0x80;
    raw_ql820[1] = 0x20;
    raw_ql820[2] = 0x42;
    raw_ql820[3] = ql820.series_code;
    raw_ql820[4] = ql820.model_code;
    raw_ql820[5] = 0x30;
    raw_ql820[10] = 62;
    raw_ql820[11] = 0x0A;

    for _ in 0..2 {
        let env = recv_env(&mut ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected USB DeviceProbe, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::Usb);
        let reply = if req.model.as_deref() == Some("QL-820NWB") {
            ok_probe_result(
                req.device_key,
                &raw_ql820,
                RawStatusFormat::Brother32b,
                "QL-820NWB",
                Some((ql820.series_code, ql820.model_code)),
            )
        } else {
            ok_probe_result(
                req.device_key,
                &epson_status_78b(5, 0, 0, 0, 0),
                RawStatusFormat::EpsonBinary78b,
                "LW-Z5000",
                None,
            )
        };
        send_env(&mut ws, env.req_id, reply).await;
    }

    // Total printers = 4: stored_vc (merged), QL-820NWB (3 channels merged), Epson USB, Epson WD.
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 4 }).await;
    let (_, printers_resp) = srv.admin(Method::GET, "/api/printers", None).await;
    let plist = printers_resp.as_array().unwrap();
    assert_eq!(plist.len(), 4);

    // Stored unplugged USB VC-500W absorbed Wi-Fi Direct channel.
    let vc_view = plist.iter().find(|p| p["id"] == stored_vc.id).unwrap();
    assert_eq!(vc_view["active_transport"], "wifi_direct");
    assert!(
        vc_view["agent_channels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["transport"] == "wifi_direct" && c["active"] == true)
    );

    // Serial-less Epson LW-Z5000 remained 2 separate printers.
    let epson_count = plist.iter().filter(|p| p["model"] == "LW-Z5000").count();
    assert_eq!(
        epson_count, 2,
        "serial-less Epson Wi-Fi Direct must not merge by SSID suffix"
    );

    // QL-820NWB D4 priority: Usb > BtClassic > WifiDirect.
    let ql_view = plist.iter().find(|p| p["model"] == "QL-820NWB").unwrap();
    let ql_id = ql_view["id"].as_str().unwrap().to_owned();
    let chs: Vec<&str> = ql_view["agent_channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["transport"].as_str().unwrap())
        .collect();
    assert_eq!(chs, vec!["usb", "bt_classic", "wifi_direct"]);
    assert_eq!(ql_view["active_transport"], "usb");

    // Unplug USB -> falls back to bt_classic.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            transport: TransportKind::Usb,
            device_key: "04f9-209d-sn-A1B2C3D4E5".into(),
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        let (_, body) = srv.admin(Method::GET, "/api/printers", None).await;
        body.as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == ql_id)
            .is_some_and(|p| p["active_transport"] == "bt_classic")
    })
    .await;

    // Detach BT Classic -> falls back to wifi_direct.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            transport: TransportKind::BtClassic,
            device_key: "02:00:00:00:20:01".into(),
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        let (_, body) = srv.admin(Method::GET, "/api/printers", None).await;
        body.as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == ql_id)
            .is_some_and(|p| p["active_transport"] == "wifi_direct")
    })
    .await;
}
