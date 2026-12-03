//! Schema v8 -> v9 lossless upgrade and platform-restart persistence tests for manual channel
//! linking:
//! - Opens a real Schema v8 SQLite database, upgrades cleanly to v9 without data loss
//! - Links USB + BT printers and verifies migration of printer_print_preferences,
//!   native_batches, native_batch_variants, and editor_resources
//! - Reopens DB from scratch (platform restart) and reconnects the agent with ONLY BT online,
//!   verifying the BT channel still binds to the kept USB printer.

#[path = "common/agent_harness.rs"]
mod harness;

use harness::{brother_status_32b, ok_probe_result, recv_env, send_env, wait_until};
use label_printer_platform::{
    AppState, api,
    config::Config,
    model::{digest_hex, now},
    print_settings::{CutMode, PrintMode, PrintSettings},
    store::{SCHEMA_VERSION, Store},
};
use lp_agent_proto::{
    AgentHello, AgentInventory, IdentificationConfidence, MessageBody, RawStatusFormat,
    ReportedDevice, TransportKind,
};
use reqwest::StatusCode;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::PathBuf};
use tokio::net::TcpListener;

async fn get_json(client: &reqwest::Client, url: &str, token: &str) -> Value {
    let resp = client.get(url).bearer_auth(token).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    serde_json::from_str(&resp.text().await.unwrap()).unwrap()
}

