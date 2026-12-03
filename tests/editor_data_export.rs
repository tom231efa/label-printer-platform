//! HTTP integration checks for marked records, joint fields persistence, and CSV export.
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{AppState, api, config::Config};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::TcpListener, task::JoinHandle};

struct Server {
    base: String,
    token: String,
    client: Client,
    task: JoinHandle<()>,
}

impl Server {
    async fn start() -> Self {
        let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
            token: token.clone(),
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
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = api::router(state);
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap();
        Self {
            base,
            token,
            client,
            task,
        }
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header("authorization", format!("Bearer {}", self.token));
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(serde_json::to_vec(&body).unwrap());
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let bytes = response.bytes().await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"raw_response": String::from_utf8_lossy(&bytes)}))
        };
        (status, value)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test]
async fn dataset_and_draft_persist_marked_and_joint_fields_and_csv_export_roundtrips() {
    let server = Server::start().await;
    let document = json!({"schema_version":1,"width_mm":50,"height_mm":18,"dpi":360,"type_id":"general","objects":[],"image_settings":{}});
    let data = json!({
        "columns": ["编号", "名称"],
        "rows": [["000123", "=1+1\n交换机"], ["000456", "路由器"]],
        "marked": [true, false],
        "joint_fields": [{
            "name": "完整标识",
            "parts": [
                {"kind": "column", "column": "编号"},
                {"kind": "text", "value": "-"},
                {"kind": "control", "code": "tab"},
                {"kind": "column", "column": "名称"}
            ]
        }]
    });
    let (status, saved) = server
        .call(
            Method::POST,
            "/api/datasets",
            Some(json!({"name": "Marked dataset", "data": data})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let path = format!("/api/datasets/{}", saved["id"].as_str().unwrap());
    let (status, loaded) = server.call(Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(loaded["data"]["marked"], json!([true, false]));
    assert_eq!(loaded["data"]["joint_fields"][0]["name"], "完整标识");

    let draft_id = uuid::Uuid::new_v4().to_string();
    let (status, draft) = server
        .call(
            Method::PUT,
            &format!("/api/drafts/{draft_id}"),
            Some(json!({
                "name": "Draft with marks",
                "revision": 0,
                "snapshot": {
                    "document": document,
                    "name": "Draft with marks",
                    "dataset": {"id": saved["id"], "revision": 1, "name": "Marked dataset", "data": data}
                }
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{draft}");
    assert_eq!(
        draft["snapshot"]["dataset"]["data"]["marked"],
        json!([true, false])
    );

    let mut bad_marked = data.clone();
    bad_marked["marked"] = json!([true]);
    let (status, _) = server
        .call(
            Method::POST,
            "/api/datasets",
            Some(json!({"name": "Bad marked", "data": bad_marked})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let mut bad_joint = data.clone();
    bad_joint["joint_fields"][0]["name"] = json!("编号");
    let (status, _) = server
        .call(
            Method::POST,
            "/api/datasets",
            Some(json!({"name": "Bad joint", "data": bad_joint})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, safe_csv) = server
        .call(
            Method::POST,
            "/api/data/export-csv",
            Some(json!({
                "columns": ["编号", "内容"],
                "rows": [["000123", "=1+1\n交换机"]],
                "safe": true
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{safe_csv}");
    assert_eq!(safe_csv["rows"], 1);
    let safe_bytes = STANDARD
        .decode(safe_csv["csv_base64"].as_str().unwrap())
        .unwrap();
    let safe_text = String::from_utf8(safe_bytes).unwrap();
    assert!(safe_text.starts_with('\u{FEFF}'));
    assert!(safe_text.contains("\"'000123\""));
    assert!(safe_text.contains("\"'=1+1\n交换机\""));

    let (status, raw_csv) = server
        .call(
            Method::POST,
            "/api/data/export-csv",
            Some(json!({
                "columns": ["编号", "内容"],
                "rows": [["000123", "=1+1\n交换机"]],
                "safe": false
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{raw_csv}");
    let (status, imported) = server
        .call(
            Method::POST,
            "/api/data/import",
            Some(json!({
                "filename": "roundtrip.csv",
                "payload_base64": raw_csv["csv_base64"]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    assert_eq!(imported["columns"], json!(["编号", "内容"]));
    assert_eq!(imported["rows"], json!([["000123", "=1+1\n交换机"]]));
}
