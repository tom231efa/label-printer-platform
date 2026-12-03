//! Round 4 Blocker 1 end-to-end tests: single atomic versioned selection snapshot
//! (`agent.selection_snapshot`) over real loopback WebSocket.

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env};
use label_printer_platform::{
    model::{Job, Printer, default_priority, digest_hex, now},
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings},
};
use lp_agent_proto::{
    AgentInventory, AgentSelectionSnapshot, AgentSelectionState, IdentificationConfidence,
    MessageBody, PlatformCancellationAck, RawStatusFormat, ReportedDevice, SelectedDeviceRef,
    SelectionCancellation, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;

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
        name: "pref-seed".into(),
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
        batch_id: None,
        priority: default_priority(),
        queue_order: 1,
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
            "ok",
            "job.completed",
        )
        .unwrap();
    assert!(srv.state.store.print_preference(printer).unwrap().is_some());
}

async fn wait_for_ack_answering_probes(
    ws: &mut harness::WsClient,
    expected_id: &str,
) -> PlatformCancellationAck {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        if let Ok(env) = tokio::time::timeout(Duration::from_millis(300), recv_env(ws)).await {
            match env.payload {
                MessageBody::PlatformCancellationAck(ack)
                    if ack.cancellation_ids.iter().any(|id| id == expected_id) =>
                {
                    return ack;
                }
                MessageBody::DeviceProbe(req) => {
                    let raw = brother_status_32b(0x76, 12, 1);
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
                _ => {}
            }
        }
    }
    panic!("timed out waiting for PlatformCancellationAck containing {expected_id}");
}

/// Blocker 1 regression (Review Example 1 — auto-merged USB + BT with shared serial):
/// 1. Dual-channel printer (USB + BT) registered, preferences seeded.
/// 2. Step A: USB cancelled, BT kept (v=2) -> printer & preferences survive.
/// 3. Step B: Reconnect switching to USB selected + BT cancelled (v=3, single atomic
///    `AgentSelectionSnapshot` followed by `AgentInventory`) -> printer ID & preferences survive!
#[tokio::test]
async fn r4_b1_repro_channel_switch_usb_bt_preserves_printer_and_prefs() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b1-repro").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "b1-repro").await;

    let usb_key = "04f9-209d-sn-B1SW01";
    let bt_key = "020000b10001";
    let usb_dev = usb_device(usb_key, "PT-P710BT", 0x209D, Some("B1SW01"));
    let bt_dev = bt_device(bt_key, "PT-P710BT", Some("B1SW01"));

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
            devices: vec![usb_dev.clone(), bt_dev.clone()],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
    let env = recv_env(&mut ws).await;
    if let MessageBody::DeviceProbe(req) = env.payload {
        let raw = brother_status_32b(0x76, 12, 1);
        send_env(
            &mut ws,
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
    let original_id = printer.id.clone();
    seed_print_preference(&srv, &printer, "b1-pref-1");

    // Step A: cancel USB, keep BT (v=2).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 2,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::BtClassic,
                bt_key,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "b1-cancel-usb".into(),
                transport: TransportKind::Usb,
                device_key: usb_key.into(),
                cancelled_at: now(),
                selection_version: 2,
            }],
        }),
    )
    .await;
    let ack1 = wait_for_ack_answering_probes(&mut ws, "b1-cancel-usb").await;
    assert_eq!(ack1.selection_version, 2);
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![bt_dev],
        }),
    )
    .await;
    assert!(srv.state.store.printer(&original_id).unwrap().is_some());

    // Step B: reconnect switching to USB selected + BT cancelled (v=3, single atomic snapshot).
    drop(ws);
    let (mut ws2, _) = srv.handshake(&enrolled.agent_token, "b1-repro").await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 3,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::Usb,
                usb_key,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "b1-cancel-bt".into(),
                transport: TransportKind::BtClassic,
                device_key: bt_key.into(),
                cancelled_at: now(),
                selection_version: 3,
            }],
        }),
    )
    .await;
    let ack2 = wait_for_ack_answering_probes(&mut ws2, "b1-cancel-bt").await;
    assert_eq!(ack2.selection_version, 3);
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_dev],
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    let all = srv.state.store.printers().unwrap();
    assert_eq!(all.len(), 1, "must keep exactly one printer (no duplicate)");
    let kept = srv
        .state
        .store
        .printer(&original_id)
        .unwrap()
        .expect("switching USB->BT->USB must keep the same printer ID and preferences");
    assert_eq!(kept.id, original_id);
    assert!(srv.state.store.print_preference(&kept).unwrap().is_some());
}