#[tokio::test]
async fn manual_link_survives_platform_restart_and_v8_database_upgrades_cleanly() {
    let dir = std::env::temp_dir().join(format!("lp-link-restart-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path: PathBuf = dir.join("platform.db");
    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());

    let agent_id = "ag_v8legacy001";
    let agent_token = "tok_v8legacy_secret_00000000000000000000000000000000";
    let usb_id = uuid::Uuid::new_v4().to_string();
    let bt_id = uuid::Uuid::new_v4().to_string();
    let usb_ep = format!("agent://{agent_id}/usb/04f9-209d-sn-V8UPG");
    let bt_ep = format!("agent://{agent_id}/bt_classic/020000008801");
    let batch_id = uuid::Uuid::new_v4().to_string();
    let tpl_id = uuid::Uuid::new_v4().to_string();
    {
        let raw = Connection::open(&db_path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL DEFAULT 0,
               payload_pruned_at INTEGER, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 0,
               batch_id TEXT);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE editor_resources(
               id TEXT PRIMARY KEY, kind TEXT NOT NULL, editor_kind TEXT NOT NULL DEFAULT 'mono',
               name TEXT NOT NULL, data TEXT NOT NULL, summary TEXT NOT NULL,
               revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE print_batches(id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, job_ids TEXT NOT NULL);
             CREATE TABLE editor_drafts(
               id TEXT PRIMARY KEY, editor_kind TEXT NOT NULL DEFAULT 'mono',
               name TEXT NOT NULL, snapshot TEXT NOT NULL, summary TEXT NOT NULL,
               revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE platform_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 1);
             CREATE TABLE printer_print_preferences(
               printer_id TEXT PRIMARY KEY, data TEXT NOT NULL, job_id TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE native_batches(
               id TEXT PRIMARY KEY, idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               name TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL,
               mode TEXT NOT NULL DEFAULT 'static_split', state TEXT NOT NULL DEFAULT 'settled',
               allocation TEXT);
             CREATE TABLE native_batch_variants(
               batch_id TEXT NOT NULL, variant_id TEXT NOT NULL, profile_key TEXT NOT NULL,
               data TEXT NOT NULL, payload BLOB NOT NULL, payload_pruned_at INTEGER,
               PRIMARY KEY(batch_id, variant_id));
             CREATE TABLE editor_assets(
               id TEXT PRIMARY KEY, mime_type TEXT NOT NULL, width INTEGER NOT NULL,
               height INTEGER NOT NULL, byte_len INTEGER NOT NULL, bytes BLOB NOT NULL,
               created_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL);
             CREATE TABLE agents(
               agent_id TEXT PRIMARY KEY, name TEXT NOT NULL, custom_name INTEGER NOT NULL DEFAULT 0,
               hostname TEXT NOT NULL, os TEXT NOT NULL, arch TEXT NOT NULL,
               agent_version TEXT NOT NULL, transports TEXT NOT NULL,
               token_hash TEXT NOT NULL UNIQUE, created_at INTEGER NOT NULL,
               last_seen_at INTEGER, removed_at INTEGER);
             CREATE TABLE agent_pair_codes(
               id TEXT PRIMARY KEY, code_hash TEXT NOT NULL UNIQUE,
               created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL,
               used_at INTEGER, used_by_agent_id TEXT);
             PRAGMA user_version = 8;",
        )
        .unwrap();

        let ts = now();
        raw.execute(
            "INSERT INTO agents(agent_id,name,custom_name,hostname,os,arch,agent_version,transports,token_hash,created_at)
             VALUES(?1,'v8-host',0,'v8-host','linux','x86_64','0.2.0','[\"usb\",\"bt_classic\"]',?2,?3)",
            params![agent_id, digest_hex(agent_token.as_bytes()), ts],
        )
        .unwrap();
        for (pid, name, ep) in [(&usb_id, "USB-V8", &usb_ep), (&bt_id, "BT-V8", &bt_ep)] {
            let p_json = json!({
                "id": pid, "name": name, "manufacturer": "Brother", "model": "PT-P710BT",
                "location": "", "adapter": "brother_raster", "endpoint": ep, "web_url": null,
                "media_width_mm": 12, "enabled": true, "capabilities": {}, "status": "offline",
                "last_seen": null, "last_error": null, "created_at": ts
            });
            raw.execute(
                "INSERT INTO printers(id,data) VALUES(?1,?2)",
                params![pid, p_json.to_string()],
            )
            .unwrap();
        }
        let pref = json!({
            "settings": PrintSettings {
                mode: PrintMode::HighResolution,
                cut_mode: CutMode::AfterJob,
                ..Default::default()
            },
            "adapter": "brother_raster",
            "model": "PT-P710BT",
            "media_width_mm": 12
        });
        raw.execute(
            "INSERT INTO printer_print_preferences(printer_id,data,job_id,updated_at) VALUES(?1,?2,'j-pref',?3)",
            params![bt_id, pref.to_string(), ts],
        )
        .unwrap();
        let batch_meta = json!({
            "id": batch_id, "name": "Pool Batch", "strategy": "model_and_media",
            "reference_printer_id": bt_id, "total_pages": 2, "source_pages": 1,
            "copies": 2, "output_order": [0, 0], "split": false, "job_ids": [], "created_at": ts
        });
        let alloc = json!({
            "priority": 50,
            "reference_snapshot": {
                "id": bt_id, "name": "BT-V8", "manufacturer": "Brother", "model": "PT-P710BT",
                "location": "", "adapter": "brother_raster", "endpoint": bt_ep, "web_url": null,
                "media_width_mm": 12, "enabled": true, "capabilities": {}, "status": "offline",
                "last_seen": null, "last_error": null, "created_at": ts
            },
            "media_signature": "sig",
            "targets": [{"printer_id": bt_id, "target_fingerprint": "old-bt-fp", "media_signature": "sig"}],
            "unassigned_ranges": [],
            "next_chunk_index": 0,
            "canceled": false,
            "canceled_pages": 0,
            "failed_printers": { bt_id.clone(): ts }
        });
        raw.execute(
            "INSERT INTO native_batches(id,idem,fingerprint,name,created_at,data,mode,state,allocation)
             VALUES(?1,'idem-b1','fp-b1','Pool Batch',?2,?3,'dynamic_copies','settled',?4)",
            params![batch_id, ts, batch_meta.to_string(), alloc.to_string()],
        )
        .unwrap();
        let var_meta = json!({
            "variant_id": "primary",
            "representative_printer_id": bt_id,
            "profile_key": "pk",
            "adapter": "brother_raster",
            "settings": PrintSettings::default(),
            "source_pages": 1
        });
        raw.execute(
            "INSERT INTO native_batch_variants(batch_id,variant_id,profile_key,data,payload)
             VALUES(?1,'primary','pk',?2,X'00')",
            params![batch_id, var_meta.to_string()],
        )
        .unwrap();
        let tpl_data = json!({ "printer_id": bt_id, "schema_version": 1 });
        raw.execute(
            "INSERT INTO editor_resources(id,kind,editor_kind,name,data,summary,revision,updated_at)
             VALUES(?1,'template','mono','旧模板',?2,'{}',1,?3)",
            params![tpl_id, tpl_data.to_string(), ts],
        )
        .unwrap();
    }

    let make_cfg = || Config {
        listen: "127.0.0.1:0".into(),
        database: db_path.clone(),
        token: token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    };

    {
        let state = AppState::new(make_cfg()).unwrap();
        assert_eq!(state.store.printers().unwrap().len(), 2);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                api::router(state.clone()).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let resp = client
            .post(format!("http://{addr}/api/printers/{usb_id}/channel-link"))
            .bearer_auth(&token)
            .header("content-type", "application/json")
            .body(json!({ "target_printer_id": bt_id }).to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        drop(resp);
        drop(client);
        server.abort();
        let _ = server.await;
    }

    // Reopen DB from scratch (simulating platform restart).
    drop(Store::open(&db_path).unwrap());
    let restarted = AppState::new(make_cfg()).unwrap();
    assert_eq!(restarted.store.printers().unwrap().len(), 1);
    let kept = restarted.store.printer(&usb_id).unwrap().unwrap();
    let (migrated_pref, _) = restarted
        .store
        .print_preference(&kept)
        .unwrap()
        .expect("BT print preference migrated to USB");
    assert_eq!(migrated_pref.settings.mode, PrintMode::HighResolution);
    assert_eq!(migrated_pref.settings.cut_mode, CutMode::AfterJob);

    {
        let raw = Connection::open(&db_path).unwrap();
        let ver: i32 = raw
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, SCHEMA_VERSION);
        let (bdata, balloc): (String, String) = raw
            .query_row(
                "SELECT data, allocation FROM native_batches WHERE id = ?1",
                [&batch_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let bdata_v: Value = serde_json::from_str(&bdata).unwrap();
        let balloc_v: Value = serde_json::from_str(&balloc).unwrap();
        assert_eq!(bdata_v["reference_printer_id"], usb_id);
        assert_eq!(balloc_v["reference_snapshot"]["id"], usb_id);
        assert_eq!(balloc_v["targets"][0]["printer_id"], usb_id);
        assert_eq!(
            balloc_v["targets"][0]["target_fingerprint"],
            kept.config.target_fingerprint()
        );
        assert!(balloc_v["failed_printers"].as_object().unwrap().is_empty());

        let vdata: String = raw
            .query_row(
                "SELECT data FROM native_batch_variants WHERE batch_id = ?1 AND variant_id = 'primary'",
                [&batch_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&vdata).unwrap()["representative_printer_id"],
            usb_id
        );

        let tdata: String = raw
            .query_row(
                "SELECT data FROM editor_resources WHERE id = ?1",
                [&tpl_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&tdata).unwrap()["printer_id"],
            usb_id
        );
    }

    // Reconnect agent after restart with ONLY BT online -> binds to kept USB printer!
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state_for_srv = restarted.clone();
    let server = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            api::router(state_for_srv).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let before_reconnect = get_json(&client, &format!("http://{addr}/api/printers"), &token).await;
    assert_eq!(before_reconnect.as_array().unwrap().len(), 1);
    assert_eq!(before_reconnect[0]["channel_link_manual"], true);
    assert_eq!(
        before_reconnect[0]["agent_channels"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let mut ws_req =
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(format!(
            "ws://{addr}/api/agent/ws"
        ))
        .unwrap();
    ws_req.headers_mut().insert(
        "Authorization",
        tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&format!(
            "Bearer {agent_token}"
        ))
        .unwrap(),
    );
    ws_req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        tokio_tungstenite::tungstenite::http::HeaderValue::from_static(
            lp_agent_proto::WS_SUBPROTOCOL,
        ),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(ws_req).await.unwrap();
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.2.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "v8-host".into(),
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
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![ReportedDevice {
                device_key: "020000008801".into(),
                transport: TransportKind::BtClassic,
                online: true,
                vid: None,
                pid: None,
                ieee1284_mfg: None,
                ieee1284_mdl: None,
                serial: None,
                port_path: Some("020000008801".into()),
                location_warning: None,
                manufacturer: Some("Brother".into()),
                model: Some("PT-P710BT".into()),
                adapter: Some("brother_raster".into()),
                protocol_family: None,
                editor_lite: false,
                identification_confidence: IdentificationConfidence::Confirmed,
                adapter_id: None,
                wifi_direct: None,
            }],
        }),
    )
    .await;
    let env = recv_env(&mut ws).await;
    if let MessageBody::DeviceProbe(req) = env.payload {
        send_env(
            &mut ws,
            env.req_id,
            ok_probe_result(
                req.device_key,
                &brother_status_32b(0x76, 12, 1),
                RawStatusFormat::Brother32b,
                "PT-P710BT",
                Some((0x30, 0x76)),
            ),
        )
        .await;
    }
    wait_until(|| async { restarted.store.printer(&usb_id).unwrap().unwrap().status == "ready" })
        .await;

    let after_reconnect = get_json(&client, &format!("http://{addr}/api/printers"), &token).await;
    assert_eq!(after_reconnect.as_array().unwrap().len(), 1);
    assert_eq!(after_reconnect[0]["id"], usb_id);
    assert_eq!(after_reconnect[0]["active_transport"], "bt_classic");
    assert_eq!(after_reconnect[0]["channel_link_manual"], true);

    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
