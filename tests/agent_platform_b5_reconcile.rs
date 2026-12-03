//! End-to-end platform reconciliation tests for Blocker 5:
//! - Path 1: legacy/missing `selection` or empty `{}` payload deserializes to `Unknown` -> deletes nothing.
//! - Path 2: single-channel `Detached` shares multi-channel decision with full inventory -> preserves
//!   printer, print preferences, and manual channel link while ANY channel stays selected.
//! - Path 3 & 4: lost/corrupt selection file reports `Unknown` on reconnect -> deletes nothing; only
//!   explicit `Empty` or `Known` excluding all channels removes idle printers.

#[path = "common/agent_harness.rs"]
mod harness;

use futures_util::SinkExt;
use harness::{AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env};
use label_printer_platform::{
    model::{Job, Printer, default_priority, digest_hex, now},
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings},
};
use lp_agent_proto::{
    AgentDeviceEvent, AgentHello, AgentInventory, AgentSelectionSnapshot, AgentSelectionState,
    DeviceEventKind, IdentificationConfidence, MessageBody, RawStatusFormat, ReportedDevice,
    SelectedDeviceRef, SelectionCancellation, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

fn bt_device(key: &str, model: &str, serial: Option<&str>) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::BtClassic,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: serial.map(str::to_owned),
        port_path: Some(key.into()),
        adapter_id: Some("hci0".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some(model.into()),
        adapter: Some("brother_raster".into()),
        protocol_family: Some("brother_raster".into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

fn usb_device(key: &str, model: &str, pid: u16, serial: Option<&str>) -> ReportedDevice {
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
        adapter: Some("brother_raster".into()),
        protocol_family: Some("brother_raster".into()),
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

fn seed_print_preference(srv: &AgentTestServer, printer: &Printer, seed_key: &str) {
    let ts = now();
    let media_sig = label_printer_platform::print_profiles::media_signature(printer)
        .ok()
        .flatten();
    let job = Job {
        id: format!("pref-{seed_key}"),
        printer_id: printer.id.clone(),
        name: "test-job".into(),
        document_format: "image/png".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(b"png"),
        payload_bytes: 3,
        target_fingerprint: printer.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings: PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::EachLabel,
                ..Default::default()
            },
            source_pages: 1,
            output_pages: 1,
            codec_version: 1,
            media_signature: media_sig,
            assignment: None,
            batch: None,
            confirmed_pages: Some(1),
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
        .enqueue(job.clone(), b"png", seed_key, &format!("fp-{seed_key}"))
        .unwrap();
    srv.state
        .store
        .transition(
            &job.id,
            &["queued"],
            "completed",
            None,
            "完成",
            "job.completed",
        )
        .unwrap();
    assert!(srv.state.store.print_preference(printer).unwrap().is_some());
}

async fn answer_probes(ws: &mut harness::WsClient, count: usize) {
    let raw = brother_status_32b(0x76, 12, 1);
    for _ in 0..count {
        let env = recv_env(ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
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
}

#[tokio::test]
async fn b5_detach_preserves_multichannel_printer_and_missing_or_empty_obj_selection_never_deletes()
{
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b5-host").await;
    let mut ws = srv.connect_ws(&enrolled.agent_token).await;

    let usb_key = "04f9-209d-sn-B5USB";
    let bt_linked_key = "020000BB0011";
    let bt_standalone_key = "020000BB0022";

    let all_selected = vec![
        SelectedDeviceRef::new(TransportKind::Usb, usb_key),
        SelectedDeviceRef::new(TransportKind::BtClassic, bt_linked_key),
        SelectedDeviceRef::new(TransportKind::BtClassic, bt_standalone_key),
    ];

    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.5.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "b5-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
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
            selection: AgentSelectionState::from_selected(all_selected),
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(usb_key, "PT-P710BT", 0x209D, Some("B5USB")),
                bt_device(bt_linked_key, "PT-P710BT", None),
                bt_device(bt_standalone_key, "PT-P710BT", Some("SN-B5BT")),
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

    let printers = srv.state.store.printers().unwrap();
    let p_usb = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(usb_key))
        .unwrap()
        .clone();
    let p_bt_linked = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(bt_linked_key))
        .unwrap()
        .clone();
    let p_bt_standalone = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(bt_standalone_key))
        .unwrap()
        .clone();

    let (link_status, link_body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{}/channel-link", p_usb.id),
            Some(json!({ "target_printer_id": p_bt_linked.id })),
        )
        .await;
    assert_eq!(link_status, StatusCode::OK, "{link_body}");
    seed_print_preference(&srv, &p_usb, "b5-dual-pref");

    // Path 2: Operator deselects USB, keeps manually-linked BT selected (currently offline),
    // then USB detaches via single `AgentDeviceEvent::Detached`.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 2,
            selection: AgentSelectionState::from_selected(vec![
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_linked_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_standalone_key),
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
                usb_device(usb_key, "PT-P710BT", 0x209D, Some("B5USB")),
                bt_device(bt_standalone_key, "PT-P710BT", Some("SN-B5BT")),
            ],
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: usb_key.into(),
            transport: TransportKind::Usb,
            device: None,
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&p_usb.id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;

    let kept = srv.state.store.printer(&p_usb.id).unwrap().expect(
        "printer with manually-linked still-selected BT channel must NOT be deleted on USB detach",
    );
    assert!(
        srv.state.store.print_preference(&kept).unwrap().is_some(),
        "print preferences must survive USB detach when linked BT channel is still selected"
    );
    let (_, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    let usb_view = plist
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_str() == Some(p_usb.id.as_str()))
        .unwrap();
    assert_eq!(
        usb_view["channel_link_manual"], true,
        "manual channel link must survive USB detach"
    );

    // Path 1: Legacy agent omitting `selection` field and sending `"selection": {}` over raw JSON
    // must deserialize to `Unknown` and delete ZERO printers (neither BT nor USB).
    drop(ws);
    let mut ws2 = srv.connect_ws(&enrolled.agent_token).await;
    let raw_legacy_hello = json!({
        "v": 1,
        "type": "agent.hello",
        "ts": now(),
        "body": {
            "protocol_version": 1,
            "min_protocol_version": 1,
            "agent_version": "0.1.0",
            "os": "linux",
            "arch": "x86_64",
            "hostname": "b5-host",
            "transports": ["usb", "bt_classic"]
        }
    });
    ws2.send(Message::Text(raw_legacy_hello.to_string().into()))
        .await
        .unwrap();
    let _ = recv_env(&mut ws2).await;

    // Missing `selection` field on inventory + `{}` selection on inventory + BT Detached event.
    let raw_inv_missing = json!({
        "v": 1,
        "type": "agent.inventory",
        "ts": now(),
        "body": { "devices": [] }
    });
    ws2.send(Message::Text(raw_inv_missing.to_string().into()))
        .await
        .unwrap();
    let raw_inv_empty_obj = json!({
        "v": 1,
        "type": "agent.inventory",
        "ts": now(),
        "body": { "devices": [], "selection": {} }
    });
    ws2.send(Message::Text(raw_inv_empty_obj.to_string().into()))
        .await
        .unwrap();
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: bt_standalone_key.into(),
            transport: TransportKind::BtClassic,
            device: None,
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        srv.state
            .store
            .printer(&p_bt_standalone.id)
            .unwrap()
            .is_some(),
        "missing or empty-object selection (legacy/unknown) must NEVER delete BT printer"
    );
    assert!(
        srv.state.store.printer(&p_usb.id).unwrap().is_some(),
        "missing or empty-object selection must NEVER delete USB printer"
    );

    // Path 4: Reconnect after losing selected_devices.json (agent sends `AgentSelectionState::Unknown`
    // with `selection_version: 0`) -> platform deletes nothing and reports `selection_unknown: true`.
    drop(ws2);
    let mut ws3 = srv.connect_ws(&enrolled.agent_token).await;
    send_env(
        &mut ws3,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.5.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "b5-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws3).await;
    send_env(
        &mut ws3,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 0,
            selection: AgentSelectionState::Unknown,
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws3,
        None,
        MessageBody::AgentInventory(AgentInventory { devices: vec![] }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        srv.state.store.printers().unwrap().len(),
        2,
        "lost selection file (Unknown) must preserve all registered printers"
    );
    let (_, agents_json) = srv.admin(Method::GET, "/api/agents", None).await;
    let agent_row = &agents_json["items"][0];
    assert_eq!(agent_row["selection_unknown"], true);
    assert!(agent_row["selected_devices"].is_null());

    // Even an explicit `AgentSelectionState::Empty` snapshot WITHOUT cancellation records must
    // NOT delete any registered printer (selection state is for UI/gating only, never deletion).
    send_env(
        &mut ws3,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 3,
            selection: AgentSelectionState::Empty,
            pending_cancellations: vec![],
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        srv.state.store.printers().unwrap().len(),
        2,
        "Empty selection state alone without explicit cancellation records must delete ZERO printers"
    );

    // Only explicit cancellations inside `AgentSelectionSnapshot` covering ALL persisted channels
    // delete idle printers, and the platform acknowledges processed cancellation IDs.
    send_env(
        &mut ws3,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 4,
            selection: AgentSelectionState::Empty,
            pending_cancellations: vec![
                SelectionCancellation {
                    id: "b5-c-usb".into(),
                    transport: TransportKind::Usb,
                    device_key: usb_key.into(),
                    cancelled_at: now(),
                    selection_version: 4,
                },
                SelectionCancellation {
                    id: "b5-c-bt-linked".into(),
                    transport: TransportKind::BtClassic,
                    device_key: bt_linked_key.into(),
                    cancelled_at: now(),
                    selection_version: 4,
                },
                SelectionCancellation {
                    id: "b5-c-bt-solo".into(),
                    transport: TransportKind::BtClassic,
                    device_key: bt_standalone_key.into(),
                    cancelled_at: now(),
                    selection_version: 4,
                },
            ],
        }),
    )
    .await;
    let ack_env = recv_env(&mut ws3).await;
    let MessageBody::PlatformCancellationAck(ack) = ack_env.payload else {
        panic!(
            "expected PlatformCancellationAck, got {:?}",
            ack_env.payload
        );
    };
    assert_eq!(
        ack.cancellation_ids,
        vec![
            "b5-c-usb".to_owned(),
            "b5-c-bt-linked".to_owned(),
            "b5-c-bt-solo".to_owned()
        ]
    );
    wait_until(|| async { srv.state.store.printers().unwrap().is_empty() }).await;
}

/// Review Blocker 1 + Blocker 2 + Should-fix #6 end-to-end regressions:
/// 1. Same-serial USB + BT Classic auto-merge -> cancel USB only, keep offline BT -> reconnect
///    with fresh session -> printer & print preferences survive; BT returning rebinds same printer.
/// 2. Contradictory inventories (`Empty` carrying devices, `Known` with blank keys, `Known` with
///    empty array) fail closed to `Unknown` and delete zero printers/preferences.
/// 3. Cancelling all persisted channels while a job is unresolved defers deletion; transitioning
///    that job to terminal via API deletes the printer & preferences IMMEDIATELY with no extra
///    inventory or event.
#[tokio::test]
async fn r3_explicit_cancellations_preserve_auto_merge_reject_contradictions_and_delete_on_terminal_job()
 {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "r3-reconcile-host").await;
    let mut ws = srv.connect_ws(&enrolled.agent_token).await;

    let usb_key = "04f9-209d-sn-MERGE99";
    let bt_key = "020000cc9988";

    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.5.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "r3-reconcile-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws).await;

    // 1. Auto-merge USB + BT Classic sharing serial "MERGE99" into ONE printer, then seed prefs.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 1,
            selection: AgentSelectionState::from_selected(vec![
                SelectedDeviceRef::new(TransportKind::Usb, usb_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_key),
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
                usb_device(usb_key, "PT-P710BT", 0x209D, Some("MERGE99")),
                bt_device(bt_key, "PT-P710BT", Some("MERGE99")),
            ],
        }),
    )
    .await;
    answer_probes(&mut ws, 1).await;
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 1 && list[0].status == "ready"
    })
    .await;
    let merged = srv.state.store.printers().unwrap().pop().unwrap();
    seed_print_preference(&srv, &merged, "r3-auto-merge-pref");

    // 2. Disconnect & reconnect with fresh LiveSession (session-memory merge map is empty!):
    //    Operator cancelled USB ONLY and kept offline BT selected.
    drop(ws);
    let mut ws2 = srv.connect_ws(&enrolled.agent_token).await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.5.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "r3-reconcile-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws2).await;

    send_env(
        &mut ws2,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 2,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::BtClassic,
                bt_key,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "cancel-usb-only".into(),
                transport: TransportKind::Usb,
                device_key: usb_key.into(),
                cancelled_at: now(),
                selection_version: 2,
            }],
        }),
    )
    .await;
    let ack_env = recv_env(&mut ws2).await;
    assert!(matches!(
        ack_env.payload,
        MessageBody::PlatformCancellationAck(ref a) if a.cancellation_ids == vec!["cancel-usb-only"]
    ));

    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory { devices: vec![] }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&merged.id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
    })
    .await;
    let kept = srv
        .state
        .store
        .printer(&merged.id)
        .unwrap()
        .expect("auto-merged printer must survive reconnect when only USB was cancelled and BT stays selected");
    assert!(
        srv.state.store.print_preference(&kept).unwrap().is_some(),
        "print preferences must survive when persisted auto-merged BT channel is not cancelled"
    );

    // 3. Contradictory raw selection snapshots MUST fail closed to Unknown and delete NOTHING.
    for contradictory in [
        json!({
            "v": 1, "type": "agent.selection_snapshot", "ts": now(),
            "body": {
                "selection_version": 3,
                "selection": { "state": "empty", "selected_devices": [{"transport": "usb", "device_key": "k1"}] }
            }
        }),
        json!({
            "v": 1, "type": "agent.selection_snapshot", "ts": now(),
            "body": {
                "selection_version": 3,
                "selection": { "state": "known", "selected_devices": [] }
            }
        }),
        json!({
            "v": 1, "type": "agent.selection_snapshot", "ts": now(),
            "body": {
                "selection_version": 3,
                "selection": { "state": "known", "selected_devices": [{"transport": "usb", "device_key": "   "}] }
            }
        }),
    ] {
        ws2.send(Message::Text(contradictory.to_string().into()))
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    let (_, agents_json) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(agents_json["items"][0]["selection_unknown"], true);
    let kept2 = srv
        .state
        .store
        .printer(&merged.id)
        .unwrap()
        .expect("contradictory snapshots must never delete printer");
    assert!(srv.state.store.print_preference(&kept2).unwrap().is_some());

    // 4. Queue an unresolved job on `merged`, then explicitly cancel the remaining BT channel.
    //    Printer must be kept offline ("已取消上报") while the job is unresolved, and deleted
    //    IMMEDIATELY when the job is cancelled via HTTP API (without sending any extra inventory).
    let ts = now();
    let pending_job = Job {
        id: "r3-deferred-job".into(),
        printer_id: merged.id.clone(),
        name: "deferred".into(),
        document_format: "image/png".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(b"png"),
        payload_bytes: 3,
        target_fingerprint: merged.config.target_fingerprint(),
        recovery: None,
        native: None,
        priority: default_priority(),
        queue_order: 2,
        batch_id: None,
    };
    srv.state
        .store
        .enqueue(pending_job, b"png", "r3-deferred-key", "fp-deferred")
        .unwrap();

    send_env(
        &mut ws2,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 4,
            selection: AgentSelectionState::Empty,
            pending_cancellations: vec![SelectionCancellation {
                id: "cancel-bt-last".into(),
                transport: TransportKind::BtClassic,
                device_key: bt_key.into(),
                cancelled_at: now(),
                selection_version: 4,
            }],
        }),
    )
    .await;
    let ack2 = loop {
        let env = recv_env(&mut ws2).await;
        match env.payload {
            MessageBody::PlatformCancellationAck(ack) => break ack,
            MessageBody::DeviceProbe(_) => continue,
            other => panic!("expected PlatformCancellationAck, got {other:?}"),
        }
    };
    assert_eq!(ack2.cancellation_ids, vec!["cancel-bt-last"]);

    let deferred = srv
        .state
        .store
        .printer(&merged.id)
        .unwrap()
        .expect("printer with unresolved job must stay registered after cancellation");
    assert_eq!(deferred.status, "offline");
    assert_eq!(deferred.last_error.as_deref(), Some("已取消上报"));
    assert!(
        srv.state
            .store
            .print_preference(&deferred)
            .unwrap()
            .is_some()
    );

    // Cancel the unresolved job via API -> NO extra agent inventory/event -> deleted IMMEDIATELY.
    let (cancel_status, cancel_body) = srv
        .admin(Method::POST, "/api/jobs/r3-deferred-job/cancel", None)
        .await;
    assert_eq!(cancel_status, StatusCode::OK, "{cancel_body}");
    assert!(
        srv.state.store.printer(&merged.id).unwrap().is_none(),
        "printer must be deleted immediately once its last unresolved job enters a terminal state"
    );
    assert!(
        srv.state
            .store
            .print_preference(&deferred)
            .unwrap()
            .is_none(),
        "print preferences must be deleted together with the cancelled printer"
    );
}
