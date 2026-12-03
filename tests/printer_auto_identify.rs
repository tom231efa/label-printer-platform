//! Integration tests for A-1: automatic model & adapter identification when adding a LAN printer
//! by address only (or `adapter: "auto"`), while preserving explicit type and agent registration.
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use label_printer_platform::{AppState, api, config::Config};
use serde_json::{Value, json};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
};
use tower::ServiceExt;

fn test_state() -> AppState {
    AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: "test-fixture-access-key-never-a-real-credential".into(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap()
}

async fn post_printer(s: &AppState, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri("/api/printers")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", s.config.token))
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap();
    let res = api::router(s.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 4 * 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn pick_loopback_ip() -> Ipv4Addr {
    let [b0, b1, b2, ..] = uuid::Uuid::new_v4().into_bytes();
    Ipv4Addr::new(127, 1 + (b0 % 250), b1, 1 + (b2 % 250))
}

async fn bind_loopback_tcp_9100() -> (Ipv4Addr, TcpListener) {
    for _ in 0..64 {
        let ip = pick_loopback_ip();
        if let Ok(listener) = TcpListener::bind(SocketAddr::from((ip, 9100))).await {
            return (ip, listener);
        }
    }
    panic!("could not bind loopback TCP 9100");
}

async fn bind_loopback_udp_9100() -> (Ipv4Addr, UdpSocket) {
    for _ in 0..64 {
        let ip = pick_loopback_ip();
        if let Ok(sock) = UdpSocket::bind(SocketAddr::from((ip, 9100))).await {
            return (ip, sock);
        }
    }
    panic!("could not bind loopback UDP 9100");
}

async fn reserve_closed_loopback_ip() -> Ipv4Addr {
    for _ in 0..64 {
        let ip = pick_loopback_ip();
        let addr = SocketAddr::from((ip, 9100));
        if let Ok(tcp) = TcpListener::bind(addr).await
            && let Ok(udp) = UdpSocket::bind(addr).await
        {
            drop((tcp, udp));
            return ip;
        }
    }
    panic!("could not find unused loopback ip for port 9100");
}

/// Simulates a Brother raster printer (PT or QL) answering read-only `ESC i S` over TCP 9100.
async fn start_brother_raster_tcp_sim(
    series_code: u8,
    model_code: u8,
) -> (Ipv4Addr, tokio::task::JoinHandle<()>) {
    let (ip, listener) = bind_loopback_tcp_9100().await;
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0_u8; 32];
                if let Ok(n) = stream.read(&mut buf).await
                    && n >= 3
                    && buf[..3] == [0x1B, 0x69, 0x53]
                {
                    let mut frame = [0_u8; 32];
                    frame[0..6].copy_from_slice(&[0x80, 0x20, 0x42, series_code, model_code, 0x30]);
                    let _ = stream.write_all(&frame).await;
                }
            });
        }
    });
    (ip, handle)
}

/// Simulates an Epson LabelWorks printer answering TPRT identity query (CMD 5) on UDP 9100.
async fn start_epson_identity_sim(
    reported_model: &'static str,
) -> (Ipv4Addr, tokio::task::JoinHandle<()>) {
    let (ip, sock) = bind_loopback_udp_9100().await;
    let handle = tokio::spawn(async move {
        let mut packet = [0_u8; 64];
        loop {
            let Ok((size, from)) = sock.recv_from(&mut packet).await else {
                break;
            };
            if size == 32 && &packet[..4] == b"TPRT" && packet[19] == 5 {
                let mut answer = vec![0_u8; 96];
                answer[..4].copy_from_slice(b"tprt");
                answer[11] = 1;
                answer[15] = 32;
                answer[19] = 5;
                answer[23] = 64;
                answer[24..32].copy_from_slice(&packet[24..32]);
                answer[32..32 + reported_model.len()].copy_from_slice(reported_model.as_bytes());
                let _ = sock.send_to(&answer, from).await;
            }
        }
    });
    (ip, handle)
}

/// Simulates an open TCP 9100 port that answers nothing (unidentifiable device).
async fn start_silent_tcp_9100() -> (Ipv4Addr, tokio::task::JoinHandle<()>) {
    let (ip, listener) = bind_loopback_tcp_9100().await;
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0_u8; 64];
                while let Ok(n) = stream.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                }
            });
        }
    });
    (ip, handle)
}

