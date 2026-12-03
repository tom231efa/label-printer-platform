//! End-to-end platform identity conflict tests for Blocker 6:
//! Same `device_key` reporting a different model/adapter or serial must NOT bind to the existing
//! printer/preferences; the old printer is marked offline and the incoming device stays unregistered
//! (`printer_id: null`).

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env};
use lp_agent_proto::{
    AgentHello, AgentInventory, AgentSelectionSnapshot, AgentSelectionState,
    IdentificationConfidence, MessageBody, RawStatusFormat, ReportedDevice, SelectedDeviceRef,
    TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;

fn usb_device(
    key: &str,
    adapter: &str,
    model: &str,
    pid: u16,
    serial: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid: Some(pid),
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: Some(model.into()),
        serial: serial.map(str::to_owned),
        port_path: Some("1-1".into()),
        adapter_id: None,
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: Some(adapter.into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

async fn wait_until<F, Fut>(mut f: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("condition not met before timeout");
}

#[tokio::test]
async fn b6_platform_rejects_same_device_key_with_different_model_or_serial() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b6-host").await;
    let mut ws = srv.connect_ws(&enrolled.agent_token).await;

    // Path-based USB key (no serial in key) so hardware replacement on the same port reuses key.
    let shared_key = "04f9-2086-path-1-1";
    let sel = AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
        TransportKind::Usb,
        shared_key,
    )]);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.5.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "b6-host".into(),
            transports: vec![TransportKind::Usb],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws).await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 1,
            selection: sel,
            pending_cancellations: vec![],
        }),
    )
    .await;

    // 1. Register original PT-P950NW with serial SN-ORIG.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                shared_key,
                "brother_raster",
                "PT-P950NW",
                0x2086,
                Some("SN-ORIG"),
            )],
        }),
    )
    .await;
    let env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(req) = env.payload else {
        panic!("expected DeviceProbe, got {:?}", env.payload);
    };
    let raw = brother_status_32b(0x70, 24, 1);
    send_env(
        &mut ws,
        env.req_id,
        ok_probe_result(
            req.device_key,
            &raw,
            RawStatusFormat::Brother32b,
            "PT-P950NW",
            Some((0x30, 0x70)),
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
    let orig_printer = srv.state.store.printers().unwrap().pop().unwrap();
    assert_eq!(orig_printer.config.model, "PT-P950NW");

    // 2. Same device_key now reports a DIFFERENT model/adapter (QL-810W / brother_ql).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                shared_key,
                "brother_ql",
                "QL-810W",
                0x209B,
                Some("SN-ORIG"),
            )],
        }),
    )
    .await;

    wait_until(|| async {
        srv.state
            .store
            .printer(&orig_printer.id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;
    let old_after_model = srv.state.store.printer(&orig_printer.id).unwrap().unwrap();
    assert_eq!(old_after_model.config.model, "PT-P950NW");
    assert_eq!(srv.state.store.printers().unwrap().len(), 1);

    let (_, agents_json) = srv.admin(Method::GET, "/api/agents", None).await;
    let dev_row = &agents_json["items"][0]["devices"][0];
    assert!(
        dev_row["printer_id"].is_null(),
        "conflicting model on same device_key must show printer_id=null, got {dev_row}"
    );

    // Manual registration attempting to overwrite/reuse the conflicting endpoint must fail 409.
    let (reg_status, _) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/devices/register", enrolled.agent_id),
            Some(json!({
                "device_key": shared_key,
                "transport": "usb",
                "adapter": "brother_ql",
                "model": "QL-810W"
            })),
        )
        .await;
    assert_eq!(reg_status, StatusCode::CONFLICT);

    // 3. Same device_key reports same model PT-P950NW, but DIFFERENT serial SN-SPOOF!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(
                shared_key,
                "brother_raster",
                "PT-P950NW",
                0x2086,
                Some("SN-SPOOF"),
            )],
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let old_after_serial = srv.state.store.printer(&orig_printer.id).unwrap().unwrap();
    assert_eq!(
        old_after_serial.status, "offline",
        "different serial on same device_key must NOT bring old printer online"
    );
    let (_, agents_json2) = srv.admin(Method::GET, "/api/agents", None).await;
    let dev_row2 = &agents_json2["items"][0]["devices"][0];
    assert!(
        dev_row2["printer_id"].is_null(),
        "conflicting serial on same device_key must stay unregistered (printer_id=null), got {dev_row2}"
    );

    // 4. Review Blocker 3 exact repro:
    //    - Channel online display MUST report `online: false` while a different-serial device
    //      occupies `shared_key`.
    //    - Manual `POST /api/printers/{id}/probe` MUST send ZERO RPCs to the agent, keep the old
    //      printer `offline` ("设备身份不匹配"), and never return it to `ready`.
    let (_, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    let p_view = plist
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_str() == Some(orig_printer.id.as_str()))
        .expect("old printer must remain listed");
    assert_eq!(
        p_view["agent_channels"][0]["online"], false,
        "conflicting same-key device must show channel unavailable (online=false): {p_view}"
    );

    let (probe_status, probe_body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{}/probe", orig_printer.id),
            None,
        )
        .await;
    assert_eq!(probe_status, StatusCode::OK, "{probe_body}");
    assert_eq!(
        probe_body["status"], "offline",
        "manual probe on identity-conflicting key must NOT return printer to ready: {probe_body}"
    );
    assert_eq!(
        probe_body["last_error"], "设备身份不匹配",
        "manual probe must report identity mismatch: {probe_body}"
    );

    // Confirm ZERO RPC frames were sent to the agent during the blocked manual probe!
    let ws_frame = tokio::time::timeout(
        Duration::from_millis(200),
        futures_util::StreamExt::next(&mut ws),
    )
    .await;
    assert!(
        ws_frame.is_err(),
        "platform MUST send zero RPCs when channel identity does not match printer, got {ws_frame:?}"
    );

    // Confirm direct transport print dispatch is also blocked with zero RPCs sent.
    let old_printer_now = srv.state.store.printer(&orig_printer.id).unwrap().unwrap();
    let resolve_err =
        label_printer_platform::agent::channels::resolve_channel(&srv.state, &old_printer_now)
            .expect_err("resolve_channel must fail closed on identity mismatch");
    assert!(
        resolve_err.to_string().contains("设备身份不匹配"),
        "unexpected resolve_channel error: {resolve_err}"
    );
}
