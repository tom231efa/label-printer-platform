//! Platform-side end-to-end reconciliation tests for B8 (offline selected preservation vs explicit
//! deselection cleanup vs `selection.unknown` fail-closed protection) and S3 (reconnecting job
//! reconciliation when `recent_outcomes` redacts deselected `device_key` and raw status).

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env};
use label_printer_platform::{
    model::{Job, Printer, default_priority, digest_hex, now},
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings},
};
use lp_agent_proto::{
    AgentHello, AgentInventory, AgentSelectionSnapshot, AgentSelectionState,
    IdentificationConfidence, JobOutcome, MessageBody, RawStatusFormat, RecentJobOutcome,
    ReportedDevice, SelectedDeviceRef, SelectionCancellation, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use std::time::Duration;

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
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("condition not met before timeout");
}

fn make_job(job_id: &str, printer: &Printer, with_native: bool) -> Job {
    let ts = now();
    let media_sig = label_printer_platform::print_profiles::media_signature(printer)
        .ok()
        .flatten();
    Job {
        id: job_id.into(),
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
        native: with_native.then(|| NativeJob {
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
    }
}

fn seed_print_preference(srv: &AgentTestServer, printer: &Printer, seed_key: &str) {
    let job = make_job(&format!("pref-{seed_key}"), printer, true);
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
    assert!(
        srv.state.store.print_preference(printer).unwrap().is_some(),
        "completing a native job must persist printer_print_preferences"
    );
}

fn seed_unresolved_job(srv: &AgentTestServer, job_id: &str, printer: &Printer, status: &str) {
    let job = make_job(job_id, printer, false);
    srv.state
        .store
        .enqueue(job, b"png", job_id, &format!("fp-{job_id}"))
        .unwrap();
    if status != "queued" {
        srv.state
            .store
            .transition(
                job_id,
                &["queued"],
                status,
                None,
                "等待核对",
                "job.needs_review",
            )
            .unwrap();
    }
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
async fn b8_platform_reconcile_distinguishes_offline_selected_deselected_and_unknown_state() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "b8-host").await;
    let mut ws = srv.connect_ws(&enrolled.agent_token).await;

    let usb_key = "04f9-209d-sn-USB01";
    let bt_linked_key = "020000AA0011";
    let bt_keep_key = "020000AA0001";
    let bt_busy_key = "020000AA0002";

    let initial_selected = vec![
        SelectedDeviceRef::new(TransportKind::Usb, usb_key),
        SelectedDeviceRef::new(TransportKind::BtClassic, bt_linked_key),
        SelectedDeviceRef::new(TransportKind::BtClassic, bt_keep_key),
        SelectedDeviceRef::new(TransportKind::BtClassic, bt_busy_key),
    ];

    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.1.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "b8-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::BtClassic],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let welcome = recv_env(&mut ws).await;
    assert!(matches!(welcome.payload, MessageBody::PlatformWelcome(_)));

    // 1. Send versioned selection snapshot followed by inventory; all four auto-register.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 1,
            selection: AgentSelectionState::from_selected(initial_selected),
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                usb_device(usb_key, "PT-P710BT", 0x209D, Some("USB01")),
                bt_device(bt_linked_key, "PT-P710BT", None),
                bt_device(bt_keep_key, "PT-P710BT", Some("SN-KEEP")),
                bt_device(bt_busy_key, "PT-P710BT", Some("SN-BUSY")),
            ],
        }),
    )
    .await;
    answer_probes(&mut ws, 4).await;

    wait_until(|| async {
        let list = srv.state.store.printers().unwrap();
        list.len() == 4 && list.iter().all(|p| p.status == "ready")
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
    let p_bt_keep = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(bt_keep_key))
        .unwrap()
        .clone();
    let p_bt_busy = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with(bt_busy_key))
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

    // Persist print preferences on p_usb & p_bt_keep, and an unresolved job on p_bt_busy.
    seed_print_preference(&srv, &p_usb, "usb-pref");
    seed_print_preference(&srv, &p_bt_keep, "bt-keep-pref");
    seed_unresolved_job(&srv, "job-unresolved-1", &p_bt_busy, "queued");

    // 2. Next inventory:
    //    - usb_key + bt_linked_key are OFFLINE but STILL selected -> MUST keep printer, prefs & manual link
    //    - bt_keep_key is OFFLINE but STILL selected -> MUST keep printer & prefs, marked offline
    //    - bt_busy_key receives an explicit cancellation record while an unresolved job exists ->
    //      MUST stay registered offline ("已取消上报") until the job enters a terminal state.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 2,
            selection: AgentSelectionState::from_selected(vec![
                SelectedDeviceRef::new(TransportKind::Usb, usb_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_linked_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_keep_key),
            ]),
            pending_cancellations: vec![SelectionCancellation {
                id: "b8-cancel-busy".into(),
                transport: TransportKind::BtClassic,
                device_key: bt_busy_key.into(),
                cancelled_at: now(),
                selection_version: 2,
            }],
        }),
    )
    .await;
    let ack_busy = recv_env(&mut ws).await;
    assert!(matches!(
        ack_busy.payload,
        MessageBody::PlatformCancellationAck(ref a) if a.cancellation_ids == vec!["b8-cancel-busy"]
    ));

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory { devices: vec![] }),
    )
    .await;

    wait_until(|| async {
        srv.state
            .store
            .printer(&p_usb.id)
            .unwrap()
            .is_some_and(|p| p.status == "offline")
            && srv
                .state
                .store
                .printer(&p_bt_keep.id)
                .unwrap()
                .is_some_and(|p| p.status == "offline")
            && srv
                .state
                .store
                .printer(&p_bt_busy.id)
                .unwrap()
                .is_some_and(|p| p.last_error.as_deref() == Some("已取消上报"))
    })
    .await;

    let keep_after = srv.state.store.printer(&p_bt_keep.id).unwrap().unwrap();
    assert!(
        srv.state
            .store
            .print_preference(&keep_after)
            .unwrap()
            .is_some(),
        "offline selected printer must keep its print preferences"
    );
    let (_, plist_offline) = srv.admin(Method::GET, "/api/printers", None).await;
    let usb_view = plist_offline
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_str() == Some(p_usb.id.as_str()))
        .unwrap();
    assert_eq!(
        usb_view["channel_link_manual"], true,
        "offline selected printer must keep its manual channel link"
    );

    // 3. Selection file becomes corrupt/unreadable (`unknown: true`) with empty inventory:
    //    platform MUST delete ZERO printers!
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 0,
            selection: AgentSelectionState::Unknown,
            pending_cancellations: vec![],
        }),
    )
    .await;
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory { devices: vec![] }),
    )
    .await;

    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(
        srv.state.store.printers().unwrap().len(),
        3,
        "selection_unknown=true must never delete any printer"
    );

    // 4. Operator explicitly deselects `bt_keep_key` (no unresolved jobs) via snapshot:
    //    platform removes `p_bt_keep`, while keeping `p_usb` (still selected) and `p_bt_busy` (busy).
    send_env(
        &mut ws,
        None,
        MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
            selection_version: 3,
            selection: AgentSelectionState::from_selected(vec![
                SelectedDeviceRef::new(TransportKind::Usb, usb_key),
                SelectedDeviceRef::new(TransportKind::BtClassic, bt_linked_key),
            ]),
            pending_cancellations: vec![SelectionCancellation {
                id: "b8-cancel-keep".into(),
                transport: TransportKind::BtClassic,
                device_key: bt_keep_key.into(),
                cancelled_at: now(),
                selection_version: 3,
            }],
        }),
    )
    .await;
    let ack_keep = recv_env(&mut ws).await;
    assert!(matches!(
        ack_keep.payload,
        MessageBody::PlatformCancellationAck(ref a) if a.cancellation_ids == vec!["b8-cancel-keep"]
    ));

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(usb_key, "PT-P710BT", 0x209D, Some("USB01"))],
        }),
    )
    .await;

    wait_until(|| async { srv.state.store.printer(&p_bt_keep.id).unwrap().is_none() }).await;
    assert!(
        srv.state.store.printer(&p_usb.id).unwrap().is_some(),
        "selected USB printer stays registered"
    );
    assert!(
        srv.state.store.printer(&p_bt_busy.id).unwrap().is_some(),
        "deselected printer with unresolved job stays registered offline"
    );

    // 5. Once `job-unresolved-1` transitions to terminal (`canceled`), `p_bt_busy` is immediately
    //    deleted without needing another inventory.
    let (cancel_status, cancel_body) = srv
        .admin(Method::POST, "/api/jobs/job-unresolved-1/cancel", None)
        .await;
    assert_eq!(cancel_status, StatusCode::OK, "{cancel_body}");
    assert!(
        srv.state.store.printer(&p_bt_busy.id).unwrap().is_none(),
        "cancelled printer must be removed as soon as its last unresolved job terminates"
    );
}