#[tokio::test]
async fn address_only_create_printer_identifies_brother_pt_ql_and_epson() {
    let s = test_state();

    // 1. Brother PT-P950NW (series 0x30, model 0x70) via address-only payload
    let (pt_ip, pt_sim) = start_brother_raster_tcp_sim(0x30, 0x70).await;
    let (code, pt) = post_printer(&s, json!({ "address": pt_ip.to_string() })).await;
    assert_eq!(code, StatusCode::CREATED, "{pt}");
    assert_eq!(pt["adapter"], "brother_raster");
    assert_eq!(pt["manufacturer"], "Brother");
    assert_eq!(pt["model"], "PT-P950NW");
    assert_eq!(pt["endpoint"], format!("tcp://{pt_ip}:9100"));
    assert_eq!(pt["media_width_mm"], 24);
    assert_eq!(pt["name"], format!("PT-P950NW {pt_ip}"));

    // 2. Brother QL-820NWB (series 0x34, model 0x41) via `adapter: "auto"` with custom name
    let (ql_ip, ql_sim) = start_brother_raster_tcp_sim(0x34, 0x41).await;
    let (code, ql) = post_printer(
        &s,
        json!({
            "adapter": "auto",
            "address": ql_ip.to_string(),
            "name": "前台 QL",
            "location": "前台",
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{ql}");
    assert_eq!(ql["adapter"], "brother_ql");
    assert_eq!(ql["manufacturer"], "Brother");
    assert_eq!(ql["model"], "QL-820NWB");
    assert_eq!(ql["endpoint"], format!("tcp://{ql_ip}:9100"));
    assert_eq!(ql["media_width_mm"], 62);
    assert_eq!(ql["name"], "前台 QL");
    assert_eq!(ql["location"], "前台");

    // 3. Epson LW-Z5000 via `endpoint` carrying bare IP (no adapter)
    let (epson_ip, epson_sim) = start_epson_identity_sim("EPSON LW-Z5000").await;
    let (code, epson) = post_printer(&s, json!({ "endpoint": epson_ip.to_string() })).await;
    assert_eq!(code, StatusCode::CREATED, "{epson}");
    assert_eq!(epson["adapter"], "epson_labelworks");
    assert_eq!(epson["manufacturer"], "Epson");
    assert_eq!(epson["model"], "LW-Z5000");
    assert_eq!(epson["endpoint"], format!("tcp://{epson_ip}:9100"));
    assert_eq!(epson["media_width_mm"], 24);
    assert_eq!(epson["name"], format!("LW-Z5000 {epson_ip}"));

    pt_sim.abort();
    ql_sim.abort();
    epson_sim.abort();
}

#[tokio::test]
async fn auto_identify_failure_reports_clear_next_step_and_explicit_type_stays_unchanged() {
    let s = test_state();

    // 1. Unreachable address -> 409 with concise next-step Chinese hint, nothing added
    let closed_ip = reserve_closed_loopback_ip().await;
    let (code, body) = post_printer(
        &s,
        json!({ "adapter": "auto", "address": closed_ip.to_string() }),
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    let err = body["error"].as_str().unwrap_or("");
    assert!(
        err.chars().count() <= 20 && (err.contains("检查地址") || err.contains("手动选择")),
        "expected concise next-step hint, got: {err:?}"
    );
    assert!(s.store.printers().unwrap().is_empty());

    // 2. Open port 9100 that does not identify -> 409 telling user to choose type manually
    let (silent_ip, silent_sim) = start_silent_tcp_9100().await;
    let (code, body) = post_printer(
        &s,
        json!({ "adapter": "auto", "address": silent_ip.to_string() }),
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    let err = body["error"].as_str().unwrap_or("");
    assert!(
        err.chars().count() <= 20 && err.contains("手动选择"),
        "expected manual-select hint, got: {err:?}"
    );
    silent_sim.abort();

    // 3. Agent-only model answering on network -> 400 telling user it needs agent
    let (usb_only_ip, usb_sim) = start_epson_identity_sim("EPSON LW-Z900").await;
    let (code, body) = post_printer(
        &s,
        json!({ "adapter": "auto", "address": usb_only_ip.to_string() }),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap_or("").contains("代理"),
        "{body}"
    );
    usb_sim.abort();

    // 4. Explicit adapter/model still creates offline device immediately without probing
    let (code, explicit) = post_printer(
        &s,
        json!({
            "name": "手动指定爱普生",
            "manufacturer": "Epson",
            "model": "LW-Z5000",
            "adapter": "epson_labelworks",
            "endpoint": format!("tcp://{closed_ip}:9100"),
            "media_width_mm": 24,
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{explicit}");
    assert_eq!(explicit["adapter"], "epson_labelworks");
    assert_eq!(explicit["model"], "LW-Z5000");

    // 5. Agent endpoint is never routed through auto-detection
    let (code, bad_agent) = post_printer(
        &s,
        json!({
            "adapter": "auto",
            "endpoint": "agent://ag_1/usb/dev1",
        }),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{bad_agent}");

    let (code, ok_agent) = post_printer(
        &s,
        json!({
            "name": "USB 爱普生",
            "manufacturer": "Epson",
            "model": "LW-Z900",
            "adapter": "epson_labelworks",
            "endpoint": "agent://ag_1/usb/dev1",
            "media_width_mm": 24,
            "enabled": true,
        }),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED, "{ok_agent}");
    assert_eq!(ok_agent["endpoint"], "agent://ag_1/usb/dev1");
}
