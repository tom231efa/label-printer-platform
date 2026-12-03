//! Platform-side local-agent integration tests: schema v8 migration, installer downloads,
//! pair-code enrollment & rate limiting, WebSocket auth/versioning/heartbeat, automatic device
//! registration, display-name preservation, Editor Lite auto-switch, and remote uninstall.

#[path = "common/agent_harness.rs"]
mod harness;

use futures_util::StreamExt;
use harness::{
    AgentTestServer, brother_status_32b, epson_status_78b, ok_probe_result, recv_env, send_env,
    test_png_b64, wait_until,
};
use label_printer_platform::{
    agent::{
        auto_printer_name,
        hub::{AgentTimingConfig, ENROLL_SOURCE_LIMIT, ENROLL_WINDOW},
        store as agent_store,
    },
    model::{Page, PrinterInput},
    store::{SCHEMA_VERSION, Store},
};
use lp_agent_proto::{
    AgentDeviceEvent, AgentHello, AgentInventory, DeviceEventKind, EnrollRequest, ErrorCode,
    IdentificationConfidence, MessageBody, RawStatusFormat, ReportedDevice, SwitchEditorLiteResult,
    TransportKind, WS_SUBPROTOCOL, messages::AgentUninstallResult,
};
use reqwest::{Method, StatusCode};
use rusqlite::Connection;
use serde_json::json;
use std::{path::PathBuf, time::Duration};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};

fn reported_brother(
    key: &str,
    serial: &str,
    confidence: IdentificationConfidence,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04f9),
        pid: Some(0x2086),
        ieee1284_mfg: Some("Brother".into()),
        ieee1284_mdl: Some("PT-P950".into()),
        serial: Some(serial.into()),
        port_path: Some("1-1".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some("PT-P950NW".into()),
        adapter: Some("brother_raster".into()),
        protocol_family: Some("pt_p900".into()),
        editor_lite: false,
        identification_confidence: confidence,
        adapter_id: None,
        wifi_direct: None,
    }
}

