//! Loopback HTTP integration tests for GS1 DataBar, 1D/2D barcode options, and strict API validation.

use label_printer_platform::{AppState, api, config::Config};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::TcpListener, task::JoinHandle};

struct Server {
    token: String,
    base: String,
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
            workers: 2,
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
            token,
            base,
            client,
            task,
        }
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header("authorization", format!("Bearer {}", self.token));
        if let Some(body) = body {
            req = req
                .header("content-type", "application/json")
                .body(serde_json::to_vec(&body).unwrap());
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let bytes = resp.bytes().await.unwrap();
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
async fn barcode_catalog_databar_and_qr_options_roundtrip_and_reject_invalid_http_inputs() {
    let server = Server::start().await;

    // 1. Catalog exposes all 7 GS1 DataBar variants and dynamic per-symbology option metadata.
    let (status, catalog) = server.call(Method::GET, "/api/barcodes", None).await;
    assert_eq!(status, StatusCode::OK, "{catalog}");
    let items = catalog["items"].as_array().unwrap();
    for id in [
        "GS1_DATABAR_OMNIDIRECTIONAL",
        "GS1_DATABAR_TRUNCATED",
        "GS1_DATABAR_STACKED",
        "GS1_DATABAR_STACKED_OMNIDIRECTIONAL",
        "GS1_DATABAR_LIMITED",
        "GS1_DATABAR_EXPANDED",
        "GS1_DATABAR_EXPANDED_STACKED",
        "QR_CODE",
        "MICRO_QR_CODE",
        "RMQR_CODE",
        "QR_CODE_MODEL_1",
        "DATA_MATRIX",
        "PDF_417",
        "MICRO_PDF_417",
        "MAXICODE",
    ] {
        assert!(items.iter().any(|item| item["id"] == id), "missing {id}");
    }
    assert!(
        catalog["unsupported_official"]
            .as_array()
            .unwrap()
            .is_empty(),
        "all 5 official 2D formats should now be supported: {catalog}"
    );
    let qr_item = items.iter().find(|i| i["id"] == "QR_CODE").unwrap();
    let qr_opt_keys: Vec<&str> = qr_item["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["key"].as_str().unwrap())
        .collect();
    assert!(qr_opt_keys.contains(&"qr_ec_level"));
    assert!(qr_opt_keys.contains(&"qr_version"));
    assert!(qr_opt_keys.contains(&"charset"));

    // 2. GS1 DataBar Omnidirectional & Expanded Stacked HTTP roundtrip.
    let (status, omn) = server
        .call(
            Method::POST,
            "/api/barcodes",
            Some(json!({
                "symbology": "GS1_DATABAR_OMNIDIRECTIONAL",
                "text": "2001234567890",
                "scale": 3,
                "include_text": true,
                "prepend_ai01": true
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{omn}");
    assert_eq!(omn["hri_text"], "(01)20012345678909");
    let (status, decoded_omn) = server
        .call(
            Method::POST,
            "/api/barcodes/decode",
            Some(json!({"payload_base64": omn["png_base64"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decoded_omn}");
    assert!(
        decoded_omn["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["symbology"] == "RSS_14" && r["text"] == "20012345678909"),
        "{decoded_omn}"
    );

    let (status, exp_stk) = server
        .call(
            Method::POST,
            "/api/barcodes",
            Some(json!({
                "symbology": "GS1_DATABAR_EXPANDED_STACKED",
                "text": "0198898765432106320201234515991231",
                "scale": 2,
                "stacked_segments": 4
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{exp_stk}");
    let (status, decoded_exp) = server
        .call(
            Method::POST,
            "/api/barcodes/decode",
            Some(json!({"payload_base64": exp_stk["png_base64"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decoded_exp}");
    assert!(
        decoded_exp["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["symbology"] == "RSS_EXPANDED"
                && r["text"] == "(01)98898765432106(3202)012345(15)991231"),
        "{decoded_exp}"
    );

    // 3. QR Code with explicit EC level, version, mm sizing, and GB2312 charset HTTP roundtrip.
    let qr_text = "标签测试-GB2312编码";
    let (status, qr) = server
        .call(
            Method::POST,
            "/api/barcodes",
            Some(json!({
                "symbology": "QR_CODE",
                "text": qr_text,
                "dpi": 300,
                "narrow_bar_mm": 0.34,
                "qr_ec_level": "Q",
                "qr_version": 4,
                "charset": "GB2312"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{qr}");
    assert_eq!(qr["effective_scale"], 4);
    let (status, decoded_qr) = server
        .call(
            Method::POST,
            "/api/barcodes/decode",
            Some(json!({"payload_base64": qr["png_base64"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decoded_qr}");
    assert!(
        decoded_qr["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["symbology"] == "QR_CODE" && r["text"] == qr_text),
        "{decoded_qr}"
    );

    // 4. New 2D symbologies HTTP roundtrip (Micro QR, rMQR, MaxiCode, QR Model 1) & MicroPDF417 generation.
    for (req_body, expected_sym, expected_text) in [
        (
            json!({"symbology": "MICRO_QR_CODE", "text": "01234567", "scale": 4, "qr_version": 2, "qr_ec_level": "L"}),
            "MICRO_QR_CODE",
            "01234567",
        ),
        (
            json!({"symbology": "RMQR_CODE", "text": "RMQR-HTTP", "scale": 4, "rmqr_size": "R11x43", "qr_ec_level": "M"}),
            "RMQR_CODE",
            "RMQR-HTTP",
        ),
        (
            json!({"symbology": "MAXICODE", "text": "MAXI-HTTP-123456789", "scale": 3, "maxicode_mode": 4}),
            "MAXICODE",
            "MAXI-HTTP-123456789",
        ),
        (
            json!({"symbology": "QR_CODE_MODEL_1", "text": "MODEL1-HTTP", "scale": 4, "qr_version": 2, "qr_ec_level": "M"}),
            "QR_CODE",
            "MODEL1-HTTP",
        ),
    ] {
        let (status, generated) = server
            .call(Method::POST, "/api/barcodes", Some(req_body.clone()))
            .await;
        assert_eq!(status, StatusCode::OK, "failed for {req_body}: {generated}");
        let (status, dec) = server
            .call(
                Method::POST,
                "/api/barcodes/decode",
                Some(json!({"payload_base64": generated["png_base64"]})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{dec}");
        assert!(
            dec["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["symbology"] == expected_sym && r["text"] == expected_text),
            "expected ({expected_sym}, {expected_text}) got {dec}"
        );
    }

    let (status, mpdf) = server
        .call(
            Method::POST,
            "/api/barcodes",
            Some(json!({"symbology": "MICRO_PDF_417", "text": "MPDF-HTTP", "scale": 3, "pdf417_cols": 2, "pdf417_rows": 14})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{mpdf}");
    assert_eq!(mpdf["width"], (55 + 2) * 3);
    assert_eq!(mpdf["height"], (14 * 2 + 2) * 3);

    // 5. Invalid symbologies, disallowed option combinations, and out-of-range values return 400 with Chinese reason.
    let bad_requests = [
        json!({"symbology": "UNKNOWN_2D", "text": "123"}),
        json!({"symbology": "MICRO_QR_CODE", "text": "123", "qr_version": 1, "qr_ec_level": "L"}),
        json!({"symbology": "RMQR_CODE", "text": "123", "rmqr_size": "R7x27"}),
        json!({"symbology": "MAXICODE", "text": "ABC", "maxicode_mode": 4, "maxicode_postal": "99999"}),
        json!({"symbology": "MICRO_PDF_417", "text": "ABC", "pdf417_cols": 2, "pdf417_rows": 10}),
        json!({"symbology": "QR_CODE_MODEL_1", "text": "ABC", "qr_version": 15}),
        json!({"symbology": "GS1_DATABAR_LIMITED", "text": "2001234567890"}),
        json!({"symbology": "GS1_DATABAR_EXPANDED_STACKED", "text": "1012A", "stacked_segments": 5}),
        json!({"symbology": "EAN_13", "text": "123456789012", "check_digit": false}),
        json!({"symbology": "QR_CODE", "text": "中文", "charset": "ISO-8859-1"}),
        json!({"symbology": "CODE_128", "text": "ABC", "narrow_bar_mm": 0.3}),
    ];
    for body in bad_requests {
        let (status, err) = server
            .call(Method::POST, "/api/barcodes", Some(body.clone()))
            .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "expected 400 for {body}: {err}"
        );
        let msg = err["error"].as_str().unwrap_or("");
        assert!(
            !msg.is_empty() && !msg.is_ascii(),
            "expected Chinese error message, got: {msg}"
        );
    }
}
