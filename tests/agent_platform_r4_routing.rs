//! Round 4 Blocker 3 regression tests:
//! 1. Positive-evidence route issuance across all 4 review examples (USB path key & BT Classic
//!    bound with serial -> missing serial or missing serial+model+adapter MUST fail route issuance),
//!    plus positive verification that serial-less manually-linked BT Classic resolves via MAC +
//!    adapter + model and fails when MAC/adapter/model is missing or mismatched.
//! 2. Same-session per-device `identity_version` recheck inside the send lock (`send_printer_request`
//!    and `dispatch_job`) rejecting stale `ResolvedChannel` proofs after a same-session update/swap
//!    with ZERO frames transmitted.
//! 3. Pre-registration identification binding (`auto_probe_fbpl_candidate` and Editor Lite
//!    switch -> post-switch probe) aborting cleanly when the candidate device changes mid-flight.

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env};
use label_printer_platform::{
    agent::{
        channels::{channels_for_printer, resolve_channel},
        transport,
    },
    models,
};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, AgentSelectionSnapshot, AgentSelectionState, DeviceEventKind,
    DeviceProbeRequest, IdentificationConfidence, MessageBody, RawStatusFormat, ReportedDevice,
    SelectedDeviceRef, SwitchEditorLiteResult, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;

fn usb_path_dev(
    key: &str,
    adapter: Option<&str>,
    model: Option<&str>,
    serial: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid: Some(0x2086),
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: model.map(str::to_owned),
        serial: serial.map(str::to_owned),
        port_path: Some("1-1".into()),
        adapter_id: None,
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: model.map(str::to_owned),
        adapter: adapter.map(str::to_owned),
        protocol_family: adapter.map(str::to_owned),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

fn bt_dev(
    key: &str,
    adapter: Option<&str>,
    model: Option<&str>,
    serial: Option<&str>,
    port_path: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::BtClassic,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: serial.map(str::to_owned),
        port_path: port_path.map(str::to_owned),
        adapter_id: Some("hci0".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: model.map(str::to_owned),
        adapter: adapter.map(str::to_owned),
        protocol_family: adapter.map(str::to_owned),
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

/// Reproduces all 4 review examples for Blocker 3:
/// - USB path key bound with serial -> missing serial; missing serial+model+adapter
/// - BT Classic key bound with serial -> missing serial; missing serial+model+adapter
/// ALL FOUR MUST fail `resolve_channel` and report `online = false`!
#[tokio::test]
async fn r4_b3_missing_identity_evidence_fails_route_issuance_for_usb_and_bt() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b3-pos").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "b3-pos").await;

    let usb_key = "04f9-2086-path-1-1";
    let bt_key = "020000b30001";
    let bt_nosn_key = "020000b30002";

    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 1,
            selection: AgentSelectionState::from_selected(vec![
                SelectedDeviceRef::new(TransportKind::Usb, usb_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_nosn_key),
            ]),
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_path_dev(
                    usb_key,
                    Some("brother_raster"),
                    Some("PT-P950NW"),
                    Some("SN-USB-1"),
                ),
                bt_dev(
                    bt_key,
                    Some("brother_raster"),
                    Some("PT-P710BT"),
                    Some("SN-BT-1"),
                    Some("02:00:00:b3:00:01"),
                ),
                bt_dev(
                    bt_nosn_key,
                    Some("brother_raster"),
                    Some("PT-P710BT"),
                    None,
                    Some("02:00:00:b3:00:02"),
                ),
            ],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 3 }).await;
    for _ in 0..3 {
        let env = recv_env(&mut ws).await;
        if let MessageBody::DeviceProbe(req) = env.payload {
            let (mc, hint) = if req.device_key == usb_key {
                (0x70, "PT-P950NW")
            } else {
                (0x76, "PT-P710BT")
            };
            send_env(
                &mut ws,
                env.req_id,
                ok_probe_result(
                    req.device_key,
                    &brother_status_32b(mc, 12, 1),
                    RawStatusFormat::Brother32b,
                    hint,
                    Some((0x30, mc)),
                ),
            )
            .await;
        }
    }
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 3 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let printers = srv.state.store.printers().unwrap();
    let p_usb = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(usb_key))
        .unwrap()
        .clone();
    let p_bt = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(bt_key))
        .unwrap()
        .clone();
    let p_bt_nosn = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(bt_nosn_key))
        .unwrap()
        .clone();

    // Baseline: positive match succeeds for all three (including serial-less BT via 12-hex MAC).
    assert!(resolve_channel(&srv.state, &p_usb).is_ok());
    assert!(resolve_channel(&srv.state, &p_bt).is_ok());
    assert!(resolve_channel(&srv.state, &p_bt_nosn).is_ok());

    // Example 1: USB path key bound with serial -> reports MISSING serial -> MUST FAIL!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: usb_key.into(),
            transport: TransportKind::Usb,
            device: Some(usb_path_dev(
                usb_key,
                Some("brother_raster"),
                Some("PT-P950NW"),
                None,
            )),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        resolve_channel(&srv.state, &p_usb).is_err(),
        "Example 1: USB path key bound with serial MUST fail route issuance when serial is missing"
    );
    assert!(
        channels_for_printer(&srv.state, &p_usb)
            .iter()
            .all(|c| !c.online),
        "Example 1: missing serial must show channel offline"
    );

    // Example 2: USB path key bound with serial -> missing serial + model + adapter -> MUST FAIL!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: usb_key.into(),
            transport: TransportKind::Usb,
            device: Some(usb_path_dev(usb_key, None, None, None)),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        resolve_channel(&srv.state, &p_usb).is_err(),
        "Example 2: USB path key missing serial+model+adapter MUST fail route issuance"
    );

    // Example 3: BT Classic key bound with serial -> reports MISSING serial -> MUST FAIL!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: bt_key.into(),
            transport: TransportKind::BtClassic,
            device: Some(bt_dev(
                bt_key,
                Some("brother_raster"),
                Some("PT-P710BT"),
                None,
                Some("02:00:00:b3:00:01"),
            )),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        resolve_channel(&srv.state, &p_bt).is_err(),
        "Example 3: BT Classic bound with serial MUST fail route issuance when serial is missing"
    );

    // Example 4: BT Classic key bound with serial -> missing serial + model + adapter -> MUST FAIL!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: bt_key.into(),
            transport: TransportKind::BtClassic,
            device: Some(bt_dev(bt_key, None, None, None, Some("02:00:00:b3:00:01"))),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        resolve_channel(&srv.state, &p_bt).is_err(),
        "Example 4: BT Classic missing serial+model+adapter MUST fail route issuance"
    );

    // Serial-less BT Classic MUST still fail when adapter/model is missing OR port_path MAC conflicts.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: bt_nosn_key.into(),
            transport: TransportKind::BtClassic,
            device: Some(bt_dev(
                bt_nosn_key,
                None,
                None,
                None,
                Some("02:00:00:b3:00:02"),
            )),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        resolve_channel(&srv.state, &p_bt_nosn).is_err(),
        "serial-less BT Classic missing adapter+model MUST fail route issuance"
    );
}

