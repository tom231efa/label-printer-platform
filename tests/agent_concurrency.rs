//! Platform-side agent concurrency scheduling, `agent_busy` projection, queue hold, manual-op
//! 409 handling, disconnect/reconnect slot lifecycle, and print-pool capacity awareness tests.

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{
    AgentTestServer, brother_status_32b, ok_probe_result, recv_env, send_env, test_png_b64,
    wait_until,
};
use label_printer_platform::agent::hub::AgentTimingConfig;
use lp_agent_proto::{
    ActiveJobSnapshot, AdapterCapability, AgentCapabilities, AgentHello, AgentInventory, ErrorCode,
    IdentificationConfidence, JobOutcome, JobPhase, JobResult, MessageBody, RawStatusFormat,
    ReportedDevice, TransportCapability, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;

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
    active_jobs: Vec<ActiveJobSnapshot>,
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
            active_jobs,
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

async fn submit_job(srv: &AgentTestServer, printer_id: &str, priority: u8, key: &str) -> String {
    let page = test_png_b64(120, 70);
    let (p_code, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({ "printer_id": printer_id, "pages_base64": [&page], "copies": 1 })),
        )
        .await;
    assert_eq!(p_code, StatusCode::OK, "{preview}");
    let (c_code, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer_id,
                "name": format!("Conc Job {key}"),
                "pages_base64": [&page],
                "copies": 1,
                "priority": priority,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(c_code, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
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
async fn bt_cap_one_serializes_bt_prints_allows_parallel_usb_projects_agent_busy_and_rejects_manual_op()
 {
    let srv = AgentTestServer::start(true).await;
    srv.state.agents.set_timing(AgentTimingConfig {
        manual_op_wait_override: Some(Duration::from_millis(80)),
        ..AgentTimingConfig::default()
    });
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "bt-conc-host").await;
    let mut ws = handshake_with_caps(
        &srv,
        &enrolled.agent_token,
        "bt-conc-host",
        Some(caps_with_bt_adapters(&["hci0"])),
        vec![],
    )
    .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device("020000001001", Some("hci0")),
                bt_device("020000001002", Some("hci0")),
                usb_device("04f9-209d-sn-USB1", "USB1"),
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

    let (_, printers_resp) = srv.admin(Method::GET, "/api/printers", None).await;
    let items = printers_resp.as_array().unwrap();
    let p_bt1 = find_printer_by_key(items, "020000001001")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p_bt2 = find_printer_by_key(items, "020000001002")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p_usb = find_printer_by_key(items, "04f9-209d-sn-USB1")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Submit BT1 first, wait for worker to claim BT1 and send its JobDispatch, then hold BT1 open.
    let job_bt1 = submit_job(&srv, &p_bt1, 50, "conc-bt1-0001").await;
    let raw = brother_status_32b(0x76, 12, 1);
    let dispatch_bt1 = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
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
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame while starting bt1: {other:?}"),
        }
    };
    assert_eq!(dispatch_bt1.job_id, job_bt1);

    // While BT1 holds the single BT slot, enqueue BT2 (same BT adapter) and USB1 (independent).
    let job_bt2 = submit_job(&srv, &p_bt2, 50, "conc-bt2-0001").await;
    let job_usb = submit_job(&srv, &p_usb, 50, "conc-usb-0001").await;

    // USB1 must bypass BT2 immediately (no head-of-line blocking across transports!).
    let dispatch_usb = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
                assert_eq!(
                    req.device_key, "04f9-209d-sn-USB1",
                    "BT2 must not be probed while BT1 holds BT cap=1"
                );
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
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame while running usb: {other:?}"),
        }
    };
    assert_eq!(dispatch_usb.job_id, job_usb);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_usb.clone(),
            device_key: "04f9-209d-sn-USB1".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.job(&job_usb).unwrap().unwrap().status == "completed" })
        .await;

    // While BT1 is still printing:
    // - /api/printers projects BT2 as `agent_busy`, while BT1 stays `ready` (holder) and DB stays `ready`.
    // - /api/queue marks BT2's queued job with `hold.code == "agent_busy"`.
    // - /api/agents reports bt_classic capacity `1 / 1`.
    let (_, p_resp) = srv.admin(Method::GET, "/api/printers", None).await;
    let p_items = p_resp.as_array().unwrap();
    assert_eq!(
        find_printer_by_key(p_items, "020000001001")["status"],
        "ready"
    );
    assert_eq!(
        find_printer_by_key(p_items, "020000001002")["status"],
        "agent_busy"
    );
    assert_eq!(
        find_printer_by_key(p_items, "04f9-209d-sn-USB1")["status"],
        "ready"
    );
    assert_eq!(
        srv.state.store.printer(&p_bt2).unwrap().unwrap().status,
        "ready"
    );

    let (_, q_resp) = srv.admin(Method::GET, "/api/queue", None).await;
    let q_items = q_resp["items"].as_array().unwrap();
    let q_bt2 = q_items
        .iter()
        .find(|j| j["id"] == job_bt2)
        .expect("bt2 job still queued");
    assert_eq!(q_bt2["hold"]["code"], "agent_busy");

    let (_, a_resp) = srv.admin(Method::GET, "/api/agents", None).await;
    let agent = &a_resp["items"][0];
    let bt_cap = agent["capacity"]["transports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["transport"] == "bt_classic")
        .expect("bt capacity view");
    assert_eq!(bt_cap["used"], 1);
    assert_eq!(bt_cap["limit"], 1);

    // Manual probe on BT2 waits briefly then returns 409 `代理繁忙`, never marking BT2 offline.
    let (probe_code, probe_body) = srv
        .admin(Method::POST, format!("/api/printers/{p_bt2}/probe"), None)
        .await;
    assert_eq!(probe_code, StatusCode::CONFLICT, "{probe_body}");
    assert_eq!(probe_body["error"], "代理繁忙");
    assert_eq!(
        srv.state.store.printer(&p_bt2).unwrap().unwrap().status,
        "ready"
    );

    // Complete BT1 -> slot releases -> worker immediately wakes and dispatches BT2.
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_bt1.clone(),
            device_key: "020000001001".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    )
    .await;

    let dispatch_bt2 = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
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
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame while running bt2: {other:?}"),
        }
    };
    assert_eq!(dispatch_bt2.job_id, job_bt2);
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: job_bt2.clone(),
            device_key: "020000001002".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    )
    .await;

    wait_until(|| async {
        srv.state.store.job(&job_bt1).unwrap().unwrap().status == "completed"
            && srv.state.store.job(&job_bt2).unwrap().unwrap().status == "completed"
    })
    .await;

    // After completion, BT2 auto-recovers to `ready` and BT usage returns to 0 / 1.
    wait_until(|| async {
        let (_, p_after) = srv.admin(Method::GET, "/api/printers", None).await;
        find_printer_by_key(p_after.as_array().unwrap(), "020000001002")["status"] == "ready"
    })
    .await;
    let (_, a_after) = srv.admin(Method::GET, "/api/agents", None).await;
    let bt_cap_after = a_after["items"][0]["capacity"]["transports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["transport"] == "bt_classic")
        .unwrap();
    assert_eq!(bt_cap_after["used"], 0);
}

