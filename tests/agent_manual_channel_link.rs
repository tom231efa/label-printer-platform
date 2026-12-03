//! Integration tests for manual USB + Bluetooth Classic channel linking lifecycle:
//! - Link & merge (BT->USB direction keeping USB identity/name/location/settings/history)
//! - Transactional reference migration across jobs, pool assignments, mono/color editor_drafts,
//!   and in-memory DeviceSettingsCache
//! - Persistence across USB unplug/replug, BT offline/reconnect, and agent disconnect/reconnect
//! - Unlink restoring two independent printers via auto-registration

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{
    AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env, wait_until,
};
use label_printer_platform::{
    editor_store_color::EditorKind,
    model::{Job, default_priority, digest_hex, now},
    print_profiles,
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings},
    protocol::epson::DeviceSettings,
};
use lp_agent_proto::{
    AgentDeviceEvent, AgentHello, AgentInventory, DeviceEventKind, IdentificationConfidence,
    MessageBody, RawStatusFormat, ReportedDevice, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn usb_dev(device_key: &str, serial: Option<&str>) -> ReportedDevice {
    ReportedDevice {
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04F9),
        pid: Some(0x209D),
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: Some("PT-P710BT".into()),
        serial: serial.map(str::to_owned),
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

fn bt_dev(mac_key: &str, online: bool) -> ReportedDevice {
    ReportedDevice {
        device_key: mac_key.into(),
        transport: TransportKind::BtClassic,
        online,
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

async fn answer_p710_probes(ws: &mut harness::WsClient, count: usize) {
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

fn seeded_native_job(
    printer_id: &str,
    fp: &str,
    media_sig: Option<String>,
    name: &str,
    assignment: Option<Value>,
) -> Job {
    let ts = now();
    Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: printer_id.into(),
        name: name.into(),
        document_format: "image/png".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: Some("已完成".into()),
        payload_sha256: digest_hex(b"png"),
        payload_bytes: 3,
        target_fingerprint: fp.into(),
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
            assignment,
            batch: None,
            confirmed_pages: Some(1),
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority: default_priority(),
        queue_order: 1,
        batch_id: None,
    }
}

#[tokio::test]
async fn manual_link_merges_references_persists_through_lifecycle_and_unlinks() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "office-pc").await;
    let mut ws = handshake_dual(&srv, &enrolled.agent_token, "office-pc").await;

    let usb_key = "04f9-209d-sn-MAN001";
    let bt_key = "020000001101";
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_dev(usb_key, Some("MAN001")), bt_dev(bt_key, true)],
        }),
    )
    .await;
    answer_p710_probes(&mut ws, 2).await;
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
    })
    .await;

    let (_, list_before) = srv.admin(Method::GET, "/api/printers", None).await;
    let plist = list_before.as_array().unwrap();
    assert_eq!(plist.len(), 2);
    let usb_view = plist
        .iter()
        .find(|p| p["endpoint"].as_str().unwrap().contains("/usb/"))
        .unwrap();
    let bt_view = plist
        .iter()
        .find(|p| p["endpoint"].as_str().unwrap().contains("/bt_classic/"))
        .unwrap();
    let usb_id = usb_view["id"].as_str().unwrap().to_owned();
    let bt_id = bt_view["id"].as_str().unwrap().to_owned();

    // Both single-channel printers expose each other as link candidates, not yet manually linked.
    assert_eq!(usb_view["channel_link_manual"], false);
    assert_eq!(bt_view["channel_link_manual"], false);
    assert_eq!(usb_view["channel_link_candidates"][0]["id"], bt_id);
    assert_eq!(bt_view["channel_link_candidates"][0]["id"], usb_id);

    // Customize USB printer name & location to verify they are preserved after merge.
    let mut usb_cfg = srv.state.store.printer(&usb_id).unwrap().unwrap().config;
    usb_cfg.name = "工位主力机".into();
    usb_cfg.location = "二楼机房".into();
    srv.state.store.replace_printer(&usb_id, usb_cfg).unwrap();
    let usb_printer = srv.state.store.printer(&usb_id).unwrap().unwrap();
    let bt_printer = srv.state.store.printer(&bt_id).unwrap().unwrap();
    let usb_fp = usb_printer.config.target_fingerprint();
    let bt_fp = bt_printer.config.target_fingerprint();
    let usb_sig = print_profiles::media_signature(&usb_printer).unwrap();
    let bt_sig = print_profiles::media_signature(&bt_printer).unwrap();
    assert_eq!(usb_sig, bt_sig);

    // Seed references pointing to bt_id:
    // 1) Historical BT job with pool assignment referencing both bt_id & usb_id
    // 2) Historical USB pool job whose candidate list includes bt_id
    // 3) Mono draft (output_settings.printer_id + pool.candidate_printer_ids) & Color draft
    // 4) In-memory DeviceSettingsCache entry on bt_id
    let bt_job = seeded_native_job(
        &bt_id,
        &bt_fp,
        bt_sig.clone(),
        "蓝牙历史任务",
        Some(json!({
            "reference_printer_id": bt_id,
            "selected_printer_id": bt_id,
            "candidate_printer_ids": [bt_id, usb_id],
            "authorized_targets": [
                {"printer_id": bt_id, "target_fingerprint": bt_fp, "media_signature": bt_sig},
                {"printer_id": usb_id, "target_fingerprint": usb_fp, "media_signature": usb_sig}
            ]
        })),
    );
    let peer_job = seeded_native_job(
        &usb_id,
        &usb_fp,
        usb_sig.clone(),
        "打印池协作任务",
        Some(json!({
            "reference_printer_id": usb_id,
            "selected_printer_id": usb_id,
            "candidate_printer_ids": [usb_id, bt_id],
            "authorized_targets": [
                {"printer_id": usb_id, "target_fingerprint": usb_fp, "media_signature": usb_sig},
                {"printer_id": bt_id, "target_fingerprint": bt_fp, "media_signature": bt_sig}
            ]
        })),
    );
    srv.state
        .store
        .enqueue(bt_job.clone(), b"png", "seed-bt-job-1", "fp-seed-1")
        .unwrap();
    srv.state
        .store
        .transition(
            &bt_job.id,
            &["queued"],
            "completed",
            None,
            "完成",
            "job.completed",
        )
        .unwrap();
    srv.state
        .store
        .enqueue(peer_job.clone(), b"png", "seed-peer-job-2", "fp-seed-2")
        .unwrap();
    srv.state
        .store
        .transition(
            &peer_job.id,
            &["queued"],
            "completed",
            None,
            "完成",
            "job.completed",
        )
        .unwrap();

    srv.state.device_settings.store(
        &bt_id,
        &bt_fp,
        DeviceSettings {
            half_cut_depth: Some(2),
            power_off: Some(1),
        },
    );

    let mono_draft_id = uuid::Uuid::new_v4().to_string();
    let color_draft_id = uuid::Uuid::new_v4().to_string();
    let (d1, b1) = srv
        .admin(
            Method::PUT,
            format!("/api/drafts/{mono_draft_id}"),
            Some(json!({
                "name": "单色草稿",
                "revision": 0,
                "snapshot": {
                    "document": {"schema_version": 1, "width_mm": 50.0, "height_mm": 12.0, "dpi": 300, "type_id": "general", "objects": []},
                    "dataset": null,
                    "output_settings": {
                        "printer_id": bt_id,
                        "pool": { "candidate_printer_ids": [usb_id, bt_id, "other-p"] }
                    }
                }
            })),
        )
        .await;
    assert_eq!(d1, StatusCode::CREATED, "{b1}");
    let (d2, b2) = srv
        .admin(
            Method::PUT,
            format!("/api/drafts/{color_draft_id}?editor_kind=color"),
            Some(json!({
                "name": "彩色草稿",
                "revision": 0,
                "editor_kind": "color",
                "snapshot": {
                    "document": {
                        "schema_version": 2,
                        "color_mode": "full_color",
                        "canvas": {
                            "width_mm": 25.0,
                            "length_mm": 60.0,
                            "auto_length": false,
                            "orientation": "horizontal",
                            "margin_preset": "small",
                            "margin_mm": {"top": 2.0, "right": 2.0, "bottom": 2.0, "left": 2.0},
                            "bleed_mm": 0.0,
                            "reference_dpi": 313
                        },
                        "background": {"kind": "color", "color": "#FFFFFF"},
                        "frame": null,
                        "objects": [],
                        "print_prefs": {"mode": "vivid", "brightness": 0, "color_balance": [0, 0, 0], "cut_mode": "full"}
                    },
                    "printer_id": bt_id
                }
            })),
        )
        .await;
    assert_eq!(d2, StatusCode::CREATED, "{b2}");

    // Invoke link FROM the BT printer pointing to the USB printer (must still keep USB printer!).
    let (link_status, link_body) = srv
        .admin(
            Method::POST,
            format!("/api/printers/{bt_id}/channel-link"),
            Some(json!({ "target_printer_id": usb_id })),
        )
        .await;
    assert_eq!(link_status, StatusCode::OK, "{link_body}");
    assert_eq!(link_body["printer"]["id"], usb_id);
    assert_eq!(link_body["printer"]["name"], "工位主力机");
    assert_eq!(link_body["printer"]["location"], "二楼机房");
    assert_eq!(link_body["printer"]["channel_link_manual"], true);
    assert!(
        link_body["printer"]["channel_link_candidates"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        link_body["printer"]["agent_channels"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(link_body["printer"]["active_transport"], "usb");
    assert_eq!(link_body["merged_printer_id"], bt_id);

    // Only 1 printer remains; BT printer is gone.
    assert_eq!(srv.state.store.printers().unwrap().len(), 1);
    assert!(srv.state.store.printer(&bt_id).unwrap().is_none());

    // Historical job & pool assignment were redirected to usb_id (deduplicated).
    let migrated_bt_job = srv.state.store.job(&bt_job.id).unwrap().unwrap();
    assert_eq!(migrated_bt_job.printer_id, usb_id);
    assert_eq!(migrated_bt_job.target_fingerprint, usb_fp);
    let assign = migrated_bt_job
        .native
        .as_ref()
        .unwrap()
        .assignment
        .as_ref()
        .unwrap();
    assert_eq!(assign["reference_printer_id"], usb_id);
    assert_eq!(assign["selected_printer_id"], usb_id);
    assert_eq!(assign["candidate_printer_ids"], json!([usb_id]));
    assert_eq!(assign["authorized_targets"].as_array().unwrap().len(), 1);
    assert_eq!(assign["authorized_targets"][0]["printer_id"], usb_id);

    let migrated_peer_job = srv.state.store.job(&peer_job.id).unwrap().unwrap();
    let peer_assign = migrated_peer_job
        .native
        .as_ref()
        .unwrap()
        .assignment
        .as_ref()
        .unwrap();
    assert_eq!(peer_assign["candidate_printer_ids"], json!([usb_id]));
    assert_eq!(
        peer_assign["authorized_targets"].as_array().unwrap().len(),
        1
    );

    // Mono & color drafts redirected to usb_id (and pool candidate deduplicated excluding primary).
    let mono_after = srv.state.store.draft(&mono_draft_id).unwrap().unwrap();
    assert_eq!(
        mono_after["snapshot"]["output_settings"]["printer_id"],
        usb_id
    );
    assert_eq!(
        mono_after["snapshot"]["output_settings"]["pool"]["candidate_printer_ids"],
        json!(["other-p"])
    );
    let color_after = srv
        .state
        .store
        .draft_by_editor(&color_draft_id, EditorKind::Color)
        .unwrap()
        .unwrap();
    assert_eq!(color_after["snapshot"]["printer_id"], usb_id);

    // DeviceSettingsCache transferred from bt_id to usb_id and removed from bt_id.
    assert!(srv.state.device_settings.get(&bt_id, &bt_fp).is_none());
    let cached = srv
        .state
        .device_settings
        .get(&usb_id, &usb_fp)
        .expect("cached device settings transferred to kept USB printer");
    assert_eq!(cached.settings.half_cut_depth, Some(2));
    assert_eq!(cached.settings.power_off, Some(1));

    // /api/agents shows 1 printer, 0 pending, channel_link_manual = true.
    let (_, agents_after) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(agents_after["items"][0]["printer_count"], 1);
    assert_eq!(agents_after["items"][0]["pending_device_count"], 0);
    assert_eq!(
        agents_after["items"][0]["printers"][0]["channel_link_manual"],
        true
    );

    // Lifecycle 1: USB unplugged -> falls back to BT, probes over BT, stays 1 printer.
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
    let bt_probe = recv_env(&mut ws).await;
    match &bt_probe.payload {
        MessageBody::DeviceProbe(req) => {
            assert_eq!(req.transport, TransportKind::BtClassic);
            assert_eq!(req.device_key, bt_key);
        }
        other => panic!("expected BT probe, got {other:?}"),
    }
    send_env(
        &mut ws,
        bt_probe.req_id,
        ok_probe_result(
            bt_key,
            &brother_status_32b(0x76, 12, 1),
            RawStatusFormat::Brother32b,
            "PT-P710BT",
            Some((0x30, 0x76)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&usb_id)
            .unwrap()
            .unwrap()
            .capabilities["source"]
            == "brother_agent_bt"
    })
    .await;
    assert_eq!(srv.state.store.printers().unwrap().len(), 1);

    // Lifecycle 2: USB plugged back in -> switches back to USB, stays 1 printer.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            device_key: usb_key.into(),
            transport: TransportKind::Usb,
            device: Some(usb_dev(usb_key, Some("MAN001"))),
        }),
    )
    .await;
    let usb_probe = recv_env(&mut ws).await;
    match &usb_probe.payload {
        MessageBody::DeviceProbe(req) => {
            assert_eq!(req.transport, TransportKind::Usb);
            assert_eq!(req.device_key, usb_key);
        }
        other => panic!("expected USB probe, got {other:?}"),
    }
    send_env(
        &mut ws,
        usb_probe.req_id,
        ok_probe_result(
            usb_key,
            &brother_status_32b(0x76, 12, 1),
            RawStatusFormat::Brother32b,
            "PT-P710BT",
            Some((0x30, 0x76)),
        ),
    )
    .await;
    wait_until(|| async {
        srv.state
            .store
            .printer(&usb_id)
            .unwrap()
            .unwrap()
            .capabilities["source"]
            == "brother_agent_usb"
    })
    .await;

    // Lifecycle 3: BT goes offline (Detached) then comes back (Attached) -> still 1 printer!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: bt_key.into(),
            transport: TransportKind::BtClassic,
            device: None,
        }),
    )
    .await;
    answer_p710_probes(&mut ws, 1).await;
    let (_, mid_list) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(mid_list.as_array().unwrap().len(), 1);
    assert_eq!(mid_list[0]["channel_link_manual"], true);

    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            device_key: bt_key.into(),
            transport: TransportKind::BtClassic,
            device: Some(bt_dev(bt_key, true)),
        }),
    )
    .await;
    wait_until(|| async {
        let (_, list) = srv.admin(Method::GET, "/api/printers", None).await;
        list.as_array().is_some_and(|a| {
            a.len() == 1
                && a[0]["agent_channels"]
                    .as_array()
                    .is_some_and(|chs| chs.len() == 2 && chs[1]["online"] == true)
        })
    })
    .await;

    // Lifecycle 4: Agent disconnects & reconnects -> sends full inventory -> still 1 printer!
    drop(ws);
    wait_until(|| async { !srv.state.agents.is_online(&enrolled.agent_id) }).await;
    let mut ws2 = handshake_dual(&srv, &enrolled.agent_token, "office-pc").await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_dev(usb_key, Some("MAN001")), bt_dev(bt_key, true)],
        }),
    )
    .await;
    answer_p710_probes(&mut ws2, 1).await;
    wait_until(|| async { srv.state.store.printer(&usb_id).unwrap().unwrap().status == "ready" })
        .await;
    assert_eq!(srv.state.store.printers().unwrap().len(), 1);

    // Lifecycle 5: Unlink -> splits back into 2 independent printers via auto-registration!
    let (unlink_status, unlink_body) = srv
        .admin(
            Method::DELETE,
            format!("/api/printers/{usb_id}/channel-link"),
            None,
        )
        .await;
    assert_eq!(unlink_status, StatusCode::OK, "{unlink_body}");
    assert_eq!(unlink_body["printer"]["id"], usb_id);
    assert_eq!(unlink_body["printer"]["channel_link_manual"], false);
    assert_eq!(
        unlink_body["printer"]["agent_channels"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let new_bt_id = unlink_body["detached_printer"]["id"]
        .as_str()
        .expect("detached BT printer auto-registered")
        .to_owned();
    assert_ne!(new_bt_id, usb_id);
    assert_eq!(
        unlink_body["printer"]["channel_link_candidates"][0]["id"],
        new_bt_id
    );
    assert_eq!(
        unlink_body["detached_printer"]["channel_link_candidates"][0]["id"],
        usb_id
    );
    answer_p710_probes(&mut ws2, 1).await;
    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 2 && list.iter().all(|p| p.status == "ready")
    })
    .await;
}