/// Blocker 1 regression (Review Example 2 — manual channel link API + BT without serial):
/// Switching USB->BT->USB across reconnects must preserve the exact printer ID, preferences,
/// AND manual channel link.
#[tokio::test]
async fn r4_b1_manual_link_bt_without_serial_channel_switch_preserves_id_prefs_and_link() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b1-manual").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "b1-manual").await;

    let usb_key = "04f9-209d-sn-MANUSB01";
    let bt_key = "020000b10099";
    let usb_dev = usb_device(usb_key, "PT-P710BT", 0x209D, Some("MANUSB01"));
    let bt_dev = bt_device(bt_key, "PT-P710BT", None);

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
            devices: vec![usb_dev.clone(), bt_dev.clone()],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 2 }).await;
    for _ in 0..2 {
        let env = recv_env(&mut ws).await;
        if let MessageBody::DeviceProbe(req) = env.payload {
            let raw = brother_status_32b(0x76, 12, 1);
            send_env(
                &mut ws,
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
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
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
    let (st, body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{}/channel-link", p_usb.id),
            Some(json!({ "target_printer_id": p_bt.id })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    seed_print_preference(&srv, &p_usb, "b1-manual-pref");

    // Step A: cancel USB, keep BT (v=2).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 2,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::BtClassic,
                bt_key,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "man-cancel-usb".into(),
                transport: TransportKind::Usb,
                device_key: usb_key.into(),
                cancelled_at: now(),
                selection_version: 2,
            }],
        }),
    )
    .await;
    wait_for_ack_answering_probes(&mut ws, "man-cancel-usb").await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![bt_dev],
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;

    // Step B: reconnect, switch to USB selected + BT cancelled (v=3).
    drop(ws);
    let (mut ws2, _) = srv.handshake(&enrolled.agent_token, "b1-manual").await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 3,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::Usb,
                usb_key,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "man-cancel-bt".into(),
                transport: TransportKind::BtClassic,
                device_key: bt_key.into(),
                cancelled_at: now(),
                selection_version: 3,
            }],
        }),
    )
    .await;
    wait_for_ack_answering_probes(&mut ws2, "man-cancel-bt").await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_dev],
        }),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    let list = srv.state.store.printers().unwrap();
    assert_eq!(list.len(), 1);
    let kept = srv
        .state
        .store
        .printer(&p_usb.id)
        .unwrap()
        .expect("manual-linked printer must preserve original ID after USB->BT->USB switch");
    assert!(srv.state.store.print_preference(&kept).unwrap().is_some());
    let (_, plist) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(plist.as_array().unwrap()[0]["channel_link_manual"], true);
}

