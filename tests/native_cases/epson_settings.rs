//! HTTP API tests for Epson persistent device settings (`GET`/`POST /read`/`PUT /api/printers/{id}/device-settings`).
//! Uses synthetic loopback UDP+TCP peers on 127.0.0.x:9100; no real device is contacted.
use super::{Server, png};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::model::Page;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

const U_START: &[u8; 7] = b"\x1b{\x04U\x01\x56}";
const U_END: &[u8; 7] = b"\x1b{\x04U\x00\x55}";
const WRITE_PREFIX: &[u8; 6] = b"\x1b{\x03ww}";
const READ_HCD: &[u8; 8] = b"\x1b{\x05f\x11\x10\x87}";
const READ_PO: &[u8; 8] = b"\x1b{\x05f\x09\x10\x7f}";

fn device_at(model: &str, endpoint: &str) -> Value {
    json!({
        "name": format!("Synthetic {model}"),
        "manufacturer": "Epson",
        "model": model,
        "adapter": "epson_labelworks",
        "endpoint": endpoint,
        "web_url": null,
        "media_width_mm": 24,
        "enabled": true
    })
}

fn device(model: &str, host: u8) -> Value {
    device_at(model, &format!("tcp://127.0.0.{host}:9100"))
}

fn tprt_reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = request.to_vec();
    out[..4].copy_from_slice(b"tprt");
    out[20..24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn epson_info(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

fn epson_status_78() -> [u8; 78] {
    let mut s = [0; 78];
    s[0] = 78;
    s[3] = 5; // 24 mm Normal
    s
}

fn cf_record(item_id: u16, value: u8) -> [u8; 12] {
    let [lo, hi] = item_id.to_le_bytes();
    let mut r = [b'C', b'F', b';', 7, 0, b';', lo, hi, b';', value, b';', 0];
    r[11] = r[5..11].iter().fold(0_u8, |s, b| s.wrapping_add(*b));
    r
}

fn cr_record(item_id: u16, result: u16) -> [u8; 13] {
    let [lo, hi] = item_id.to_le_bytes();
    let [rlo, rhi] = result.to_le_bytes();
    let mut r = [
        b'C', b'R', b';', 8, 0, b';', lo, hi, b';', rlo, rhi, b';', 0,
    ];
    r[12] = r[5..12].iter().fold(0_u8, |s, b| s.wrapping_add(*b));
    r
}

async fn expect_bytes(stream: &mut tokio::net::TcpStream, expected: &[u8]) {
    let mut buf = vec![0; expected.len()];
    timeout(Duration::from_secs(5), stream.read_exact(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(buf, expected);
}

#[tokio::test]
async fn device_settings_http_enforces_auth_model_validation_locks_and_audits() {
    let server = Server::start().await;

    // Brother device is rejected with 400; unauthenticated calls return 401.
    let brother = server
        .printer(
            "tcp://127.0.0.54:19100",
            json!({"model_code":112,"media_width_mm":12,"media_type":1,"error_1":0,"error_2":0,
            "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
            "media_width_code":12,"media_length_mm":0,"mode":0,"phase_number":0,
            "notification_number":0,"tape_color":1,"text_color":8,"raw_status_hex":"synthetic"}),
        )
        .await;
    let unauth_get = server
        .client
        .get(format!(
            "{}/api/printers/{}/device-settings",
            server.base, brother.id
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_get.status(), StatusCode::UNAUTHORIZED);
    let unauth_read = server
        .client
        .post(format!(
            "{}/api/printers/{}/device-settings/read",
            server.base, brother.id
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_read.status(), StatusCode::UNAUTHORIZED);
    let unauth_put = server
        .client
        .put(format!(
            "{}/api/printers/{}/device-settings",
            server.base, brother.id
        ))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&json!({"half_cut_depth": 1})).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(unauth_put.status(), StatusCode::UNAUTHORIZED);

    let (code, body) = server
        .call(
            Method::GET,
            &format!("/api/printers/{}/device-settings", brother.id),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");
    let (code, body) = server
        .call(
            Method::POST,
            &format!("/api/printers/{}/device-settings/read", brother.id),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");

    // Command Level 3 Epson models are rejected with 400 on GET, POST /read, and PUT.
    for (idx, model) in ["LW-1000P", "OK1000P", "LW-PX800"].into_iter().enumerate() {
        let (code, created) = server
            .call(
                Method::POST,
                "/api/printers",
                Some(&device(model, 60 + idx as u8)),
            )
            .await;
        assert_eq!(code, StatusCode::CREATED, "{model}: {created}");
        let id = created["id"].as_str().unwrap();
        let (code, body) = server
            .call(
                Method::GET,
                &format!("/api/printers/{id}/device-settings"),
                None,
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{model}: {body}");
        let (code, body) = server
            .call(
                Method::POST,
                &format!("/api/printers/{id}/device-settings/read"),
                None,
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{model}: {body}");
        let (code, body) = server
            .call(
                Method::PUT,
                &format!("/api/printers/{id}/device-settings"),
                Some(&json!({"half_cut_depth": 1})),
            )
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{model}: {body}");
    }

    // Loopback LW-Z5000 simulator on a dynamic loopback :9100 address.
    let (tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let (code, created) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device_at("LW-Z5000", &endpoint)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let printer_id = created["id"].as_str().unwrap().to_owned();
    let path = format!("/api/printers/{printer_id}/device-settings");
    let read_path = format!("{path}/read");

    // GET and HEAD are strictly cache-only and never touch the device.
    let (code, body) = server.call(Method::GET, &path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["cached"], true);
    assert_eq!(body["busy"], false);
    assert!(body["settings"].is_null());
    assert!(body["observed_at"].is_null());
    let head_resp = server
        .client
        .head(format!("{}{path}", server.base))
        .header(
            "authorization",
            format!("Bearer {}", server.state.config.token),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(head_resp.status(), StatusCode::OK);

    // Cookie session POST /read requires Origin + CSRF (GET does not trigger a device session).
    let login = server
        .client
        .post(format!("{}/auth/login", server.base))
        .header("origin", &server.base)
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&json!({"access_key": server.state.config.token})).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);
    let cookie = login.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let csrf_missing = server
        .client
        .post(format!("{}{read_path}", server.base))
        .header("cookie", &cookie)
        .header("origin", &server.base)
        .send()
        .await
        .unwrap();
    assert_eq!(csrf_missing.status(), StatusCode::FORBIDDEN);

    // Parameter bounds and empty payload return 400 before touching the device.
    for bad_body in [
        json!({}),
        json!({"half_cut_depth": 7}),
        json!({"power_off": 4}),
    ] {
        let (code, body) = server.call(Method::PUT, &path, Some(&bad_body)).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{bad_body}: {body}");
    }

    // Holding the endpoint lock with no cached reading returns 409 for POST /read and PUT,
    // while GET still returns cached empty state with busy=true without waiting or touching device.
    let gate = server.state.device_lock(&endpoint).await;
    let hold = gate.lock_owned().await;
    let (code, body) = server.call(Method::GET, &path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["cached"], true);
    assert_eq!(body["busy"], true);
    assert!(body["settings"].is_null());
    assert_eq!(
        server.call(Method::POST, &read_path, None).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        server
            .call(Method::PUT, &path, Some(&json!({"half_cut_depth": 2})))
            .await
            .0,
        StatusCode::CONFLICT
    );
    drop(hold);

    // 4 sessions: POST /read both -> PUT half_cut_depth=3 -> PUT power_off=2 -> PUT half_cut_depth=5 (fails CR result=4).
    let tcp_peer = tokio::spawn(async move {
        // Session 1: GET both (returns 1 and 0).
        {
            let (mut s, _) = tcp.accept().await.unwrap();
            expect_bytes(&mut s, U_START).await;
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 1)).await.unwrap();
            expect_bytes(&mut s, READ_PO).await;
            s.write_all(&cf_record(0x1009, 0)).await.unwrap();
            expect_bytes(&mut s, U_END).await;
        }
        // Session 2: PUT half_cut_depth=3 (reads old 1, writes 3, reads back 3; never touches 0x1009).
        {
            let (mut s, _) = tcp.accept().await.unwrap();
            expect_bytes(&mut s, U_START).await;
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 1)).await.unwrap();
            expect_bytes(&mut s, WRITE_PREFIX).await;
            expect_bytes(&mut s, &cf_record(0x1011, 3)).await;
            s.write_all(&cr_record(0x1011, 0)).await.unwrap();
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 3)).await.unwrap();
            expect_bytes(&mut s, U_END).await;
        }
        // Session 3: PUT power_off=2 (reads old 0, writes 2, reads back 2; never touches 0x1011).
        {
            let (mut s, _) = tcp.accept().await.unwrap();
            expect_bytes(&mut s, U_START).await;
            expect_bytes(&mut s, READ_PO).await;
            s.write_all(&cf_record(0x1009, 0)).await.unwrap();
            expect_bytes(&mut s, WRITE_PREFIX).await;
            expect_bytes(&mut s, &cf_record(0x1009, 2)).await;
            s.write_all(&cr_record(0x1009, 0)).await.unwrap();
            expect_bytes(&mut s, READ_PO).await;
            s.write_all(&cf_record(0x1009, 2)).await.unwrap();
            expect_bytes(&mut s, U_END).await;
        }
        // Session 4: PUT half_cut_depth=5 fails with CR result=4.
        {
            let (mut s, _) = tcp.accept().await.unwrap();
            expect_bytes(&mut s, U_START).await;
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 3)).await.unwrap();
            expect_bytes(&mut s, WRITE_PREFIX).await;
            expect_bytes(&mut s, &cf_record(0x1011, 5)).await;
            s.write_all(&cr_record(0x1011, 4)).await.unwrap();
            expect_bytes(&mut s, U_END).await;
        }
    });
    let udp_peer = tokio::spawn(async move {
        for _ in 0..4 {
            loop {
                let mut packet = [0; 32];
                let (_, peer) = timeout(Duration::from_secs(5), udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                let payload = match command {
                    5 => epson_info(b"EPSON LW-Z5000"),
                    1 => epson_status_78().to_vec(),
                    2 => vec![2, 0, 0],
                    3 => vec![3, 0, 0],
                    _ => panic!("unexpected UDP command {command}"),
                };
                udp.send_to(&tprt_reply(&packet, &payload), peer)
                    .await
                    .unwrap();
                if command == 3 {
                    break;
                }
            }
        }
    });

    // 1. Explicit live read via POST /read
    let (code, body) = server.call(Method::POST, &read_path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["proof"], "device");
    assert_eq!(body["cached"], false);
    assert_eq!(body["busy"], false);
    assert!(body["observed_at"].is_i64());
    assert_eq!(
        body["supported"],
        json!({"half_cut_depth": true, "power_off": true})
    );
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 1, "power_off": 0})
    );
    assert_eq!(body["printer"]["status"], "ready");

    // Subsequent GET returns the cached values without touching the network.
    let (code, body) = server.call(Method::GET, &path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["cached"], true);
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 1, "power_off": 0})
    );

    // 2. PUT half_cut_depth only
    let (code, body) = server
        .call(Method::PUT, &path, Some(&json!({"half_cut_depth": 3})))
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 3, "power_off": null})
    );
    assert_eq!(
        body["updated"],
        json!([{
            "item": "half_cut_depth",
            "item_id": "0x1011",
            "previous": 1,
            "requested": 3,
            "value": 3
        }])
    );

    // 3. PUT power_off only
    let (code, body) = server
        .call(Method::PUT, &path, Some(&json!({"power_off": 2})))
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": null, "power_off": 2})
    );
    assert_eq!(
        body["updated"],
        json!([{
            "item": "power_off",
            "item_id": "0x1009",
            "previous": 0,
            "requested": 2,
            "value": 2
        }])
    );

    // 4. PUT failure (CR result=4) -> 409
    let (code, body) = server
        .call(Method::PUT, &path, Some(&json!({"half_cut_depth": 5})))
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("拒绝写入"),
        "{body}"
    );

    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();

    // A printer with a sending job never opens a device session: GET and POST /read return the
    // cached last-known settings with busy=true, while PUT is still rejected with 409.
    let page = png(200, 240, 0);
    let (code, _) = server
        .call(
            Method::POST,
            "/api/jobs",
            Some(&json!({
                "printer_id": printer_id,
                "name": "Sending blocker",
                "document_format": "image/png",
                "copies": 1,
                "payload_base64": STANDARD.encode(&page),
                "idempotency_key": "device-settings-sending-blocker-1"
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED);
    let claimed = server.state.store.claim().unwrap().unwrap();
    assert_eq!(claimed.0.status, "sending");
    let (code, body) = server.call(Method::GET, &path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["cached"], true);
    assert_eq!(body["busy"], true);
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 3, "power_off": 2})
    );
    let (code, body) = server.call(Method::POST, &read_path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["cached"], true);
    assert_eq!(body["busy"], true);
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 3, "power_off": 2})
    );
    assert_eq!(
        server
            .call(Method::PUT, &path, Some(&json!({"half_cut_depth": 1})))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // Verify audit records include old/new values and failures.
    let audits = server.state.store.audits(&Page::default()).unwrap();
    let items = audits["items"].as_array().unwrap();
    assert!(
        items.iter().any(|row| {
            row["action"] == "printer.device_settings_write"
                && row["detail"].as_str().unwrap().contains("半切深度设定")
                && row["detail"].as_str().unwrap().contains("档位 2 → 档位 4")
        }),
        "{items:?}"
    );
    assert!(
        items.iter().any(|row| {
            row["action"] == "printer.device_settings_write"
                && row["detail"].as_str().unwrap().contains("自动关机")
                && row["detail"].as_str().unwrap().contains("关闭 → 15 分钟")
        }),
        "{items:?}"
    );
    assert!(
        items.iter().any(|row| {
            row["action"] == "printer.device_settings_write_failed"
                && row["detail"].as_str().unwrap().contains("档位 4 → 档位 6")
                && row["detail"].as_str().unwrap().contains("拒绝写入")
        }),
        "{items:?}"
    );

    // LW-Z5010 reports proof="official": GET succeeds, PUT without explicit confirmation is refused
    // with 400 before touching the network, and PUT with confirm_unverified_model=true succeeds.
    let (tcp56, udp56, addr56) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint56 = format!("tcp://{addr56}");
    let (code, created56) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device_at("LW-Z5010", &endpoint56)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created56}");
    let z5010_id = created56["id"].as_str().unwrap();
    let z5010_path = format!("/api/printers/{z5010_id}/device-settings");
    let z5010_read_path = format!("{z5010_path}/read");
    let tcp56_peer = tokio::spawn(async move {
        // Session 1: POST /read both.
        {
            let (mut s, _) = tcp56.accept().await.unwrap();
            expect_bytes(&mut s, U_START).await;
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 2)).await.unwrap();
            expect_bytes(&mut s, READ_PO).await;
            s.write_all(&cf_record(0x1009, 1)).await.unwrap();
            expect_bytes(&mut s, U_END).await;
        }
        // Session 2: confirmed PUT half_cut_depth=3.
        {
            let (mut s, _) = tcp56.accept().await.unwrap();
            expect_bytes(&mut s, U_START).await;
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 2)).await.unwrap();
            expect_bytes(&mut s, WRITE_PREFIX).await;
            expect_bytes(&mut s, &cf_record(0x1011, 3)).await;
            s.write_all(&cr_record(0x1011, 0)).await.unwrap();
            expect_bytes(&mut s, READ_HCD).await;
            s.write_all(&cf_record(0x1011, 3)).await.unwrap();
            expect_bytes(&mut s, U_END).await;
        }
    });
    let udp56_peer = tokio::spawn(async move {
        for _ in 0..2 {
            loop {
                let mut packet = [0; 32];
                let (_, peer) = timeout(Duration::from_secs(5), udp56.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                let payload = match command {
                    5 => epson_info(b"EPSON LW-Z5010"),
                    1 => epson_status_78().to_vec(),
                    2 => vec![2, 0, 0],
                    3 => vec![3, 0, 0],
                    _ => panic!("unexpected UDP command {command}"),
                };
                udp56
                    .send_to(&tprt_reply(&packet, &payload), peer)
                    .await
                    .unwrap();
                if command == 3 {
                    break;
                }
            }
        }
    });
    let (code, body) = server.call(Method::POST, &z5010_read_path, None).await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["proof"], "official");
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 2, "power_off": 1})
    );
    for unconfirmed in [
        json!({"half_cut_depth": 3}),
        json!({"half_cut_depth": 3, "confirm_unverified_model": false}),
    ] {
        let (code, body) = server
            .call(Method::PUT, &z5010_path, Some(&unconfirmed))
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{unconfirmed}: {body}");
        let msg = body["error"].as_str().unwrap_or_default();
        assert!(msg.contains("确认后再写入"), "{msg}");
    }
    let (code, body) = server
        .call(
            Method::PUT,
            &z5010_path,
            Some(&json!({"half_cut_depth": 3, "confirm_unverified_model": true})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["proof"], "official");
    assert_eq!(
        body["settings"],
        json!({"half_cut_depth": 3, "power_off": null})
    );
    tcp56_peer.await.unwrap();
    udp56_peer.await.unwrap();
}

