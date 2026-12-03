//! Print-pool, split-batch, and dynamic multi-copy capacity awareness tests for agent concurrency.

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{
    AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env, test_png_b64,
    wait_until,
};
use lp_agent_proto::{
    AdapterCapability, AgentCapabilities, AgentHello, AgentInventory, IdentificationConfidence,
    MessageBody, RawStatusFormat, ReportedDevice, TransportCapability, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn bt_device(mac_key: &str, adapter_id: Option<&str>) -> ReportedDevice {
    ReportedDevice {
        device_key: mac_key.into(),
        transport: TransportKind::BtClassic,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: None,
        port_path: Some(mac_key.into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some("PT-P710BT".into()),
        adapter: Some("brother_raster".into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: adapter_id.map(str::to_owned),
        wifi_direct: None,
    }
}

fn usb_device(key: &str, serial: &str) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid: Some(0x209D),
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: Some("PT-P710BT".into()),
        serial: Some(serial.into()),
        port_path: Some("1-1".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some("PT-P710BT".into()),
        adapter: Some("brother_raster".into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: None,
        wifi_direct: None,
    }
}

fn caps_with_bt_adapters(adapters: &[&str]) -> AgentCapabilities {
    AgentCapabilities {
        total_max_concurrent: Some(8),
        transports: vec![
            TransportCapability {
                transport: TransportKind::Usb,
                max_concurrent: None,
                adapters: Vec::new(),
            },
            TransportCapability {
                transport: TransportKind::BtClassic,
                max_concurrent: Some(adapters.len() as u32),
                adapters: adapters
                    .iter()
                    .map(|id| AdapterCapability {
                        adapter_id: (*id).to_owned(),
                        max_concurrent: Some(1),
                    })
                    .collect(),
            },
        ],
        wifi_direct_status: None,
    }
}

async fn handshake_with_caps(
    srv: &AgentTestServer,
    token: &str,
    hostname: &str,
    capabilities: Option<AgentCapabilities>,
) -> harness::WsClient {
    let mut ws = srv.connect_ws(token).await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.3.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: hostname.into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities,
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

async fn answer_probes(ws: &mut harness::WsClient, count: usize) {
    let raw = brother_status_32b(0x76, 12, 1);
    for _ in 0..count {
        let env = recv_env(ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
                send_env(
                    ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &raw,
                        RawStatusFormat::Brother32b,
                        "PT-P710BT",
                        Some((0x30, 0x76)),
                    ),
                )
                .await;
            }
            other => panic!("expected DeviceProbe, got {other:?}"),
        }
    }
}

fn find_printer_by_key<'a>(items: &'a [Value], key_fragment: &str) -> &'a Value {
    items
        .iter()
        .find(|p| {
            p["endpoint"]
                .as_str()
                .is_some_and(|e| e.contains(key_fragment))
        })
        .unwrap_or_else(|| panic!("printer containing {key_fragment} not found in {items:?}"))
}