/// Blocker 1 regression:
/// 1. Late/older snapshot (`selection_version < last_selection_version`) is a total NO-OP.
/// 2. Forged cancellations (cross-agent, unregistered, version=0, future version, obsolete
///    version < last_selected_version, contradictory selected+cancelled) are rejected & unacked.
#[tokio::test]
async fn r4_b1_late_snapshot_and_forged_cancellations_are_rejected_without_mutation_or_ack() {
    let srv = AgentTestServer::start(false).await;
    let (_, code_a) = srv.issue_pair_code().await;
    let agent_a = srv.enroll(&code_a, "host-a").await;
    let (_, code_b) = srv.issue_pair_code().await;
    let agent_b = srv.enroll(&code_b, "host-b").await;

    let (mut ws_a, _) = srv.handshake(&agent_a.agent_token, "host-a").await;
    let (mut ws_b, _) = srv.handshake(&agent_b.agent_token, "host-b").await;

    let key_a = "04f9-209d-sn-AGENTA1";
    let key_b = "04f9-209d-sn-AGENTB1";

    send_env(
        &mut ws_a,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 10,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::Usb,
                key_a,
            )]),
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws_a,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(key_a, "PT-P710BT", 0x209D, Some("AGENTA1"))],
        }),
    )
    .await;
    send_env(
        &mut ws_b,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 10,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::Usb,
                key_b,
            )]),
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws_b,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(key_b, "PT-P710BT", 0x209D, Some("AGENTB1"))],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 2 }).await;
    let _ = tokio::time::timeout(Duration::from_millis(200), recv_env(&mut ws_a)).await;
    let _ = tokio::time::timeout(Duration::from_millis(200), recv_env(&mut ws_b)).await;

    let p_a = srv
        .state
        .store
        .printers()
        .unwrap()
        .into_iter()
        .find(|p| p.config.endpoint.ends_with(key_a))
        .unwrap();
    let p_b = srv
        .state
        .store
        .printers()
        .unwrap()
        .into_iter()
        .find(|p| p.config.endpoint.ends_with(key_b))
        .unwrap();

    // 1. Late/older snapshot (v=5 < 10) carrying a cancel for key_a -> total NO-OP!
    send_env(
        &mut ws_a,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 5,
            selection: AgentSelectionState::Empty,
            pending_cancellations: vec![SelectionCancellation {
                id: "stale-v5".into(),
                transport: TransportKind::Usb,
                device_key: key_a.into(),
                cancelled_at: now(),
                selection_version: 5,
            }],
        }),
    )
    .await;
    let late_reply = tokio::time::timeout(Duration::from_millis(180), recv_env(&mut ws_a)).await;
    assert!(late_reply.is_err(), "stale snapshot must NOT emit ACK");
    assert!(srv.state.store.printer(&p_a.id).unwrap().is_some());
    assert!(
        srv.state
            .agents
            .snapshot(&agent_a.agent_id)
            .unwrap()
            .selection_configured,
        "stale Empty snapshot must not overwrite newer Known display state"
    );

    // 2. Newer snapshot (v=11) carrying ONLY forged/invalid cancellations:
    send_env(
        &mut ws_a,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 11,
            selection: AgentSelectionState::Empty,
            pending_cancellations: vec![
                SelectionCancellation {
                    id: "forged-cross-agent".into(),
                    transport: TransportKind::Usb,
                    device_key: key_b.into(),
                    cancelled_at: now(),
                    selection_version: 11,
                },
                SelectionCancellation {
                    id: "forged-unknown-key".into(),
                    transport: TransportKind::Usb,
                    device_key: "04f9-209d-sn-GHOST".into(),
                    cancelled_at: now(),
                    selection_version: 11,
                },
                SelectionCancellation {
                    id: "forged-ver-zero".into(),
                    transport: TransportKind::Usb,
                    device_key: key_a.into(),
                    cancelled_at: now(),
                    selection_version: 0,
                },
                SelectionCancellation {
                    id: "forged-ver-future".into(),
                    transport: TransportKind::Usb,
                    device_key: key_a.into(),
                    cancelled_at: now(),
                    selection_version: 99,
                },
                SelectionCancellation {
                    id: "forged-ver-obsolete".into(),
                    transport: TransportKind::Usb,
                    device_key: key_a.into(),
                    cancelled_at: now(),
                    selection_version: 9,
                },
            ],
        }),
    )
    .await;
    let forged_reply = tokio::time::timeout(Duration::from_millis(180), recv_env(&mut ws_a)).await;
    assert!(
        forged_reply.is_err(),
        "forged/cross-agent/bad-version/obsolete cancellations must NOT be acked"
    );
    assert!(srv.state.store.printer(&p_a.id).unwrap().is_some());
    assert!(srv.state.store.printer(&p_b.id).unwrap().is_some());

    // 3. Contradictory snapshot (v=12): key_a is BOTH selected AND cancelled at v=12 -> rejected!
    send_env(
        &mut ws_a,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 12,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::Usb,
                key_a,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "forged-contradictory".into(),
                transport: TransportKind::Usb,
                device_key: key_a.into(),
                cancelled_at: now(),
                selection_version: 12,
            }],
        }),
    )
    .await;
    let contra_reply = tokio::time::timeout(Duration::from_millis(180), recv_env(&mut ws_a)).await;
    assert!(
        contra_reply.is_err(),
        "contradictory selected+cancelled item must NOT be acked"
    );
    assert!(srv.state.store.printer(&p_a.id).unwrap().is_some());
}