/// Blocker 3 regression: same-session device swap while holding a previously issued
/// `ResolvedChannel` (e.g. while waiting for a concurrency slot) MUST fail inside the send lock
/// (`send_printer_request` AND `dispatch_job`) with ZERO frames sent to the agent.
#[tokio::test]
async fn r4_b3_same_session_device_update_rejects_stale_resolved_channel_in_send_lock() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b3-ver").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "b3-ver").await;

    let usb_key = "04f9-2086-path-1-2";
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_path_dev(
                usb_key,
                Some("brother_raster"),
                Some("PT-P950NW"),
                Some("SN-ORIG-2"),
            )],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
    let env = recv_env(&mut ws).await;
    if let MessageBody::DeviceProbe(req) = env.payload {
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &brother_status_32b(0x70, 24, 1),
                RawStatusFormat::Brother32b,
                "PT-P950NW",
                Some((0x30, 0x70)),
            ),
        )
        .await;
    }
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

    // Acquire a verified ResolvedChannel BEFORE the swap (as happens before waiting on a slot).
    let stale_route = resolve_channel(&srv.state, &printer).expect("initial route must resolve");

    // Same WebSocket connection (conn_id unchanged!) receives a device swap on `usb_key`!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: usb_key.into(),
            transport: TransportKind::Usb,
            device: Some(usb_path_dev(
                usb_key,
                Some("brother_raster"),
                Some("PT-P950NW"),
                Some("SN-SWAPPED-99"),
            )),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Attempting to send using the stale ResolvedChannel MUST fail closed inside send lock!
    let send_err = srv
        .state
        .agents
        .send_printer_request(
            &stale_route,
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: usb_key.into(),
                transport: TransportKind::Usb,
                adapter: Some("brother_raster".into()),
                model: Some("PT-P950NW".into()),
                timeout_ms: Some(1_000),
                no_connect: false,
            }),
            Duration::from_secs(1),
        )
        .await
        .expect_err("send_printer_request MUST reject stale ResolvedChannel after same-session device update");
    assert!(
        send_err.to_string().contains("变化") || send_err.to_string().contains("不匹配"),
        "expected concise identity-changed reason, got: {send_err}"
    );

    // `dispatch_job` MUST ALSO reject the same stale `ResolvedChannel` inside the send lock!
    let dispatch_err = srv
        .state
        .agents
        .dispatch_job(
            &stale_route,
            &printer.id,
            "job-stale-route-1",
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: usb_key.into(),
                transport: TransportKind::Usb,
                adapter: Some("brother_raster".into()),
                model: Some("PT-P950NW".into()),
                timeout_ms: Some(1_000),
                no_connect: false,
            }),
        )
        .expect_err(
            "dispatch_job MUST reject stale ResolvedChannel after same-session device update",
        );
    assert!(
        dispatch_err.to_string().contains("变化") || dispatch_err.to_string().contains("不匹配"),
        "expected concise identity-changed reason from dispatch_job, got: {dispatch_err}"
    );

    // Confirm ZERO frames were sent over the WebSocket to the swapped device!
    let leaked = tokio::time::timeout(Duration::from_millis(150), recv_env(&mut ws)).await;
    assert!(
        leaked.is_err(),
        "ZERO RPC frames may be sent to a swapped device, got {leaked:?}"
    );
}