/// A client that goes away mid-session must not leave the printer reserved: the session still
/// ends (`U` end) and the ownership release (UDP 3) is still sent.
#[tokio::test]
async fn device_settings_release_ownership_when_the_client_disconnects() {
    let server = Server::start().await;
    let (tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let (code, created) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device_at("LW-Z5000", &endpoint)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let url = format!(
        "{}/api/printers/{}/device-settings/read",
        server.base,
        created["id"].as_str().unwrap()
    );
    let (midway_tx, midway_rx) = tokio::sync::oneshot::channel();
    let (resume_tx, resume_rx) = tokio::sync::oneshot::channel::<()>();
    let tcp_peer = tokio::spawn(async move {
        let (mut s, _) = tcp.accept().await.unwrap();
        expect_bytes(&mut s, U_START).await;
        expect_bytes(&mut s, READ_HCD).await;
        midway_tx.send(()).unwrap();
        resume_rx.await.unwrap();
        s.write_all(&cf_record(0x1011, 1)).await.unwrap();
        expect_bytes(&mut s, READ_PO).await;
        s.write_all(&cf_record(0x1009, 0)).await.unwrap();
        expect_bytes(&mut s, U_END).await;
    });
    let udp_peer = tokio::spawn(async move {
        loop {
            let mut packet = [0; 32];
            let (_, peer) = timeout(Duration::from_secs(5), udp.recv_from(&mut packet))
                .await
                .expect("the ownership release never arrived")
                .unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = match command {
                5 => epson_info(b"EPSON LW-Z5000"),
                1 => epson_status_78().to_vec(),
                2 => vec![2, 0, 0],
                3 => vec![3, 0, 0],
                _ => panic!("unexpected UDP command {command}"),
            };
            udp.send_to(&tprt_reply(&packet, &payload), peer)
                .await
                .unwrap();
            if command == 3 {
                break;
            }
        }
    });
    let request = server
        .client
        .post(url)
        .header(
            "authorization",
            format!("Bearer {}", server.state.config.token),
        )
        .send();
    let client = tokio::spawn(async move {
        let _ = request.await;
    });
    midway_rx.await.unwrap();
    client.abort();
    let _ = client.await;
    // Give the server time to notice the closed connection before the device answers.
    tokio::time::sleep(Duration::from_millis(300)).await;
    resume_tx.send(()).unwrap();
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();
}
