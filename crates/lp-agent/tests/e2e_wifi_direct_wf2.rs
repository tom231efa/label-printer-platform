//! End-to-end integration tests for WF2 agent session fixes paired with the real
//! `label-printer-platform` server + worker. Zero real wireless operations are performed.

use label_printer_platform::{AppState, api, config::Config, worker};
use lp_agent::{
    catalog::CatalogStore,
    client::{ClientConfig, PlatformClient, enroll_agent},
    session::{DeviceManager, SessionConfig},
    state::{StateStore, WriteJournal},
    usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame},
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::WifiConnectionPool,
        secrets::WifiSecretStore,
        snmp::{BROTHER_SERIAL_OID, BROTHER_STATUS_OID, ber_integer, ber_tlv, encode_oid_arcs},
        uplink::WifiDirectConfig,
    },
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, UdpSocket},
    sync::watch,
    time::timeout,
};

fn ber_el(data: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    if data.len() < 2 || data[0] != tag {
        return None;
    }
    let (len, hdr) = match data[1] {
        n if n < 0x80 => (usize::from(n), 2),
        0x81 => (usize::from(*data.get(2)?), 3),
        0x82 => (
            usize::from(u16::from_be_bytes([*data.get(2)?, *data.get(3)?])),
            4,
        ),
        _ => return None,
    };
    if data.len() < hdr + len {
        return None;
    }
    Some((&data[hdr..hdr + len], &data[hdr + len..]))
}

fn build_snmp_reply(request: &[u8], value_tlv: &[u8]) -> Option<Vec<u8>> {
    let (msg, _) = ber_el(request, 0x30)?;
    let (_, rest) = ber_el(msg, 0x02)?;
    let (_, rest) = ber_el(rest, 0x04)?;
    let (pdu, _) = ber_el(rest, *rest.first()?)?;
    let (id, rest) = ber_el(pdu, 0x02)?;
    let (_, rest) = ber_el(rest, 0x02)?;
    let (_, rest) = ber_el(rest, 0x02)?;
    let (bindings, _) = ber_el(rest, 0x30)?;
    let (binding, _) = ber_el(bindings, 0x30)?;
    let (asked, _) = ber_el(binding, 0x06)?;
    let resp_binding = ber_tlv(0x30, &[ber_tlv(0x06, asked), value_tlv.to_vec()].concat());
    let resp_pdu = ber_tlv(
        0xA2,
        &[
            ber_tlv(0x02, id),
            ber_integer(0),
            ber_integer(0),
            ber_tlv(0x30, &resp_binding),
        ]
        .concat(),
    );
    Some(ber_tlv(
        0x30,
        &[ber_integer(0), ber_tlv(0x04, b"public"), resp_pdu].concat(),
    ))
}

fn snmp_asked_oid(request: &[u8]) -> Option<Vec<u8>> {
    let (msg, _) = ber_el(request, 0x30)?;
    let (_, rest) = ber_el(msg, 0x02)?;
    let (_, rest) = ber_el(rest, 0x04)?;
    let (pdu, _) = ber_el(rest, *rest.first()?)?;
    let (_, rest) = ber_el(pdu, 0x02)?;
    let (_, rest) = ber_el(rest, 0x02)?;
    let (_, rest) = ber_el(rest, 0x02)?;
    let (bindings, _) = ber_el(rest, 0x30)?;
    let (binding, _) = ber_el(bindings, 0x30)?;
    let (asked, _) = ber_el(binding, 0x06)?;
    Some(asked.to_vec())
}

struct LoopbackBrotherPrinter {
    tcp_port: u16,
    snmp_port: u16,
    tcp_bytes: Arc<Mutex<Vec<u8>>>,
    shutdown: Arc<AtomicBool>,
}