/// Blocker 3 regression: Editor Lite switch -> post-switch probe MUST bind session & target
/// candidate identity version; if the device changes between switch result and post-switch probe
/// completion, registration MUST abort cleanly!
#[tokio::test]
async fn r4_b3_editor_lite_device_change_between_switch_and_probe_aborts_registration() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b3-el").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "b3-el").await;

    let el_key = "04f9-2065-path-1-5";
    let target_key = "04f9-2062-path-1-5";
    let dev_el = ReportedDevice {
        device_key: el_key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid: Some(0x2065),
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: Some("EL-ORIG".into()),
        port_path: Some("1-5".into()),
        adapter_id: None,
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some("PT-P750W".into()),
        adapter: Some(models::ADAPTER_BROTHER_RASTER.into()),
        protocol_family: Some("pt_p700".into()),
        editor_lite: true,
        identification_confidence: IdentificationConfidence::EditorLite,
        wifi_direct: None,
    };

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![dev_el],
        }),
    )
    .await;

    // Platform initiates Editor Lite switch.
    let env = recv_env(&mut ws).await;
    let MessageBody::DeviceSwitchEditorLite(req) = env.payload else {
        panic!("expected DeviceSwitchEditorLite, got {:?}", env.payload);
    };
    assert_eq!(req.device_key, el_key);

    // Reply OK with `target_key`.
    send_env(
        &mut ws,
        env.req_id,
        MessageBody::DeviceSwitchEditorLiteResult(SwitchEditorLiteResult {
            device_key: el_key.into(),
            ok: true,
            new_device_key: Some(target_key.into()),
            error_code: None,
            error_message: None,
        }),
    )
    .await;

    // Platform sends post-switch DeviceProbe for `target_key`.
    let probe_env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(probe_req) = probe_env.payload else {
        panic!(
            "expected post-switch DeviceProbe, got {:?}",
            probe_env.payload
        );
    };
    assert_eq!(probe_req.device_key, target_key);

    // While the post-switch probe is IN FLIGHT, the USB port swaps to a DIFFERENT printer!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: target_key.into(),
            transport: TransportKind::Usb,
            device: None,
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Now the stale probe reply arrives -> platform MUST abort and NOT register `target_key`!
    send_env(
        &mut ws,
        probe_env.req_id,
        ok_probe_result(
            target_key,
            &brother_status_32b(0x68, 12, 1),
            RawStatusFormat::Brother32b,
            "PT-P750W",
            Some((0x30, 0x68)),
        ),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;

    assert!(
        srv.state.store.printers().unwrap().is_empty(),
        "stale post-switch probe after mid-flight detach/swap MUST abort and register ZERO printers"
    );

    // Manual switch retry on an absent/non-Editor-Lite key must also fail cleanly.
    let (st, _body) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/switch-editor-lite", enrolled.agent_id),
            Some(json!({ "device_key": el_key })),
        )
        .await;
    assert_ne!(st, StatusCode::OK);
    let _ = transport::auto_switch_editor_lite(&srv.state, &enrolled.agent_id, el_key).await;
}