#[tokio::test]
async fn s3_platform_reconciles_redacted_recent_outcome_without_device_key() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "s3-host").await;
    let mut ws1 = srv.connect_ws(&enrolled.agent_token).await;

    let usb_key = "04f9-2086-sn-S3DEV";
    send_env(
        &mut ws1,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.1.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "s3-host".into(),
            transports: vec![TransportKind::Usb],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws1).await;

    send_env(
        &mut ws1,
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
        &mut ws1,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![usb_device(usb_key, "PT-P950NW", 0x2086, Some("S3DEV"))],
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 1 }).await;
    let printer = srv.state.store.printers().unwrap().pop().unwrap();
    seed_unresolved_job(&srv, "job-s3-review", &printer, "needs_review");
    drop(ws1);

    // Agent reconnects after device was deselected: sends redacted `recent_outcomes` with empty
    // `device_key` and `final_raw_status_b64: None`. Platform still reconciles the job by `job_id`.
    let mut ws2 = srv.connect_ws(&enrolled.agent_token).await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.1.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "s3-host".into(),
            transports: vec![TransportKind::Usb],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![RecentJobOutcome {
                job_id: "job-s3-review".into(),
                transport: None,
                device_key: String::new(),
                outcome: JobOutcome::Completed,
                confirmed_pages: 1,
                transmitted_pages: Some(1),
                total_pages: 1,
                message: None,
                final_raw_status_b64: None,
                finished_at: now(),
            }],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws2).await;

    wait_until(|| async {
        srv.state
            .store
            .job("job-s3-review")
            .unwrap()
            .and_then(|j| j.detail)
            .is_some_and(|d| d.contains("已完成 1/1 张"))
    })
    .await;
}

#[tokio::test]
async fn s4_platform_manual_register_rejects_unreported_device() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "s4-host").await;
    let mut ws = srv.connect_ws(&enrolled.agent_token).await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.1.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "s4-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::WifiDirect],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let _ = recv_env(&mut ws).await;

    // Attempt to manually register a device key that the agent has NEVER reported.
    let (status, body) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/devices/register", enrolled.agent_id),
            Some(json!({
                "device_key": "04f9-2086-sn-UNREPORTED",
                "transport": "usb",
                "adapter": "brother_raster",
                "model": "PT-P950NW"
            })),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "manual register must reject unreported devices, got {status}: {body}"
    );
    assert!(
        srv.state.store.printers().unwrap().is_empty(),
        "no printer should be created for an unreported device"
    );
}
