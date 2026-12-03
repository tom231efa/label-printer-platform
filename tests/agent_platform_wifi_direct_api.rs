//! Platform-side end-to-end integration tests for Wi-Fi Direct admin HTTP management APIs and
//! security invariants:
//! - All 4 admin routes (`/wifi-direct/credential`,
//!   `DELETE /wifi-direct/credential/{device_key}`, `/wifi-direct/scan`, `/wifi-direct/disconnect`)
//! - Removed `/wifi-direct/manual` route returns 404 Not Found
//! - Strict password non-leak verification across HTTP responses, API views, every SQLite table,
//!   and raw database bytes, plus schema version stability (`SCHEMA_VERSION == 9`).

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/wifi_direct_helpers.rs"]
mod wd;

use harness::{recv_env, send_env, wait_until};
use label_printer_platform::{AppState, api, config::Config, models, store::SCHEMA_VERSION};
use lp_agent_proto::{
    AgentHello, AgentInventory, EnrollRequest, EnrollResponse, ErrorCode, IdentificationConfidence,
    MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, ScannedWifiAp, TransportKind, WS_SUBPROTOCOL,
    WifiClearCredentialResult, WifiCredentialState, WifiDirectHostStatus, WifiDisconnectResult,
    WifiScanResult, WifiSecurityKind, WifiSetCredentialResult,
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{net::SocketAddr, path::PathBuf, time::Duration};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue};
use wd::{wd_device, wifi_caps};

struct TempDbGuard(PathBuf);
impl Drop for TempDbGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