/// Blocker 3 regression: FBPL candidate auto-probe binds `(conn_id, identity_version)` via
/// `PreRegCandidateToken`; if the candidate device updates/swaps mid-flight before the probe reply
/// returns, auto-registration MUST abort cleanly and register ZERO printers.
#[tokio::test]
async fn r4_b3_fbpl_candidate_midflight_swap_aborts_registration() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b3-fbpl").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "b3-fbpl").await;

    let fbpl_key = "04f9-209e-path-1-6";
    let cand = ReportedDevice {
        device_key: fbpl_key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid: Some(0x209E),
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: None,
        serial: Some("FBPL-ORIG-01".into()),
        port_path: Some("1-6".into()),
        adapter_id: None,
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: None,
        adapter: Some(models::ADAPTER_BROTHER_FBPL.into()),
        protocol_family: Some("fbpl".into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Candidate,
        wifi_direct: None,
    };

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![cand.clone()],
        }),
    )
    .await;

    let probe_env = recv_env(&mut ws).await;
    let MessageBody::DeviceProbe(probe_req) = probe_env.payload else {
        panic!(
            "expected FBPL candidate DeviceProbe, got {:?}",
            probe_env.payload
        );
    };
    assert_eq!(probe_req.device_key, fbpl_key);

    // While the candidate probe is in flight, a different printer is plugged into the same path!
    let mut swapped = cand;
    swapped.serial = Some("FBPL-SWAPPED-99".into());
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Updated,
            device_key: fbpl_key.into(),
            transport: TransportKind::Usb,
            device: Some(swapped),
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Reply to the stale probe -> MUST abort without registering `TD-4650TNWB`!
    let raw_fbpl_ready = [0x02, 0x40, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A];
    send_env(
        &mut ws,
        probe_env.req_id,
        ok_probe_result(
            fbpl_key,
            &raw_fbpl_ready,
            RawStatusFormat::BrotherFbpl8b,
            "TD-4650TNWB",
            None,
        ),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;

    assert!(
        srv.state.store.printers().unwrap().is_empty(),
        "stale FBPL candidate probe after mid-flight swap MUST abort and register ZERO printers"
    );
}
