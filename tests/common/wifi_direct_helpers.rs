#![allow(dead_code)]

use crate::harness::{
    AgentTestServer, WsClient, ok_probe_result, recv_env, send_env, test_png_b64,
};
use futures_util::{SinkExt, StreamExt};
use label_printer_platform::model::digest_hex;
use lp_agent_proto::{
    AdapterCapability, AgentCapabilities, AgentHello, IdentificationConfidence, JobDispatch,
    MessageBody, PROTOCOL_FEATURE_WIFI_DIRECT, PlatformWelcome, RawStatusFormat, ReportedDevice,
    TransportCapability, TransportKind, WifiCredentialState, WifiDirectDeviceMeta,
    WifiDirectHostStatus, WifiSecurityKind,
};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

pub fn wifi_caps(status: WifiDirectHostStatus, wifi_adapters: &[&str]) -> AgentCapabilities {
    let mut transports = vec![TransportCapability {
        transport: TransportKind::Usb,
        max_concurrent: None,
        adapters: Vec::new(),
    }];
    if !wifi_adapters.is_empty() {
        transports.push(TransportCapability {
            transport: TransportKind::WifiDirect,
            max_concurrent: Some(wifi_adapters.len() as u32),
            adapters: wifi_adapters
                .iter()
                .map(|id| AdapterCapability {
                    adapter_id: (*id).to_owned(),
                    max_concurrent: Some(1),
                })
                .collect(),
        });
    }
    AgentCapabilities {
        total_max_concurrent: Some(8),
        transports,
        wifi_direct_status: Some(status),
    }
}