#[test]
fn v7_database_upgrades_losslessly_to_v8_with_agent_tables() {
    const { assert!(SCHEMA_VERSION >= 8) };
    let dir = PathBuf::from("work/tests");
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join(format!("agent-v7-to-v8-{}.db", uuid::Uuid::new_v4()));
    {
        // Build a valid v7 database by opening fresh, inserting data, dropping v8 tables & setting user_version = 7.
        let store = Store::open(&db_path).unwrap();
        store
            .add_printer(PrinterInput {
                name: "Existing LAN Printer".into(),
                manufacturer: "Brother".into(),
                model: "PT-P950NW".into(),
                location: "Desk".into(),
                adapter: "brother_raster".into(),
                endpoint: "tcp://192.168.1.99:9100".into(),
                web_url: None,
                media_width_mm: Some(12),
                enabled: true,
            })
            .unwrap();
        drop(store);

        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS agent_manual_channel_links;
             DROP TABLE IF EXISTS agent_pair_codes;
             DROP TABLE IF EXISTS agents;
             PRAGMA user_version = 7;",
        )
        .unwrap();
    }

    let upgraded = Store::open(&db_path).unwrap();
    let printers = upgraded.printers().unwrap();
    assert_eq!(printers.len(), 1);
    assert_eq!(printers[0].config.name, "Existing LAN Printer");
    let issued = agent_store::issue_default_pair_code(&upgraded).unwrap();
    assert!(!issued.pair_code.is_empty());

    let conn = Connection::open(&db_path).unwrap();
    let ver: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ver, SCHEMA_VERSION);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn dist_download_enforces_whitelist_missing_404_and_installer_flags() {
    let srv = AgentTestServer::start(false).await;

    // Empty dist dir -> both scripts 404, installers both false.
    let r = srv
        .client
        .get(format!("{}/agent/install.sh", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    let (_, list) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(
        list["installers"],
        json!({"linux": false, "windows": false})
    );

    // Create install.sh and binary; keep install.ps1 absent.
    std::fs::write(srv.dist_dir.join("install.sh"), "#!/bin/sh\necho ok\n").unwrap();
    std::fs::write(
        srv.dist_dir.join("SHA256SUMS"),
        "deadbeef  lp-agent-linux-x86_64\n",
    )
    .unwrap();
    std::fs::write(srv.dist_dir.join("secret.txt"), "do-not-serve").unwrap();

    let (_, list) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(list["installers"], json!({"linux": true, "windows": false}));

    // Unauthenticated download of whitelisted script & SHA256SUMS works.
    let sh = srv
        .client
        .get(format!("{}/agent/install.sh", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(sh.status(), StatusCode::OK);
    assert!(sh.text().await.unwrap().contains("echo ok"));

    let sums = srv
        .client
        .get(format!("{}/agent/download/SHA256SUMS", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(sums.status(), StatusCode::OK);

    // Non-whitelisted files & path traversal rejected with 404.
    for bad in [
        "/agent/install.ps1",
        "/agent/download/secret.txt",
        "/agent/download/..%2Fsecret.txt",
        "/agent/download/lp-agent-linux-x86_64",
    ] {
        let resp = srv
            .client
            .get(format!("{}{bad}", srv.base))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "path {bad}");
    }
}

#[tokio::test]
async fn enrollment_one_time_expiry_audit_redaction_and_rate_limit() {
    let srv = AgentTestServer::start(false).await;
    let (_id1, code1) = srv.issue_pair_code().await;

    // Successful enrollment.
    let enrolled = srv.enroll(&code1, "lab-pc-01").await;
    assert!(!enrolled.agent_id.is_empty());
    assert!(!enrolled.agent_token.is_empty());

    // Replay of same pair code rejected.
    let replay = srv
        .post_enroll(&EnrollRequest {
            pair_code: code1.clone(),
            hostname: "lab-pc-01".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            agent_version: "0.1.0".into(),
            transports: vec![TransportKind::Usb],
        })
        .await;
    assert_eq!(replay.status(), StatusCode::UNAUTHORIZED);

    // Expired pair code rejected.
    let (id2, code2) = srv.issue_pair_code().await;
    agent_store::force_expire_pair_code_for_test(&srv.state.store, &id2).unwrap();
    let expired = srv
        .post_enroll(&EnrollRequest {
            pair_code: code2.clone(),
            hostname: "lab-pc-02".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            agent_version: "0.1.0".into(),
            transports: vec![TransportKind::Usb],
        })
        .await;
    assert_eq!(expired.status(), StatusCode::UNAUTHORIZED);

    // Audit log must never contain plaintext pair codes or agent token.
    let (_, audit) = srv.admin(Method::GET, "/api/audit?limit=100", None).await;
    let audit_text = audit.to_string();
    assert!(!audit_text.contains(&code1));
    assert!(!audit_text.contains(&code2));
    assert!(!audit_text.contains(&enrolled.agent_token));

    // Rate limit kicks in after ENROLL_SOURCE_LIMIT failures and recovers after window elapses.
    let bad_req = EnrollRequest {
        pair_code: "WRONG-CODE".into(),
        hostname: "attacker".into(),
        os: "linux".into(),
        arch: "x86_64".into(),
        agent_version: "0.1.0".into(),
        transports: vec![TransportKind::Usb],
    };
    for _ in 0..ENROLL_SOURCE_LIMIT {
        let _ = srv.post_enroll(&bad_req).await;
    }
    let limited = srv.post_enroll(&bad_req).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key("retry-after"));

    // Advancing limiter clock restores enrollment.
    srv.state
        .agents
        .advance_enroll_clock(ENROLL_WINDOW + Duration::from_secs(1));
    let (_, code3) = srv.issue_pair_code().await;
    let ok = srv.enroll(&code3, "lab-pc-03").await;
    assert!(!ok.agent_id.is_empty());
}

#[tokio::test]
async fn ws_auth_version_negotiation_catalog_and_heartbeat_idle_offline() {
    let srv = AgentTestServer::start(false).await;
    srv.state.agents.set_timing(AgentTimingConfig {
        heartbeat_secs: 20,
        idle_timeout_secs: 45,
        heartbeat_override: Some(Duration::from_millis(40)),
        idle_timeout_override: Some(Duration::from_millis(140)),
        manual_op_wait_override: None,
    });

    // Missing / invalid bearer token rejected with 401 before upgrade.
    let unauth = srv
        .client
        .get(format!("{}/api/agent/ws", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "hb-host").await;

    // Catalog endpoint requires valid agent token and matches integrity check.
    let cat_unauth = srv
        .client
        .get(format!("{}/api/agent/catalog", srv.base))
        .send()
        .await
        .unwrap();
    assert_eq!(cat_unauth.status(), StatusCode::UNAUTHORIZED);
    let cat_ok = srv
        .client
        .get(format!("{}/api/agent/catalog", srv.base))
        .bearer_auth(&enrolled.agent_token)
        .send()
        .await
        .unwrap();
    assert_eq!(cat_ok.status(), StatusCode::OK);
    let catalog: lp_agent_proto::AgentCatalog =
        serde_json::from_slice(&cat_ok.bytes().await.unwrap()).unwrap();
    assert!(catalog.verify_integrity().is_ok());

    // Incompatible protocol version returns ProtocolUnsupported error frame and closes.
    let mut bad_ws = srv.connect_ws(&enrolled.agent_token).await;
    send_env(
        &mut bad_ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 99,
            min_protocol_version: 99,
            agent_version: "9.0.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "hb-host".into(),
            transports: vec![TransportKind::Usb],
            catalog_hash: None,
            capabilities: None,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![],
        }),
    )
    .await;
    let err_env = recv_env(&mut bad_ws).await;
    match err_env.payload {
        MessageBody::Error(e) => assert_eq!(e.code, ErrorCode::ProtocolUnsupported),
        other => panic!("expected ProtocolUnsupported, got {other:?}"),
    }
    drop(bad_ws);

    // Valid handshake + register a printer, then stop answering pings -> agent times out and printer goes offline.
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "hb-host").await;
    let dev = reported_brother(
        "04f9-2086-sn-HB01",
        "HB01",
        IdentificationConfidence::Confirmed,
    );
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory { devices: vec![dev] }),
    )
    .await;

    // Answer the initial probe so printer becomes ready.
    let probe_env = recv_env(&mut ws).await;
    assert!(matches!(probe_env.payload, MessageBody::DeviceProbe(_)));
    send_env(
        &mut ws,
        probe_env.req_id,
        ok_probe_result(
            "04f9-2086-sn-HB01",
            &brother_status_32b(0x70, 12, 1),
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

    // Stay completely silent (do not read/pong) -> server idle timeout fires.
    wait_until(|| async { !srv.state.agents.is_online(&enrolled.agent_id) }).await;
    let p = &srv.state.store.printers().unwrap()[0];
    assert_eq!(p.status, "offline");
    drop(ws);
}

#[tokio::test]
async fn auto_registration_rename_preservation_hotplug_candidate_editor_lite_and_scope() {
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "shop-01").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "shop-01").await;

    // Two same-model Confirmed devices + one Candidate device + one Editor Lite device.
    let dev_a = reported_brother(
        "04f9-2086-sn-AAA1",
        "AAA1",
        IdentificationConfidence::Confirmed,
    );
    let dev_b = reported_brother(
        "04f9-2086-sn-BBB2",
        "BBB2",
        IdentificationConfidence::Confirmed,
    );
    let mut dev_cand = reported_brother(
        "04b8-0705-sn-CAND",
        "CAND",
        IdentificationConfidence::Candidate,
    );
    dev_cand.vid = Some(0x04b8);
    dev_cand.pid = Some(0x0705);
    dev_cand.manufacturer = Some("Epson".into());
    dev_cand.model = Some("LW-Z5000".into());
    dev_cand.adapter = Some("epson_labelworks".into());

    let dev_el = ReportedDevice {
        device_key: "04f9-2065-sn-EL01".into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04f9),
        pid: Some(0x2065),
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: Some("EL01".into()),
        port_path: Some("1-3".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some("PT-P750W".into()),
        adapter: Some("brother_raster".into()),
        protocol_family: Some("pt_p700".into()),
        editor_lite: true,
        identification_confidence: IdentificationConfidence::EditorLite,
        adapter_id: None,
        wifi_direct: None,
    };

    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![dev_a.clone(), dev_b.clone(), dev_cand.clone(), dev_el],
        }),
    )
    .await;

    // Handle outbound requests: SwitchEditorLite for EL01 + Probes for AAA1, BBB2, and switched EL01 (identify + align).
    let mut saw_el_switch = false;
    let mut handled = 0;
    while handled < 5 {
        let env = recv_env(&mut ws).await;
        match env.payload {
            MessageBody::DeviceSwitchEditorLite(req) => {
                assert_eq!(req.device_key, "04f9-2065-sn-EL01");
                saw_el_switch = true;
                send_env(
                    &mut ws,
                    env.req_id,
                    MessageBody::DeviceSwitchEditorLiteResult(SwitchEditorLiteResult {
                        device_key: req.device_key,
                        ok: true,
                        new_device_key: Some("04f9-2062-sn-EL01".into()),
                        error_code: None,
                        error_message: None,
                    }),
                )
                .await;
                handled += 1;
            }
            MessageBody::DeviceProbe(req) => {
                let (mc, hint) = if req.device_key == "04f9-2062-sn-EL01" {
                    (0x68, "PT-P750W")
                } else {
                    (0x70, "PT-P950NW")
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
                handled += 1;
            }
            other => panic!("unexpected platform message: {other:?}"),
        }
    }
    assert!(saw_el_switch);

    // Wait for Editor Lite post-registration probe (answer if it arrives) and 3 auto-registered printers.
    wait_until(|| async { srv.state.store.printers().unwrap().len() == 3 }).await;
    let printers = srv.state.store.printers().unwrap();
    let p_a = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with("04f9-2086-sn-AAA1"))
        .unwrap();
    let p_b = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with("04f9-2086-sn-BBB2"))
        .unwrap();
    let p_el = printers
        .iter()
        .find(|p| p.config.endpoint.ends_with("04f9-2062-sn-EL01"))
        .unwrap();
    assert_eq!(
        p_a.config.name,
        auto_printer_name("PT-P950NW", "04f9-2086-sn-AAA1")
    );
    assert_eq!(
        p_b.config.name,
        auto_printer_name("PT-P950NW", "04f9-2086-sn-BBB2")
    );
    assert_ne!(p_a.config.name, p_b.config.name);
    assert_eq!(p_el.config.model, "PT-P750W");
    // Candidate device must NOT have auto-registered.
    assert!(
        !printers
            .iter()
            .any(|p| p.config.endpoint.ends_with("04b8-0705-sn-CAND"))
    );

    // Rename printer A and rename agent, then re-report inventory -> custom names preserved.
    let mut updated_a = serde_json::to_value(&p_a.config).unwrap();
    updated_a["name"] = json!("前台主打印机");
    let (code, _) = srv
        .admin(
            Method::PUT,
            &format!("/api/printers/{}", p_a.id),
            Some(updated_a),
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    let (code, _) = srv
        .admin(
            Method::PATCH,
            &format!("/api/agents/{}", enrolled.agent_id),
            Some(json!({"name": "前台工位电脑"})),
        )
        .await;
    assert_eq!(code, StatusCode::OK);

    // Unplug AAA1 -> printer stays in list as offline.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: "04f9-2086-sn-AAA1".into(),
            transport: TransportKind::Usb,
            device: None,
        }),
    )
    .await;
    wait_until(|| async { srv.state.store.printer(&p_a.id).unwrap().unwrap().status == "offline" })
        .await;

    // Re-plug AAA1 -> maps back to the SAME printer ID & keeps custom name.
    send_env(
        &mut ws,
        None,
        MessageBody::AgentDeviceEvent(AgentDeviceEvent {
            kind: DeviceEventKind::Attached,
            device_key: "04f9-2086-sn-AAA1".into(),
            transport: TransportKind::Usb,
            device: Some(dev_a),
        }),
    )
    .await;
    loop {
        let re_probe = recv_env(&mut ws).await;
        if let MessageBody::DeviceProbe(req) = re_probe.payload
            && req.device_key == "04f9-2086-sn-AAA1"
        {
            send_env(
                &mut ws,
                re_probe.req_id,
                ok_probe_result(
                    req.device_key,
                    &brother_status_32b(0x70, 12, 1),
                    RawStatusFormat::Brother32b,
                    "PT-P950NW",
                    Some((0x30, 0x70)),
                ),
            )
            .await;
            break;
        }
    }
    wait_until(|| async { srv.state.store.printer(&p_a.id).unwrap().unwrap().status == "ready" })
        .await;
    let p_a_after = srv.state.store.printer(&p_a.id).unwrap().unwrap();
    assert_eq!(p_a_after.config.name, "前台主打印机");
    assert_eq!(srv.state.store.printers().unwrap().len(), 3);

    // Operator manually registers the Candidate Epson device once.
    let reg_task = srv.admin(
        Method::POST,
        format!("/api/agents/{}/devices/register", enrolled.agent_id),
        Some(json!({
            "device_key": "04b8-0705-sn-CAND",
            "adapter": "epson_labelworks",
            "model": "LW-Z5000"
        })),
    );
    let probe_cand = async {
        loop {
            let env = recv_env(&mut ws).await;
            if let MessageBody::DeviceProbe(req) = env.payload
                && req.device_key == "04b8-0705-sn-CAND"
            {
                send_env(
                    &mut ws,
                    env.req_id,
                    ok_probe_result(
                        req.device_key,
                        &epson_status_78b(5, 0, 0, 0, 0),
                        RawStatusFormat::EpsonBinary78b,
                        "LW-Z5000",
                        None,
                    ),
                )
                .await;
                break;
            }
        }
    };
    let ((reg_status, reg_body), ()) = tokio::join!(reg_task, probe_cand);
    assert_eq!(reg_status, StatusCode::CREATED, "{reg_body}");
    assert_eq!(reg_body["model"], "LW-Z5000");

    // Scope guard: reject non-USB models via agent://.../usb/...
    for (adapter, model) in [
        ("brother_raster", "PT-P320BT"),
        ("brother_raster", "PT-P300BT"),
        ("epson_labelworks", "LW-C410"),
    ] {
        let (bad_code, _) = srv
            .admin(
                Method::POST,
                &format!("/api/agents/{}/devices/register", enrolled.agent_id),
                Some(json!({
                    "device_key": "04f9-0001-sn-BAD",
                    "adapter": adapter,
                    "model": model
                })),
            )
            .await;
        assert_eq!(bad_code, StatusCode::BAD_REQUEST, "{adapter}/{model}");
    }

    // Reconnect agent -> custom agent name preserved.
    drop(ws);
    wait_until(|| async { !srv.state.agents.is_online(&enrolled.agent_id) }).await;
    let (_ws2, _) = srv
        .handshake(&enrolled.agent_token, "shop-01-renamed-host")
        .await;
    let (_, agents_list) = srv.admin(Method::GET, "/api/agents", None).await;
    assert_eq!(agents_list["items"][0]["name"], "前台工位电脑");
}