impl Drop for LoopbackBrotherPrinter {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

impl LoopbackBrotherPrinter {
    async fn start_pt_p950nw(serial: &str) -> Self {
        let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = tcp_listener.local_addr().unwrap().port();
        let snmp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let snmp_port = snmp_sock.local_addr().unwrap().port();
        let tcp_bytes = Arc::new(Mutex::new(Vec::new()));
        let printing_active = Arc::new(Mutex::new((false, false, 0usize)));
        let shutdown = Arc::new(AtomicBool::new(false));

        let serial_owned = serial.to_owned();
        let state_snmp = printing_active.clone();
        let stop_snmp = shutdown.clone();
        tokio::spawn(async move {
            let status_oid = encode_oid_arcs(&BROTHER_STATUS_OID);
            let serial_oid = encode_oid_arcs(&BROTHER_SERIAL_OID);
            let mut buf = [0u8; 512];
            while !stop_snmp.load(Ordering::Acquire) {
                let Ok(Ok((n, from))) =
                    timeout(Duration::from_millis(50), snmp_sock.recv_from(&mut buf)).await
                else {
                    continue;
                };
                let req = &buf[..n];
                let Some(asked) = snmp_asked_oid(req) else {
                    continue;
                };
                let tlv = if asked == status_oid {
                    let mut st = state_snmp.lock().unwrap();
                    let active = if st.0 {
                        st.2 += 1;
                        if st.1 && st.2 >= 2 {
                            st.0 = false;
                            false
                        } else {
                            true
                        }
                    } else {
                        false
                    };
                    let mut f = brother_status_frame(
                        0x70,
                        24,
                        0x01,
                        if active { 0x06 } else { 0x00 },
                        if active { 0x01 } else { 0x00 },
                        0,
                        0,
                    );
                    f[3] = 0x30;
                    f[5] = 0x30;
                    Some(ber_tlv(0x04, &f))
                } else if asked == serial_oid {
                    Some(ber_tlv(0x04, serial_owned.as_bytes()))
                } else {
                    None
                };
                if let Some(tlv) = tlv
                    && let Some(reply) = build_snmp_reply(req, &tlv)
                {
                    let _ = snmp_sock.send_to(&reply, from).await;
                }
            }
        });

        let bytes_tcp = tcp_bytes.clone();
        let state_tcp = printing_active;
        let stop_tcp = shutdown.clone();
        tokio::spawn(async move {
            while !stop_tcp.load(Ordering::Acquire) {
                let Ok(Ok((mut stream, _))) =
                    timeout(Duration::from_millis(50), tcp_listener.accept()).await
                else {
                    continue;
                };
                let bytes_tcp = bytes_tcp.clone();
                let state_tcp = state_tcp.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let mut saw_print = false;
                    while let Ok(n) = stream.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        bytes_tcp.lock().unwrap().extend_from_slice(&buf[..n]);
                        if !saw_print && buf[..n].len() > 8 {
                            saw_print = true;
                            let mut st = state_tcp.lock().unwrap();
                            st.0 = true;
                            st.1 = false;
                            st.2 = 0;
                        }
                    }
                    if saw_print {
                        state_tcp.lock().unwrap().1 = true;
                    }
                });
            }
        });

        Self {
            tcp_port,
            snmp_port,
            tcp_bytes,
            shutdown,
        }
    }
}

async fn admin_call(
    http: &Client,
    base: &str,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = http
        .request(method, format!("{base}{path}"))
        .header("authorization", format!("Bearer {token}"));
    if let Some(body) = body {
        req = req
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&body).unwrap());
    }
    let resp = req.send().await.unwrap();
    let code = resp.status();
    let bytes = resp.bytes().await.unwrap();
    let val = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (code, val)
}

