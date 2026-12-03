#![allow(dead_code)]

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{AppState, api, config::Config, worker};
use lp_agent_proto::{
    AgentHello, EnrollRequest, EnrollResponse, Envelope, MessageBody, TransportKind, WS_SUBPROTOCOL,
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{io::Cursor, net::SocketAddr, path::PathBuf, time::Duration};
use tokio::{net::TcpListener, sync::watch, task::JoinHandle, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

pub type WsClient = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

pub struct AgentTestServer {
    pub state: AppState,
    pub base: String,
    pub ws_base: String,
    pub client: Client,
    pub dist_dir: PathBuf,
    stop_tx: watch::Sender<bool>,
    server_task: JoinHandle<()>,
    worker_task: Option<JoinHandle<()>>,
}

impl AgentTestServer {
    pub async fn start(with_worker: bool) -> Self {
        let dist_dir = std::env::temp_dir().join(format!("lp-agent-dist-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dist_dir).unwrap();
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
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
        state.agents.set_dist_dir(dist_dir.clone());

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

        let (stop_tx, stop_rx) = watch::channel(false);
        let worker_task = if with_worker {
            let s = state.clone();
            Some(tokio::spawn(async move {
                worker::run(s, stop_rx).await;
            }))
        } else {
            None
        };

        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();

        Self {
            state,
            base,
            ws_base,
            client,
            dist_dir,
            stop_tx,
            server_task,
            worker_task,
        }
    }

    pub async fn admin(
        &self,
        method: Method,
        path: impl Into<String>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let path = path.into();
        let mut req = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header(
                "authorization",
                format!("Bearer {}", self.state.config.token),
            );
        if let Some(body) = body {
            req = req
                .header("content-type", "application/json")
                .body(serde_json::to_vec(&body).unwrap());
        }
        let resp = req.send().await.unwrap();
        let code = resp.status();
        let bytes = resp.bytes().await.unwrap();
        let val = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"text": String::from_utf8_lossy(&bytes)}));
        (code, val)
    }

    pub async fn post_enroll(&self, req: &EnrollRequest) -> reqwest::Response {
        self.client
            .post(format!("{}/api/agents/enroll", self.base))
            .header("content-type", "application/json")
            .body(serde_json::to_vec(req).unwrap())
            .send()
            .await
            .unwrap()
    }

    pub async fn issue_pair_code(&self) -> (String, String) {
        let (code, body) = self
            .admin(Method::POST, "/api/agents/pair-codes", None)
            .await;
        assert_eq!(code, StatusCode::CREATED, "{body}");
        (
            body["id"].as_str().unwrap().to_owned(),
            body["pair_code"].as_str().unwrap().to_owned(),
        )
    }

    pub async fn enroll(&self, pair_code: &str, hostname: &str) -> EnrollResponse {
        let req = EnrollRequest {
            pair_code: pair_code.to_owned(),
            hostname: hostname.to_owned(),
            os: "linux".into(),
            arch: "x86_64".into(),
            agent_version: "0.1.0".into(),
            transports: vec![TransportKind::Usb],
        };
        let resp = self
            .client
            .post(format!("{}/api/agents/enroll", self.base))
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&req).unwrap())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.bytes().await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    pub async fn connect_ws(&self, agent_token: &str) -> WsClient {
        let mut req = format!("{}/api/agent/ws", self.ws_base)
            .into_client_request()
            .unwrap();
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {agent_token}")).unwrap(),
        );
        req.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static(WS_SUBPROTOCOL),
        );
        let (ws, resp) = tokio_tungstenite::connect_async(req).await.unwrap();
        assert_eq!(
            resp.headers()
                .get("sec-websocket-protocol")
                .and_then(|v| v.to_str().ok()),
            Some(WS_SUBPROTOCOL)
        );
        ws
    }

    pub async fn handshake(&self, agent_token: &str, hostname: &str) -> (WsClient, Envelope) {
        let mut ws = self.connect_ws(agent_token).await;
        send_env(
            &mut ws,
            None,
            MessageBody::AgentHello(AgentHello {
                protocol_version: 1,
                min_protocol_version: 1,
                agent_version: "0.1.0".into(),
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: hostname.into(),
                transports: vec![TransportKind::Usb],
                catalog_hash: None,
                capabilities: None,
                active_jobs: vec![],
                recent_outcomes: vec![],
                supported_features: vec![],
            }),
        )
        .await;
        let welcome = recv_env(&mut ws).await;
        assert!(
            matches!(welcome.payload, MessageBody::PlatformWelcome(_)),
            "expected PlatformWelcome, got {welcome:?}"
        );
        (ws, welcome)
    }
}

impl Drop for AgentTestServer {
    fn drop(&mut self) {
        let _ = self.stop_tx.send(true);
        self.server_task.abort();
        if let Some(t) = &self.worker_task {
            t.abort();
        }
        let _ = std::fs::remove_dir_all(&self.dist_dir);
    }
}

pub async fn send_env(ws: &mut WsClient, req_id: Option<String>, payload: MessageBody) {
    let env = Envelope::new(req_id, label_printer_platform::model::now(), payload);
    let txt = serde_json::to_string(&env).unwrap();
    ws.send(Message::Text(txt.into())).await.unwrap();
}

pub async fn recv_env(ws: &mut WsClient) -> Envelope {
    timeout(Duration::from_secs(15), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(txt))) => {
                    return serde_json::from_str::<Envelope>(txt.as_str()).unwrap();
                }
                Some(Ok(Message::Ping(p))) => {
                    let _ = ws.send(Message::Pong(p)).await;
                }
                Some(Ok(Message::Pong(_))) => continue,
                other => panic!("unexpected ws frame while waiting for envelope: {other:?}"),
            }
        }
    })
    .await
    .expect("timed out waiting for envelope")
}

