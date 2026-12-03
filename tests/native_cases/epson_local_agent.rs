//! HTTP contract tests for non-network Epson models that require the future local agent.
use super::Server;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

#[tokio::test]
async fn non_network_epson_models_refuse_network_add_and_report_local_agent_flag() {
    let server = Server::start().await;

    for (offset, (manufacturer, model, width)) in [
        ("Epson", "LW-Z900", 24),
        ("Epson", "LW-600P", 24),
        ("Epson", "LW-Z700", 24),
        ("Epson", "LW-C610", 24),
        ("Epson", "LW-C650", 24),
        ("Epson", "Pro100", 50),
        ("K-Sun", "PEARLabel 400iXL", 100),
    ]
    .into_iter()
    .enumerate()
    {
        let body = json!({
            "name": format!("Synthetic {model}"),
            "manufacturer": manufacturer,
            "model": model,
            "adapter": "epson_labelworks",
            "endpoint": format!("tcp://127.0.0.{}:9100", 120 + offset),
            "web_url": null,
            "media_width_mm": width,
            "enabled": true
        });
        let (code, reply) = server
            .call(Method::POST, "/api/printers", Some(&body))
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{model}: {reply}");
        assert!(
            reply["error"].as_str().unwrap().contains("代理"),
            "{model}: {reply}"
        );
    }

    let (code, model_list) = server.call(Method::GET, "/api/models", None).await;
    assert_eq!(code, StatusCode::OK);
    let rows = model_list.as_array().unwrap();
    let epson_rows: Vec<&Value> = rows
        .iter()
        .filter(|r| r["adapter"] == "epson_labelworks")
        .collect();
    assert_eq!(epson_rows.len(), 30);
    assert!(epson_rows.iter().all(|r| r["model"] != "OK500P"));
    assert_eq!(
        epson_rows
            .iter()
            .filter(|r| r["requires_local_agent"] == false)
            .count(),
        5
    );
    assert_eq!(
        epson_rows
            .iter()
            .filter(|r| r["requires_local_agent"] == true)
            .count(),
        25
    );
    for row in epson_rows
        .iter()
        .filter(|r| r["requires_local_agent"] == true)
    {
        assert!(
            row["port"].is_null(),
            "non-network model must have null port: {row}"
        );
        assert_eq!(row["proof"], "official");
        assert!(row["note"].as_str().unwrap().contains("代理"));
        assert!(row["connections"].is_object());
        assert!(row["agent_identifiers"].is_object());
    }
}
