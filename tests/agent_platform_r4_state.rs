//! Round 4 regression tests for Blocker 2 (independent identity/channel storage),
//! Blocker 1 (atomic versioned selection snapshot), and Blocker 3 (positive-evidence routing).

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env};
use label_printer_platform::{
    model::{Job, Printer, default_priority, digest_hex, now},
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings},
};
use lp_agent_proto::{
    AgentInventory, AgentSelectionSnapshot, AgentSelectionState, IdentificationConfidence,
    MessageBody, RawStatusFormat, ReportedDevice, SelectedDeviceRef, SelectionCancellation,
    TransportKind,
};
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

/// Reproduces Blocker 2 from the 4th review:
/// 1. Printer starts with only USB bound; a job/probe captures `observed.capabilities` at that moment.
/// 2. BT Classic binds to the same printer (shared serial -> dual-channel printer).
/// 3. The in-flight job/probe writes back `merged = observed.capabilities + device_state` via
///    `probe_result` / `record_poll_observation`.
/// 4. Agent then explicitly cancels ONLY USB (while BT stays selected).
/// Result MUST keep the printer ID, preferences, and BT channel alive (never clobbered by stale
/// capabilities writeback!).
#[tokio::test]
async fn r4_b2_stale_capabilities_writeback_never_clobbers_peer_channels() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b2-stale-cap").await;
    let (mut ws, _welcome) = srv.handshake(&enrolled.agent_token, "b2-stale-cap").await;

    let usb_key = "04f9-209d-sn-B2STALE01";
    let bt_key = "020000b20001";
    let usb_dev = usb_device(usb_key, "PT-P710BT", 0x209D, Some("B2STALE01"));
    let bt_dev = bt_device(bt_key, "PT-P710BT", Some("B2STALE01"));

    // 1. Register printer with USB only and seed user print preference.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 1,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::Usb,
                usb_key,
            )]),
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_dev.clone()],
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

    // Capture the stale `observed` printer snapshot right after USB preflight probe (before BT binds).
    let stale_observed = srv.state.store.printers().unwrap().pop().unwrap();
    let original_id = stale_observed.id.clone();
    seed_print_preference(&srv, &stale_observed, "b2-pref-1");

    // 2. Now BT Classic binds to the same printer (USB + BT dual-channel).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 2,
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
    wait_until(|| async {
        let p = srv.state.store.printer(&original_id).unwrap().unwrap();
        label_printer_platform::agent::channels::channels_for_printer(&srv.state, &p).len() == 2
    })
    .await;

    // 3. Simulate worker writing back `merge_observed_update(&stale_observed.capabilities, update)`
    //    where `stale_observed.capabilities` was captured BEFORE BT bound!
    let mut merged_cap = stale_observed.capabilities.clone();
    if let Some(obj) = merged_cap.as_object_mut() {
        obj.insert(
            "device_state".into(),
            json!({"category": "busy", "label": "正在打印"}),
        );
    }
    srv.state
        .store
        .probe_result(
            &original_id,
            &stale_observed.config.target_fingerprint(),
            "busy",
            Some(merged_cap),
            None,
        )
        .unwrap();

    // 4. Cancel ONLY USB (BT stays selected!).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 3,
            selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                TransportKind::BtClassic,
                bt_key,
            )]),
            pending_cancellations: vec![SelectionCancellation {
                id: "cancel-usb-only-b2".into(),
                transport: TransportKind::Usb,
                device_key: usb_key.into(),
                cancelled_at: now(),
                selection_version: 3,
            }],
        }),
    )
    .await;

    // Wait for ack (answering any interleaved probe if triggered).
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut got_ack = false;
    while tokio::time::Instant::now() < deadline {
        if let Ok(env) = tokio::time::timeout(Duration::from_millis(300), recv_env(&mut ws)).await {
            match env.payload {
                MessageBody::PlatformCancellationAck(ack)
                    if ack
                        .cancellation_ids
                        .contains(&"cancel-usb-only-b2".to_owned()) =>
                {
                    got_ack = true;
                    break;
                }
                MessageBody::DeviceProbe(req) => {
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
                _ => {}
            }
        }
    }
    assert!(got_ack, "platform must ack explicit USB cancellation");

    // Printer, its ID, its BT channel, and its print preferences MUST SURVIVE!
    let survived = srv
        .state
        .store
        .printer(&original_id)
        .unwrap()
        .expect("printer MUST NOT be deleted when only USB is cancelled while BT was bound");
    assert_eq!(survived.id, original_id);
    assert!(
        srv.state
            .store
            .print_preference(&survived)
            .unwrap()
            .is_some(),
        "print preferences MUST survive stale capabilities writeback + single-channel cancel"
    );
    assert!(
        survived.capabilities.get("agent_identity").is_none(),
        "identity & channel bindings must NEVER be stored inside printers.data.capabilities"
    );
}

/// Verifies that an existing v10 SQLite database containing legacy `capabilities["agent_identity"]`
/// and missing the new dedicated identity tables opens cleanly, creates the new tables, and does
/// not preserve or rely on legacy `capabilities["agent_identity"]`.
#[test]
fn r4_b2_legacy_v10_db_opens_cleanly_and_drops_capabilities_agent_identity() {
    let dir = std::env::temp_dir().join(format!("lp-r4-legacy-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("platform.db");

    // Seed a real Store first, then drop the new tables and inject a legacy printer row carrying
    // `capabilities.agent_identity` to simulate an existing dev DB created before Round 4.
    {
        let store = label_printer_platform::store::Store::open(&db_path).unwrap();
        drop(store);
    }
    let printer_id = "legacy-p-1";
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS agent_printer_identities;
             DROP TABLE IF EXISTS agent_printer_channels;
             DROP TABLE IF EXISTS agent_reconcile_state;",
        )
        .unwrap();
        let legacy_printer = json!({
            "id": printer_id,
            "name": "Legacy Printer",
            "manufacturer": "Brother",
            "model": "PT-P710BT",
            "location": "",
            "adapter": "brother_raster",
            "endpoint": "agent://agt-legacy/usb/04f9-209d-sn-LEG01",
            "web_url": null,
            "media_width_mm": 12,
            "enabled": true,
            "capabilities": {
                "agent_identity": {
                    "serial": "LEG01",
                    "channels": [{"transport": "usb", "device_key": "04f9-209d-sn-LEG01"}],
                    "cancelled_channels": []
                },
                "agent_serial": "LEG01"
            },
            "status": "ready",
            "last_seen": 1000,
            "last_error": null,
            "created_at": 1000
        });
        conn.execute(
            "INSERT INTO printers(id, data) VALUES(?1, ?2)",
            rusqlite::params![printer_id, serde_json::to_string(&legacy_printer).unwrap()],
        )
        .unwrap();
    }

    // Reopen with Store::open: must succeed cleanly and recreate the dedicated tables.
    let store = label_printer_platform::store::Store::open(&db_path).unwrap();
    let loaded = store
        .printer(printer_id)
        .unwrap()
        .expect("legacy printer row must remain readable");

    // A normal probe writeback replaces capabilities cleanly WITHOUT carrying over legacy
    // `capabilities.agent_identity` or `capabilities.agent_serial`.
    store
        .probe_result(
            printer_id,
            &loaded.config.target_fingerprint(),
            "ready",
            Some(json!({"device_state": {"category": "ready"}})),
            None,
        )
        .unwrap();
    let after_probe = store.printer(printer_id).unwrap().unwrap();
    assert!(after_probe.capabilities.get("agent_identity").is_none());
    assert!(after_probe.capabilities.get("agent_serial").is_none());

    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}