pub fn brother_status_32b(model_code: u8, width_code: u8, media_type: u8) -> Vec<u8> {
    let mut f = vec![0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = 0x30;
    f[4] = model_code;
    f[10] = width_code;
    f[11] = media_type;
    f[24] = 0x01; // White
    f[25] = 0x08; // Black
    f
}

pub fn epson_status_78b(tw: u8, tr: u8, st: u8, er: u8, pp: u16) -> Vec<u8> {
    let mut f = vec![0u8; 78];
    f[0] = 78;
    f[1] = st;
    f[2] = er;
    f[3] = tw;
    f[4] = tr;
    let [hi, lo] = pp.to_be_bytes();
    f[12] = hi;
    f[13] = lo;
    f
}

pub fn epson_status_8b(tw: u8, tr: u8, st: u8, er: u8) -> Vec<u8> {
    vec![8, st, er, tw, tr, 0, 0, 0]
}

pub fn test_png_b64(w: u32, h: u32) -> String {
    let mut img = GrayImage::from_pixel(w, h, Luma([255]));
    img.put_pixel(0, 0, Luma([0]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(out.into_inner())
}

pub async fn wait_until<F, Fut>(mut cond: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        if cond().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("condition did not become true within 15s");
}

pub fn ok_probe_result(
    device_key: impl Into<String>,
    raw_status: &[u8],
    format: lp_agent_proto::RawStatusFormat,
    model_hint: &str,
    series_model: Option<(u8, u8)>,
) -> MessageBody {
    MessageBody::DeviceProbeResult(lp_agent_proto::DeviceProbeResult {
        device_key: device_key.into(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(STANDARD.encode(raw_status)),
        raw_media_chip_b64: None,
        status_format: Some(format),
        model_hint: Some(model_hint.into()),
        series_code: series_model.map(|(s, _)| s),
        model_code: series_model.map(|(_, m)| m),
        editor_lite: false,
        observed_at: label_printer_platform::model::now(),
    })
}

pub async fn recv_dispatch_answering_probes(
    ws: &mut WsClient,
    raw_status: &[u8],
    format: lp_agent_proto::RawStatusFormat,
    model_hint: &str,
    series_model: Option<(u8, u8)>,
) -> lp_agent_proto::JobDispatch {
    loop {
        let env = recv_env(ws).await;
        match env.payload {
            MessageBody::DeviceProbe(req) => {
                send_env(
                    ws,
                    env.req_id,
                    ok_probe_result(req.device_key, raw_status, format, model_hint, series_model),
                )
                .await;
            }
            MessageBody::JobDispatch(d) => return d,
            other => panic!("expected DeviceProbe or JobDispatch, got {other:?}"),
        }
    }
}

/// Registers an `agent://` USB printer and reports its matching online device over `ws`
/// (without triggering a spurious background probe) so verified channel routing allows explicit
/// probe/print/maintenance calls in integration tests.
#[allow(clippy::too_many_arguments)]
pub async fn add_and_bind_usb_printer(
    srv: &AgentTestServer,
    ws: &mut WsClient,
    agent_id: &str,
    device_key: &str,
    adapter: &str,
    manufacturer: &str,
    model: &str,
    width: u8,
) -> label_printer_platform::model::Printer {
    let mut input = label_printer_platform::model::PrinterInput {
        name: format!("{model}-TEST"),
        manufacturer: manufacturer.into(),
        model: model.into(),
        location: String::new(),
        adapter: adapter.into(),
        endpoint: format!("agent://{agent_id}/usb/{device_key}"),
        web_url: None,
        media_width_mm: Some(width),
        enabled: false,
    };
    let created = srv.state.store.add_printer(input.clone()).unwrap();
    let serial = label_printer_platform::agent::channels::extract_usb_device_key_serial(device_key)
        .map(str::to_owned);
    let (vid, pid) = if device_key.len() >= 10
        && device_key.as_bytes()[4] == b'-'
        && device_key.as_bytes()[9] == b'-'
    {
        (
            u16::from_str_radix(&device_key[..4], 16).unwrap_or(0x04F9),
            u16::from_str_radix(&device_key[5..9], 16).unwrap_or(0x2086),
        )
    } else {
        (0x04F9, 0x2086)
    };
    send_env(
        ws,
        None,
        MessageBody::AgentDeviceEvent(lp_agent_proto::AgentDeviceEvent {
            kind: lp_agent_proto::DeviceEventKind::Attached,
            device_key: device_key.into(),
            transport: lp_agent_proto::TransportKind::Usb,
            device: Some(lp_agent_proto::ReportedDevice {
                device_key: device_key.into(),
                transport: lp_agent_proto::TransportKind::Usb,
                online: true,
                vid: Some(vid),
                pid: Some(pid),
                ieee1284_mfg: Some(manufacturer.into()),
                ieee1284_mdl: Some(model.into()),
                serial,
                port_path: Some("1-1".into()),
                adapter_id: None,
                location_warning: None,
                manufacturer: Some(manufacturer.into()),
                model: Some(model.into()),
                adapter: Some(adapter.into()),
                protocol_family: Some(adapter.into()),
                editor_lite: false,
                identification_confidence: lp_agent_proto::IdentificationConfidence::Confirmed,
                wifi_direct: None,
            }),
        }),
    )
    .await;
    wait_until(|| async {
        srv.state
            .agents
            .printer_id_for_channel(agent_id, lp_agent_proto::TransportKind::Usb, device_key)
            .as_deref()
            == Some(created.id.as_str())
    })
    .await;
    input.enabled = true;
    srv.state
        .store
        .replace_printer(&created.id, input)
        .unwrap()
        .unwrap()
}