#[tokio::test]
async fn remote_uninstall_blocks_unresolved_jobs_handles_refusal_online_offline_and_agent_removed()
{
    let srv = AgentTestServer::start(false).await;
    let (_, code) = srv.issue_pair_code().await;
    let enrolled = srv.enroll(&code, "uninstall-host").await;
    let (mut ws, _) = srv.handshake(&enrolled.agent_token, "uninstall-host").await;

    // Register one printer owned by this agent.
    let ep = format!("agent://{}/usb/04f9-2086-sn-UN01", enrolled.agent_id);
    let printer = srv
        .state
        .store
        .add_printer(PrinterInput {
            name: "PT-P950NW-UN01".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: String::new(),
            adapter: "brother_raster".into(),
            endpoint: ep,
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();

    // Queue an unresolved job via HTTP -> uninstall must be blocked with 409.
    let (jc, jbody) = srv
        .admin(
            Method::POST,
            "/api/jobs",
            Some(json!({
                "printer_id": printer.id,
                "name": "Pending Job",
                "document_format": "image/png",
                "copies": 1,
                "payload_base64": test_png_b64(100, 150),
                "idempotency_key": "un-job-1"
            })),
        )
        .await;
    assert_eq!(jc, StatusCode::CREATED, "{jbody}");
    let job_id = jbody["id"].as_str().unwrap().to_owned();
    let (code, body) = srv
        .admin(
            Method::POST,
            format!("/api/agents/{}/uninstall", enrolled.agent_id),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");

    // Cancel the job so history remains but no unresolved jobs remain.
    let (cc, cbody) = srv
        .admin(Method::POST, format!("/api/jobs/{job_id}/cancel"), None)
        .await;
    assert_eq!(cc, StatusCode::OK, "{cbody}");

    // Online agent refuses uninstall (accepted: false) -> agent and printer are kept.
    let refuse_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/uninstall", enrolled.agent_id),
        None,
    );
    let refuse_ws = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(env.payload, MessageBody::AgentUninstall(_)));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::AgentUninstallResult(AgentUninstallResult {
                accepted: false,
                error_code: Some(ErrorCode::DeviceBusyPrinting),
                error_message: Some("代理忙碌，拒绝卸载".into()),
            }),
        )
        .await;
    };
    let ((refuse_code, _), ()) = tokio::join!(refuse_http, refuse_ws);
    assert_eq!(refuse_code, StatusCode::CONFLICT);
    assert!(srv.state.store.printer(&printer.id).unwrap().is_some());

    // Online agent accepts uninstall -> token revoked (tombstone), printer deleted, job history kept.
    let accept_http = srv.admin(
        Method::POST,
        format!("/api/agents/{}/uninstall", enrolled.agent_id),
        None,
    );
    let accept_ws = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(env.payload, MessageBody::AgentUninstall(_)));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::AgentUninstallResult(AgentUninstallResult {
                accepted: true,
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((ok_code, ok_body), ()) = tokio::join!(accept_http, accept_ws);
    assert_eq!(ok_code, StatusCode::OK, "{ok_body}");
    assert_eq!(ok_body["online_uninstalled"], true);
    assert_eq!(ok_body["removed_printers"], 1);
    assert!(srv.state.store.printer(&printer.id).unwrap().is_none());
    assert_eq!(srv.state.store.jobs(&Page::default()).unwrap()["total"], 1);
    drop(ws);

    // Removed agent reconnects with old token -> receives ErrorCode::AgentRemoved and socket closes.
    let mut req = format!("{}/api/agent/ws", srv.ws_base)
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {}", enrolled.agent_token)).unwrap(),
    );
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(WS_SUBPROTOCOL),
    );
    let (mut removed_ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let frame = recv_env(&mut removed_ws).await;
    match frame.payload {
        MessageBody::Error(e) => assert_eq!(e.code, ErrorCode::AgentRemoved),
        other => panic!("expected AgentRemoved, got {other:?}"),
    }
    let next = timeout(Duration::from_secs(2), removed_ws.next())
        .await
        .unwrap();
    assert!(matches!(next, None | Some(Ok(Message::Close(_)))));

    // Offline agent uninstall works immediately without waiting for WS.
    let (_, code2) = srv.issue_pair_code().await;
    let offline = srv.enroll(&code2, "offline-host").await;
    let (off_code, off_body) = srv
        .admin(
            Method::POST,
            &format!("/api/agents/{}/uninstall", offline.agent_id),
            None,
        )
        .await;
    assert_eq!(off_code, StatusCode::OK, "{off_body}");
    assert_eq!(off_body["online_uninstalled"], false);
}