#[tokio::test]
async fn priority_ordering_agent_busy_bounce_reconnect_active_jobs_and_legacy_unlimited() {
    let srv = AgentTestServer::start(true).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "edge-host").await;
    let mut ws = handshake_with_caps(
        &srv,
        &enrolled.agent_token,
        "edge-host",
        Some(caps_with_bt_adapters(&["hci0"])),
        vec![],
    )
    .await;

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device("020000002001", Some("hci0")),
                bt_device("020000002002", Some("hci0")),
                bt_device("020000002003", Some("hci0")),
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
    let p1 = find_printer_by_key(p_items, "020000002001")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p2 = find_printer_by_key(p_items, "020000002002")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let p3 = find_printer_by_key(p_items, "020000002003")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Hold BT slot with p1; enqueue lower-priority p2 then higher-priority p3.
    let raw = brother_status_32b(0x76, 12, 1);
    let j1 = submit_job(&srv, &p1, 50, "edge-j1-0001").await;
    let d1 = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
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
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame: {other:?}"),
        }
    };
    assert_eq!(d1.job_id, j1);

    let j2 = submit_job(&srv, &p2, 40, "edge-j2-0001").await;
    let j3 = submit_job(&srv, &p3, 90, "edge-j3-0001").await;

    // Release p1 -> higher-priority p3 (90) must be dispatched before p2 (40).
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: j1.clone(),
            device_key: "020000002001".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    )
    .await;

    let d_next = loop {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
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
            MessageBody::JobDispatch(d) => break d,
            other => panic!("unexpected frame: {other:?}"),
        }
    };
    assert_eq!(d_next.job_id, j3, "higher priority p3 must run before p2");

    // Simulate defensive agent-side AgentBusy rejection on j3 once -> bounces back to queued cleanly.
    send_env(
        &mut ws,
        None,
        MessageBody::JobResult(JobResult {
            job_id: j3.clone(),
            device_key: "020000002003".into(),
            outcome: JobOutcome::PreStartFailed,
            confirmed_pages: 0,
            transmitted_pages: Some(0),
            total_pages: 1,
            busy: true,
            error_code: Some(ErrorCode::AgentBusy),
            message: Some("代理繁忙".into()),
            final_raw_status_b64: None,
        }),
    )
    .await;

    // Complete both j3 (re-dispatched) and j2 cleanly.
    let mut completed_ids = std::collections::HashSet::new();
    while completed_ids.len() < 2 {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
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
            MessageBody::JobDispatch(d) => {
                completed_ids.insert(d.job_id.clone());
                send_env(
                    &mut ws,
                    None,
                    MessageBody::JobResult(JobResult {
                        job_id: d.job_id,
                        device_key: d.device_key,
                        outcome: JobOutcome::Completed,
                        confirmed_pages: 1,
                        transmitted_pages: Some(1),
                        total_pages: 1,
                        busy: false,
                        error_code: None,
                        message: None,
                        final_raw_status_b64: None,
                    }),
                )
                .await;
            }
            other => panic!("unexpected frame: {other:?}"),
        }
    }
    assert!(completed_ids.contains(&j2));
    assert!(completed_ids.contains(&j3));
    wait_until(|| async {
        srv.state.store.job(&j2).unwrap().unwrap().status == "completed"
            && srv.state.store.job(&j3).unwrap().unwrap().status == "completed"
    })
    .await;
    assert_eq!(
        srv.state.store.printer(&p3).unwrap().unwrap().status,
        "ready"
    );

    // Reconnect with an in-flight active_job snapshot -> p2 immediately shows `agent_busy` until
    // its terminal JobResult arrives.
    drop(ws);
    wait_until(|| async { !srv.state.agents.is_online(&enrolled.agent_id) }).await;

    let mut ws2 = handshake_with_caps(
        &srv,
        &enrolled.agent_token,
        "edge-host",
        Some(caps_with_bt_adapters(&["hci0"])),
        vec![ActiveJobSnapshot {
            job_id: "job-surviving-restart".into(),
            device_key: "020000002001".into(),
            phase: JobPhase::WritingStarted,
            confirmed_pages: 0,
            transmitted_pages: 1,
            total_pages: 1,
            transport: Some(TransportKind::BtClassic),
            adapter_id: Some("hci0".into()),
        }],
    )
    .await;
    send_env(
        &mut ws2,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![
                bt_device("020000002001", Some("hci0")),
                bt_device("020000002002", Some("hci0")),
            ],
        }),
    )
    .await;

    // Wait for inventory reconcile; p2 must reflect `agent_busy` while surviving job holds hci0.
    wait_until(|| async {
        let (_, resp) = srv.admin(Method::GET, "/api/printers", None).await;
        find_printer_by_key(resp.as_array().unwrap(), "020000002002")["status"] == "agent_busy"
    })
    .await;

    // Terminal JobResult clears the reconnected active job slot -> bt capacity returns to 0 / 1
    // and p2 can now be probed immediately without 409 `代理繁忙`.
    send_env(
        &mut ws2,
        None,
        MessageBody::JobResult(JobResult {
            job_id: "job-surviving-restart".into(),
            device_key: "020000002001".into(),
            outcome: JobOutcome::Completed,
            confirmed_pages: 1,
            transmitted_pages: Some(1),
            total_pages: 1,
            busy: false,
            error_code: None,
            message: None,
            final_raw_status_b64: None,
        }),
    )
    .await;
    wait_until(|| async {
        let (_, a) = srv.admin(Method::GET, "/api/agents", None).await;
        a["items"][0]["capacity"]["transports"]
            .as_array()
            .and_then(|arr| arr.iter().find(|t| t["transport"] == "bt_classic"))
            .is_some_and(|t| t["used"] == 0)
    })
    .await;
    let probe_task = tokio::spawn({
        let p2_id = p2.clone();
        let base = srv.base.clone();
        let token = srv.state.config.token.clone();
        let client = srv.client.clone();
        async move {
            client
                .post(format!("{base}/api/printers/{p2_id}/probe"))
                .header("authorization", format!("Bearer {token}"))
                .send()
                .await
                .unwrap()
                .status()
        }
    });
    let probe_env = recv_env(&mut ws2).await;
    if let MessageBody::DeviceProbe(req) = probe_env.payload {
        send_env(
            &mut ws2,
            probe_env.req_id,
            ok_probe_result(
                req.device_key,
                &raw,
                RawStatusFormat::Brother32b,
                "PT-P710BT",
                Some((0x30, 0x76)),
            ),
        )
        .await;
    } else {
        panic!("expected DeviceProbe after slot release, got {probe_env:?}");
    }
    assert_eq!(probe_task.await.unwrap(), StatusCode::OK);
    let (_, p_final) = srv.admin(Method::GET, "/api/printers", None).await;
    assert_eq!(
        find_printer_by_key(p_final.as_array().unwrap(), "020000002002")["status"],
        "ready"
    );
    drop(ws2);

    // Legacy agent connecting WITHOUT `capabilities` has no capacity cap (`capacity: null`).
    let (_, code_legacy) = srv.issue_pair_code().await;
    let legacy = srv.enroll(&code_legacy, "legacy-host").await;
    let _ws_legacy =
        handshake_with_caps(&srv, &legacy.agent_token, "legacy-host", None, vec![]).await;
    let (_, a_resp) = srv.admin(Method::GET, "/api/agents", None).await;
    let legacy_view = a_resp["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["agent_id"] == legacy.agent_id)
        .unwrap();
    assert!(legacy_view["capacity"].is_null());
}