#[tokio::test]
async fn print_pool_split_dynamic_and_single_selection_respect_agent_concurrency_caps() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "pool-host").await;
    let mut ws = handshake_with_caps(
        &srv,
        &enrolled.agent_token,
        "pool-host",
        Some(caps_with_bt_adapters(&["hci0"])),
    )
    .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device("020000003001", Some("hci0")),
                bt_device("020000003002", Some("hci0")),
                usb_device("04f9-209d-sn-POOLUSB", "POOLUSB"),
            ],
        }),
    )
    .await;
    answer_probes(&mut ws, 3).await;
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 3 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let (_, p_resp) = srv.admin(Method::GET, "/api/printers", None).await;
    let p_items = p_resp.as_array().unwrap();
    let bt1 = find_printer_by_key(p_items, "020000003001")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let bt2 = find_printer_by_key(p_items, "020000003002")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let usb1 = find_printer_by_key(p_items, "04f9-209d-sn-POOLUSB")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let page = test_png_b64(120, 70);

    // 1. Two BT printers on one cap=1 adapter: static split collapses to 1 segment.
    let (code, prev_bt_split) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": bt1,
                "candidate_printer_ids": [bt2],
                "pages_base64": [&page, &page],
                "copies": 1,
                "split": true,
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{prev_bt_split}");
    assert_eq!(prev_bt_split["split_plan"]["split_active"], false);
    assert_eq!(
        prev_bt_split["split_plan"]["segments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 2. Two BT printers on one cap=1 adapter: multi-copy dynamic auto_distribute collapses to false.
    let (code, prev_bt_dyn) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": bt1,
                "candidate_printer_ids": [bt2],
                "pages_base64": [&page],
                "copies": 4,
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{prev_bt_dyn}");
    assert_eq!(prev_bt_dyn["auto_distribute"], false);

    let (code, submit_bt_dyn) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": bt1,
                "name": "Pool BT Cap1 Dyn",
                "pages_base64": [&page],
                "copies": 4,
                "dispatch_mode": "pool",
                "candidate_targets": prev_bt_dyn["scheduling"]["targets"],
                "settings": prev_bt_dyn["effective_settings"],
                "media_signature": prev_bt_dyn["media_signature"],
                "target_fingerprint": prev_bt_dyn["target_fingerprint"],
                "idempotency_key": "pool-bt-cap1-dyn-1",
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{submit_bt_dyn}");
    assert!(submit_bt_dyn["batch"].is_null());
    // Cancel the queued single job so subsequent load-balanced split previews start with empty queues.
    let queued_id = submit_bt_dyn["job"]["id"].as_str().unwrap();
    let (cancel_code, _) = srv
        .admin(Method::POST, format!("/api/jobs/{queued_id}/cancel"), None)
        .await;
    assert_eq!(cancel_code, StatusCode::OK);

    // 3. BT + USB on same agent: parallel capacity = 2 -> split stays active with 2 segments!
    let (code, prev_mixed) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": bt1,
                "candidate_printer_ids": [usb1],
                "pages_base64": [&page, &page],
                "copies": 1,
                "split": true,
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{prev_mixed}");
    assert_eq!(prev_mixed["split_plan"]["split_active"], true);
    assert_eq!(
        prev_mixed["split_plan"]["segments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // 4. Single-job pool prefers idle USB1 over agent_busy BT2 while BT1 occupies hci0.
    let _hold_bt1 = srv
        .state
        .agents
        .try_acquire_slot(
            &enrolled.agent_id,
            label_printer_platform::agent::concurrency::LeaseKind::PrintJob,
            Some(&bt1),
            "020000003001",
            TransportKind::BtClassic,
            Some("hci0"),
        )
        .unwrap();
    let (code, prev_single) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": bt2,
                "candidate_printer_ids": [usb1],
                "pages_base64": [&page],
                "copies": 1,
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{prev_single}");
    assert_eq!(prev_single["scheduling"]["selected_printer_id"], usb1);
    drop(_hold_bt1);

    // 5. Dynamic capability update to 2 BT adapters (hci0 + hci1) unlocks 2-way BT split!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentCapabilities(caps_with_bt_adapters(&["hci0", "hci1"])),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device("020000003001", Some("hci0")),
                bt_device("020000003002", Some("hci1")),
                usb_device("04f9-209d-sn-POOLUSB", "POOLUSB"),
            ],
        }),
    )
    .await;
    wait_until(|| async {
        let (_, a) = srv.admin(Method::GET, "/api/agents", None).await;
        a["items"][0]["capacity"]["transports"]
            .as_array()
            .and_then(|arr| arr.iter().find(|t| t["transport"] == "bt_classic"))
            .is_some_and(|t| t["limit"] == 2)
    })
    .await;

    let (code, prev_dual_bt) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": bt1,
                "candidate_printer_ids": [bt2],
                "pages_base64": [&page, &page],
                "copies": 1,
                "split": true,
            })),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{prev_dual_bt}");
    assert_eq!(prev_dual_bt["split_plan"]["split_active"], true);
    assert_eq!(
        prev_dual_bt["split_plan"]["segments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