async fn wait_for<F, Fut>(label: &str, mut cond: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    while tokio::time::Instant::now() < deadline {
        if cond().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    panic!("e2e condition timed out after 12s: {label}");
}

#[tokio::test]
async fn w04_usb_and_wifi_direct_merged_printer_stays_single_across_agent_restart() {
    let admin_token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: admin_token.clone(),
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
    let server_state = state.clone();
    let server_task = tokio::spawn(async move {
        let _ = api::serve(listener, server_state).await;
    });
    let (worker_stop_tx, worker_stop_rx) = watch::channel(false);
    let worker_task = tokio::spawn(worker::run(state.clone(), worker_stop_rx));
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap();

    // Enroll agent into persistent state_dir.
    let (pc_status, pc_body) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        "/api/agents/pair-codes",
        None,
    )
    .await;
    assert_eq!(pc_status, StatusCode::CREATED, "{pc_body}");
    let pair_code = pc_body["pair_code"].as_str().unwrap().to_owned();

    let agent_dir =
        std::env::temp_dir().join(format!("lp-agent-w04-merge-{}", uuid::Uuid::new_v4()));
    let state_store = StateStore::new(&agent_dir);
    let creds = enroll_agent(&base, &pair_code, None, true, &state_store)
        .await
        .expect("agent enrollment");

    let serial = "SYNTH-MERGE-01";
    let wifi_printer = LoopbackBrotherPrinter::start_pt_p950nw(serial).await;

    let build_agent = |dir: &std::path::Path| {
        let usb = Arc::new(MockUsbBackend::new());
        let mut usb_dev = MockUsbDevice::brother_pt_p950nw(serial);
        let ready = brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0);
        for _ in 0..8 {
            usb_dev.push_bulk_read(ready.clone());
        }
        usb.attach(usb_dev);

        let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        mock_wifi.add_ap(
            MockWifiAp::brother_pt_p950nw(7, "77889")
                .with_passphrase("synth-merge-pw-01")
                .with_loopback_endpoints(
                    Some(wifi_printer.tcp_port),
                    None,
                    Some(wifi_printer.snmp_port),
                ),
        );
        let secrets = Arc::new(WifiSecretStore::open(dir).unwrap());
        let wifi_cfg = WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(5),
            scan_timeout: Duration::from_secs(3),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        };
        let pool = WifiConnectionPool::new(Arc::new(mock_wifi), secrets, wifi_cfg, hint);
        let mgr = DeviceManager::new(
            usb,
            CatalogStore::embedded(),
            Arc::new(WriteJournal::in_memory()),
            SessionConfig::fast_for_tests(),
        )
        .with_wifi_pool(pool, true);
        let mut cfg = ClientConfig::from_credentials(creds.clone());
        cfg.hostname = "w04-merge-host".into();
        PlatformClient::new(cfg, mgr).unwrap()
    };

    // Session 1: USB registers printer, then Wi-Fi Direct credential verifies and merges into it.
    let client1 = build_agent(&agent_dir);
    let (stop1_tx, stop1_rx) = watch::channel(false);
    let task1 = tokio::spawn(async move { client1.run(stop1_rx).await });

    wait_for("agent 1 online with USB printer", || async {
        let printers = state.store.printers().unwrap();
        let (_, agents) =
            admin_call(&http, &base, &admin_token, Method::GET, "/api/agents", None).await;
        printers.len() == 1
            && agents["items"][0]["online"] == json!(true)
            && agents["items"][0]["wifi_direct_status"] == json!("ready")
    })
    .await;

    let (scan_code, scan_body) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        &format!("/api/agents/{}/wifi-direct/scan", creds.agent_id),
        Some(json!({})),
    )
    .await;
    assert_eq!(scan_code, StatusCode::OK, "{scan_body}");
    let wd_key = scan_body["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["wifi_direct"]["ssid"] == json!("DIRECT-77889_PT-P950NW"))
        .expect("PT-P950NW AP scanned")["device_key"]
        .as_str()
        .unwrap()
        .to_owned();

    let (cred_code, cred_body) = admin_call(
        &http,
        &base,
        &admin_token,
        Method::POST,
        &format!("/api/agents/{}/wifi-direct/credential", creds.agent_id),
        Some(json!({
            "device_key": wd_key,
            "ssid": "DIRECT-77889_PT-P950NW",
            "password": "synth-merge-pw-01",
            "verify": true
        })),
    )
    .await;
    assert!(
        matches!(cred_code, StatusCode::OK | StatusCode::CREATED),
        "{cred_code} {cred_body}"
    );

    wait_for(
        "USB + Wi-Fi Direct merged into single printer before restart",
        || async {
            let (_, p_body) = admin_call(
                &http,
                &base,
                &admin_token,
                Method::GET,
                "/api/printers",
                None,
            )
            .await;
            let Some(list) = p_body.as_array() else {
                return false;
            };
            if list.len() != 1 {
                return false;
            }
            let Some(channels) = list[0]["agent_channels"].as_array() else {
                return false;
            };
            channels.iter().any(|c| c["transport"] == json!("usb"))
                && channels
                    .iter()
                    .any(|c| c["transport"] == json!("wifi_direct"))
        },
    )
    .await;

    // Shut down agent 1 completely to simulate process restart.
    let _ = stop1_tx.send(true);
    let _ = timeout(Duration::from_secs(5), task1).await;

    // Session 2: fresh agent instance using the SAME state_dir.
    let client2 = build_agent(&agent_dir);
    let (stop2_tx, stop2_rx) = watch::channel(false);
    let task2 = tokio::spawn(async move { client2.run(stop2_rx).await });

    wait_for(
        "merged printer stays single with both channels after restart",
        || async {
            let (_, p_body) = admin_call(
                &http,
                &base,
                &admin_token,
                Method::GET,
                "/api/printers",
                None,
            )
            .await;
            let Some(list) = p_body.as_array() else {
                return false;
            };
            if list.len() != 1 {
                return false;
            }
            let Some(channels) = list[0]["agent_channels"].as_array() else {
                return false;
            };
            channels.iter().any(|c| c["transport"] == json!("usb"))
                && channels
                    .iter()
                    .any(|c| c["transport"] == json!("wifi_direct"))
                && list[0]["active_transport"] == json!("usb")
        },
    )
    .await;

    // Confirm no duplicate printer was created in SQLite.
    assert_eq!(state.store.printers().unwrap().len(), 1);
    assert!(wifi_printer.tcp_bytes.lock().unwrap().is_empty());

    let _ = stop2_tx.send(true);
    let _ = worker_stop_tx.send(true);
    let _ = timeout(Duration::from_secs(3), task2).await;
    server_task.abort();
    worker_task.abort();
    let _ = std::fs::remove_dir_all(&agent_dir);
}