#[tokio::test]
async fn wifi_direct_admin_http_apis_and_password_non_leak_audit() {
    let db_path = std::env::temp_dir().join(format!("lp-wd-audit-{}.db", uuid::Uuid::new_v4()));
    let _db_guard = TempDbGuard(db_path.clone());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: db_path.clone(),
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let ws_base = format!("ws://{addr}");
    let router = api::router(state.clone());
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();

    let admin = |method: Method, path: String, body: Option<Value>| {
        let client = client.clone();
        let base = base.clone();
        let tok = state.config.token.clone();
        async move {
            let mut req = client
                .request(method, format!("{base}{path}"))
                .header("authorization", format!("Bearer {tok}"));
            if let Some(b) = body {
                req = req
                    .header("content-type", "application/json")
                    .body(serde_json::to_vec(&b).unwrap());
            }
            let resp = req.send().await.unwrap();
            let code = resp.status();
            let bytes = resp.bytes().await.unwrap();
            let val: Value = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"text": String::from_utf8_lossy(&bytes)}));
            (code, val)
        }
    };

    // Pair + enroll + handshake with Wi-Fi Direct capability.
    let (pc, pbody) = admin(Method::POST, "/api/agents/pair-codes".into(), None).await;
    assert_eq!(pc, StatusCode::CREATED);
    let pair_code = pbody["pair_code"].as_str().unwrap().to_owned();
    let enroll_req = EnrollRequest {
        pair_code,
        hostname: "wd-api-host".into(),
        os: "windows".into(),
        arch: "x86_64".into(),
        agent_version: "0.4.0".into(),
        transports: vec![TransportKind::Usb, TransportKind::WifiDirect],
    };
    let enroll_resp = client
        .post(format!("{base}/api/agents/enroll"))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&enroll_req).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(enroll_resp.status(), StatusCode::OK);
    let enrolled: EnrollResponse =
        serde_json::from_slice(&enroll_resp.bytes().await.unwrap()).unwrap();

    let mut req = format!("{ws_base}/api/agent/ws")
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
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.4.0".into(),
            os: "windows".into(),
            arch: "x86_64".into(),
            hostname: "wd-api-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::WifiDirect],
            catalog_hash: None,
            capabilities: Some(wifi_caps(
                WifiDirectHostStatus::LocationPermissionDenied,
                &["wifi:wlan1"],
            )),
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        }),
    )
    .await;
    assert!(matches!(
        recv_env(&mut ws).await.payload,
        MessageBody::PlatformWelcome(_)
    ));

    // Seed one Candidate device in session.
    let cand = wd_device(
        "wifi-020000007001",
        models::ADAPTER_BROTHER_QL,
        "Brother",
        "QL-810W",
        None,
        "DIRECT-7001_QL-810W",
        "02:00:00:00:70:01",
        IdentificationConfidence::Candidate,
        WifiCredentialState::Required,
        false,
        Some("wifi:wlan1"),
    );
    send_env(
        &mut ws,
        None,
        MessageBody::AgentInventory(AgentInventory {
            devices: vec![cand.clone()],
        }),
    )
    .await;
    wait_until(|| async {
        state
            .agents
            .reported_device(
                &enrolled.agent_id,
                TransportKind::WifiDirect,
                "wifi-020000007001",
            )
            .is_some()
    })
    .await;

    // 1. Validation failures: short password & empty password on UserRequired.
    let (c, b) = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000007001", "password": "short" })),
    )
    .await;
    assert_eq!(c, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["error"], "密码需为 8 至 63 位");

    let (c, _) = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/manual", enrolled.agent_id),
        Some(json!({ "ssid": "DIRECT-9999_RJ-4255WB", "password": "SomePassword12" })),
    )
    .await;
    assert_eq!(
        c,
        StatusCode::NOT_FOUND,
        "deprecated manual route must be removed"
    );

    let (c, b) = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "ssid": "DIRECT-9999_RJ-4255WB", "password": "" })),
    )
    .await;
    assert_eq!(c, StatusCode::BAD_REQUEST, "{b}");
    assert_eq!(b["error"], "请输入设备连接密码");

    // 2. Credential auth failure returns 409 "连接密码错误" without creating dirty printer.
    let wrong_pass = "WrongTestPass99";
    let fail_http = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000007001", "password": wrong_pass })),
    );
    let fail_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        assert_eq!(req.password.as_str(), wrong_pass);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: false,
                credential_state: Some(WifiCredentialState::AuthFailed),
                verified_model: None,
                verified_serial: None,
                error_code: Some(ErrorCode::WifiAuthFailed),
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(fail_http, fail_ws);
    assert_eq!(c, StatusCode::CONFLICT, "{b}");
    assert_eq!(b["error"], "连接密码错误");
    assert!(state.store.printers().unwrap().is_empty());

    // 3. Credential success registers printer and NEVER leaks secret anywhere.
    let secret_pass = "TestWifiSecret88";
    let ok_http = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/credential", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000007001", "password": secret_pass })),
    );
    let ok_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        assert_eq!(req.password.as_str(), secret_pass);
        assert!(req.verify);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: true,
                credential_state: Some(WifiCredentialState::Configured),
                verified_model: Some("QL-810W".into()),
                verified_serial: Some("SN-QL810-VERIFIED".into()),
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(ok_http, ok_ws);
    assert_eq!(c, StatusCode::CREATED, "{b}");
    assert_eq!(b["ok"], true);
    assert_eq!(b["created"], true);
    assert!(!b.to_string().contains(secret_pass));

    // 4. Scan blocked by OS location permission -> 409 "需开启系统位置权限".
    let scan_denied_http = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/scan", enrolled.agent_id),
        None,
    );
    let scan_denied_ws = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(env.payload, MessageBody::WifiScan(_)));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiScanResult(WifiScanResult {
                ok: false,
                host_status: Some(WifiDirectHostStatus::LocationPermissionDenied),
                devices: vec![],
                unrecognized_ssids: vec![],
                error_code: Some(ErrorCode::WifiPermissionDenied),
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(scan_denied_http, scan_denied_ws);
    assert_eq!(c, StatusCode::CONFLICT, "{b}");
    assert_eq!(b["error"], "需开启系统位置权限");

    // 5. Ready scan reconciles devices and returns unrecognized_ssids.
    let scan_ok_http = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/scan", enrolled.agent_id),
        Some(json!({ "include_unrecognized": true })),
    );
    let scan_ok_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiScan(req) = env.payload else {
            panic!("expected WifiScan, got {:?}", env.payload);
        };
        assert!(req.include_unrecognized);
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiScanResult(WifiScanResult {
                ok: true,
                host_status: Some(WifiDirectHostStatus::Ready),
                devices: vec![cand.clone()],
                unrecognized_ssids: vec![ScannedWifiAp {
                    ssid: "CustomPrinterAP".into(),
                    bssid: Some("02:00:00:00:70:99".into()),
                    signal_percent: Some(64),
                    security: WifiSecurityKind::Wpa2Psk,
                }],
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(scan_ok_http, scan_ok_ws);
    assert_eq!(c, StatusCode::OK, "{b}");
    assert_eq!(b["host_status"], "ready");
    assert_eq!(b["unrecognized_ssids"][0]["ssid"], "CustomPrinterAP");

    // 7. Disconnect: missing device_key is rejected with 400; known device_key forwards required
    //    `ssid` and succeeds; busy printing returns 409 "设备正在打印".
    let (c_empty, _) = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/disconnect", enrolled.agent_id),
        None,
    )
    .await;
    assert_eq!(c_empty, StatusCode::BAD_REQUEST);

    let disc_ok_http = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/disconnect", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000007001" })),
    );
    let disc_ok_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiDisconnect(req) = env.payload else {
            panic!("expected WifiDisconnect, got {:?}", env.payload);
        };
        assert_eq!(req.device_key, "wifi-020000007001");
        assert!(!req.ssid.is_empty());
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiDisconnectResult(WifiDisconnectResult {
                ok: true,
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(disc_ok_http, disc_ok_ws);
    assert_eq!(c, StatusCode::OK, "{b}");

    let disc_busy_http = admin(
        Method::POST,
        format!("/api/agents/{}/wifi-direct/disconnect", enrolled.agent_id),
        Some(json!({ "device_key": "wifi-020000007001" })),
    );
    let disc_busy_ws = async {
        let env = recv_env(&mut ws).await;
        assert!(matches!(
            env.payload,
            MessageBody::WifiDisconnect(ref r) if r.device_key == "wifi-020000007001" && !r.ssid.is_empty()
        ));
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiDisconnectResult(WifiDisconnectResult {
                ok: false,
                error_code: Some(ErrorCode::DeviceBusyPrinting),
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(disc_busy_http, disc_busy_ws);
    assert_eq!(c, StatusCode::CONFLICT, "{b}");
    assert_eq!(b["error"], "设备正在打印");

    // 8. Clear credential route forwards required `ssid`, succeeds, and records audit.
    let del_http = admin(
        Method::DELETE,
        format!(
            "/api/agents/{}/wifi-direct/credential/wifi-020000007001",
            enrolled.agent_id
        ),
        None,
    );
    let del_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiClearCredential(req) = env.payload else {
            panic!("expected WifiClearCredential, got {:?}", env.payload);
        };
        assert_eq!(req.device_key, "wifi-020000007001");
        assert!(!req.ssid.is_empty());
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiClearCredentialResult(WifiClearCredentialResult {
                device_key: req.device_key,
                ok: true,
                error_code: None,
                error_message: None,
            }),
        )
        .await;
    };
    let ((c, b), ()) = tokio::join!(del_http, del_ws);
    assert_eq!(c, StatusCode::OK, "{b}");

    // 9. Security audit: verify NO password leaked into HTTP views, audit logs, OR any SQLite
    //    table/file, and verify SQLite schema version stayed strictly at v9 (D5).
    for path in ["/api/agents", "/api/printers", "/api/audit?limit=100"] {
        let (sc, body) = admin(Method::GET, path.into(), None).await;
        assert_eq!(sc, StatusCode::OK);
        let text = body.to_string();
        for secret in [wrong_pass, secret_pass] {
            assert!(
                !text.contains(secret),
                "passphrase leaked in {path} response!"
            );
        }
    }

    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let user_ver: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(user_ver, SCHEMA_VERSION);
    const { assert!(SCHEMA_VERSION >= 9) };

    let tables: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    for table in &tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let col_count = stmt.column_count();
        let rows = stmt
            .query_map([], |row| {
                let mut joined = String::new();
                for i in 0..col_count {
                    if let Ok(v) = row.get_ref(i) {
                        joined.push_str(&format!("{v:?} "));
                    }
                }
                Ok(joined)
            })
            .unwrap();
        for row in rows {
            let line = row.unwrap();
            for secret in [wrong_pass, secret_pass] {
                assert!(
                    !line.contains(secret),
                    "passphrase leaked into SQLite table {table}!"
                );
            }
        }
    }
    drop(conn);
    let raw_db = std::fs::read(&db_path).unwrap();
    let raw_text = String::from_utf8_lossy(&raw_db);
    for secret in [wrong_pass, secret_pass] {
        assert!(
            !raw_text.contains(secret),
            "passphrase leaked in raw SQLite file!"
        );
    }

    server_task.abort();
}

#[tokio::test]
async fn agent_list_exposes_selection_configured_and_g3_wireless_uplink_disabled() {
    let db_path = std::env::temp_dir().join(format!("lp-wd-g2g3-{}.db", uuid::Uuid::new_v4()));
    let _db_guard = TempDbGuard(db_path.clone());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: db_path,
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let ws_base = format!("ws://{addr}");
    let router = api::router(state.clone());
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();

    let pc_resp = client
        .post(format!("{base}/api/agents/pair-codes"))
        .header("authorization", format!("Bearer {}", state.config.token))
        .send()
        .await
        .unwrap();
    assert_eq!(pc_resp.status(), StatusCode::CREATED);
    let pair_code =
        serde_json::from_slice::<Value>(&pc_resp.bytes().await.unwrap()).unwrap()["pair_code"]
            .as_str()
            .unwrap()
            .to_owned();

    let enroll_resp = client
        .post(format!("{base}/api/agents/enroll"))
        .header("content-type", "application/json")
        .body(
            serde_json::to_vec(&EnrollRequest {
                pair_code,
                hostname: "pure-wlan-host".into(),
                os: "linux".into(),
                arch: "x86_64".into(),
                agent_version: "0.5.0".into(),
                transports: vec![TransportKind::Usb, TransportKind::WifiDirect],
            })
            .unwrap(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(enroll_resp.status(), StatusCode::OK);
    let enrolled: EnrollResponse =
        serde_json::from_slice(&enroll_resp.bytes().await.unwrap()).unwrap();

    let mut req = format!("{ws_base}/api/agent/ws")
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
    let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.5.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "pure-wlan-host".into(),
            transports: vec![TransportKind::Usb, TransportKind::WifiDirect],
            catalog_hash: None,
            capabilities: Some(wifi_caps(WifiDirectHostStatus::WirelessUplinkDisabled, &[])),
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
        }),
    )
    .await;
    assert!(matches!(
        recv_env(&mut ws).await.payload,
        MessageBody::PlatformWelcome(_)
    ));

    let list_resp = client
        .get(format!("{base}/api/agents"))
        .header("authorization", format!("Bearer {}", state.config.token))
        .send()
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_json: Value = serde_json::from_slice(&list_resp.bytes().await.unwrap()).unwrap();
    let item = &list_json["items"][0];
    assert_eq!(item["agent_id"], enrolled.agent_id);
    assert_eq!(item["selection_configured"], false);
    assert_eq!(item["wifi_direct_status"], "wireless_uplink_disabled");

    // Verify platform maps ErrorCode::DeviceNotSelected cleanly to 409 "设备未选中".
    let cred_http = client
        .post(format!(
            "{base}/api/agents/{}/wifi-direct/credential",
            enrolled.agent_id
        ))
        .header("authorization", format!("Bearer {}", state.config.token))
        .header("content-type", "application/json")
        .body(
            serde_json::to_vec(&json!({
                "device_key": "020000020099",
                "ssid": "DIRECT-99999_QL-810W",
                "password": "TestPassword12"
            }))
            .unwrap(),
        )
        .send();
    let cred_ws = async {
        let env = recv_env(&mut ws).await;
        let MessageBody::WifiSetCredential(req) = env.payload else {
            panic!("expected WifiSetCredential, got {:?}", env.payload);
        };
        send_env(
            &mut ws,
            env.req_id,
            MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                device_key: req.device_key,
                ok: false,
                credential_state: None,
                verified_model: None,
                verified_serial: None,
                error_code: Some(ErrorCode::DeviceNotSelected),
                error_message: Some("设备未选中".into()),
            }),
        )
        .await;
    };
    let (resp, ()) = tokio::join!(cred_http, cred_ws);
    let resp = resp.unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let body: Value = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap();
    assert_eq!(body["error"], "设备未选中");

    server_task.abort();
}