pub async fn handshake_wifi(
    srv: &AgentTestServer,
    token: &str,
    hostname: &str,
    features: Vec<String>,
    capabilities: Option<AgentCapabilities>,
) -> (WsClient, PlatformWelcome) {
    let mut ws = srv.connect_ws(token).await;
    let mut transports = vec![TransportKind::Usb, TransportKind::BtClassic];
    if features.iter().any(|f| f == PROTOCOL_FEATURE_WIFI_DIRECT) {
        transports.push(TransportKind::WifiDirect);
    }
    send_env(
        &mut ws,
        None,
        MessageBody::AgentHello(AgentHello {
            protocol_version: 1,
            min_protocol_version: 1,
            agent_version: "0.4.0".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: hostname.into(),
            transports,
            catalog_hash: None,
            capabilities,
            active_jobs: vec![],
            recent_outcomes: vec![],
            supported_features: features,
        }),
    )
    .await;
    let env = recv_env(&mut ws).await;
    match env.payload {
        MessageBody::PlatformWelcome(w) => (ws, w),
        other => panic!("expected PlatformWelcome, got {other:?}"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn wd_device(
    key: &str,
    adapter: &str,
    manufacturer: &str,
    model: &str,
    serial: Option<&str>,
    ssid: &str,
    bssid: &str,
    confidence: IdentificationConfidence,
    credential_state: WifiCredentialState,
    connected: bool,
    adapter_id: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::WifiDirect,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: serial.map(str::to_owned),
        port_path: None,
        adapter_id: adapter_id.map(str::to_owned),
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: confidence,
        wifi_direct: Some(WifiDirectDeviceMeta {
            ssid: ssid.into(),
            bssid: Some(bssid.into()),
            signal_percent: Some(82),
            security: if credential_state == WifiCredentialState::NotRequired {
                WifiSecurityKind::Open
            } else {
                WifiSecurityKind::Wpa2Psk
            },
            credential_state,
            connected,
            custom_ssid: false,
        }),
    }
}

pub fn usb_reported(
    key: &str,
    vid: u16,
    pid: u16,
    adapter: &str,
    manufacturer: &str,
    model: &str,
    serial: &str,
) -> ReportedDevice {
    ReportedDevice {
        device_key: key.into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(vid),
        pid: Some(pid),
        ieee1284_mfg: Some(manufacturer.into()),
        ieee1284_mdl: Some(model.into()),
        serial: Some(serial.into()),
        port_path: Some("1-2".into()),
        adapter_id: None,
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

pub fn bt_reported(
    mac: &str,
    adapter: &str,
    manufacturer: &str,
    model: &str,
    serial: &str,
) -> ReportedDevice {
    ReportedDevice {
        device_key: mac.into(),
        transport: TransportKind::BtClassic,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: Some(serial.into()),
        port_path: Some(mac.into()),
        adapter_id: Some("hci0".into()),
        location_warning: None,
        manufacturer: Some(manufacturer.into()),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

pub async fn assert_no_ws_message(ws: &mut WsClient, dur: Duration) {
    let res = timeout(dur, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Ping(p))) => {
                    let _ = ws.send(Message::Pong(p)).await;
                }
                Some(Ok(Message::Pong(_))) => continue,
                other => return other,
            }
        }
    })
    .await;
    assert!(
        res.is_err(),
        "expected no WebSocket frame within {dur:?}, got {res:?}"
    );
}

#[allow(clippy::too_many_arguments)]
pub async fn probe_wifi_via_api(
    srv: &AgentTestServer,
    ws: &mut WsClient,
    printer_id: &str,
    raw: &[u8],
    format: RawStatusFormat,
    model_hint: &str,
    series_model: Option<(u8, u8)>,
) -> (StatusCode, Value) {
    let http = srv.admin(
        Method::POST,
        format!("/api/printers/{printer_id}/probe"),
        None,
    );
    let agent = async {
        let env = recv_env(ws).await;
        let MessageBody::DeviceProbe(req) = env.payload else {
            panic!("expected DeviceProbe, got {:?}", env.payload);
        };
        assert_eq!(req.transport, TransportKind::WifiDirect);
        assert!(!req.no_connect, "manual sync must set no_connect = false");
        send_env(
            ws,
            env.req_id,
            ok_probe_result(req.device_key, raw, format, model_hint, series_model),
        )
        .await;
    };
    let (res, ()) = tokio::join!(http, agent);
    res
}

pub async fn submit_native_auto_size(
    srv: &AgentTestServer,
    printer_id: &str,
    settings_override: Option<Value>,
    key: &str,
) -> String {
    let (cap_c, cap) = srv
        .admin(
            Method::GET,
            format!("/api/printers/{printer_id}/print-capabilities"),
            None,
        )
        .await;
    assert_eq!(cap_c, StatusCode::OK, "{cap}");
    let settings = settings_override.unwrap_or_else(|| cap["default_settings"].clone());
    let mode_entry = cap["modes"]
        .as_array()
        .and_then(|arr| {
            settings["mode"]
                .as_str()
                .and_then(|want| arr.iter().find(|m| m["id"] == want))
                .or_else(|| arr.first())
        })
        .cloned()
        .unwrap_or(Value::Null);
    let h = mode_entry["printable_height_points"]
        .as_u64()
        .or_else(|| cap["page"]["height_px"].as_u64())
        .unwrap_or(140) as u32;
    let w = mode_entry["fixed_length_dots"]
        .as_u64()
        .or_else(|| mode_entry["min_length_dots"].as_u64().map(|v| v.max(360)))
        .or_else(|| cap["page"]["width_px"].as_u64())
        .unwrap_or(360) as u32;
    let page = test_png_b64(w, h);
    let (pc, preview) = srv
        .admin(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer_id,
                "pages_base64": [&page],
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pc, StatusCode::OK, "{preview}");
    let (jc, job) = srv
        .admin(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer_id,
                "name": format!("WD Job {key}"),
                "pages_base64": [&page],
                "copies": 1,
                "settings": preview["effective_settings"],
                "media_signature": preview["media_signature"],
                "target_fingerprint": preview["target_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(jc, StatusCode::CREATED, "{job}");
    job["job"]["id"].as_str().unwrap().to_owned()
}

pub async fn download_and_verify_payload(
    srv: &AgentTestServer,
    agent_token: &str,
    dispatch: &JobDispatch,
) -> Vec<u8> {
    let resp = srv
        .client
        .get(format!("{}{}", srv.base, dispatch.payload_url))
        .bearer_auth(agent_token)
        .header("X-Payload-Ticket", &dispatch.payload_ticket)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.bytes().await.unwrap().to_vec();
    assert_eq!(bytes.len(), dispatch.payload_bytes);
    assert_eq!(digest_hex(&bytes), dispatch.payload_sha256);
    bytes
}
