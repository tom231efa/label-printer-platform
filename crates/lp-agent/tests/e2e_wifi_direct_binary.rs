//! W-09 verification tests:
//! 1. Default build (`#[cfg(not(feature = "mock-wifi-cli"))]`) proves the mock-Wi-Fi CLI entry
//!    point is completely absent from both CLI parsing and the compiled `lp-agent` binary bytes.
//! 2. Feature build (`#[cfg(feature = "mock-wifi-cli")]`) launches the real `lp-agent` executable
//!    against an isolated `label-printer-platform` server + loopback mock Brother printer and
//!    verifies the full flow: capabilities -> scan -> set credential -> register -> print ->
//!    disconnect. Zero real host wireless operations are performed.

#[cfg(not(feature = "mock-wifi-cli"))]
#[test]
fn w09_default_binary_has_no_mock_wifi_cli_code_or_symbols() {
    use std::fs;

    assert!(
        lp_agent::cli::parse_args(["run", "--mock-wifi-fixture", "/tmp/unused.json"]).is_err(),
        "default build must reject --mock-wifi-fixture"
    );
    assert!(
        !lp_agent::cli::help_text().contains("--mock-wifi-fixture"),
        "default help text must not mention --mock-wifi-fixture"
    );

    let bin_path = env!("CARGO_BIN_EXE_lp-agent");
    let bytes = fs::read(bin_path).expect("read compiled default lp-agent binary");
    assert!(!bytes.is_empty());

    let forbidden: &[&[u8]] = &[
        b"--mock-wifi-fixture",
        b"LP_AGENT_MOCK_WIFI_FIXTURE",
        b"load_mock_wifi_fixture_from_path",
        b"mock_wifi_fixture",
    ];
    for needle in forbidden {
        let found = bytes.windows(needle.len()).any(|w| w == *needle);
        assert!(
            !found,
            "default lp-agent binary must NOT contain mock-wifi-cli marker {:?}",
            String::from_utf8_lossy(needle)
        );
    }
}

#[cfg(feature = "mock-wifi-cli")]
mod feature_e2e {
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    use label_printer_platform::{AppState, api, config::Config, worker};
    use lp_agent::{
        usb::mock::brother_status_frame,
        wifi::snmp::{
            BROTHER_SERIAL_OID, BROTHER_STATUS_OID, ber_integer, ber_tlv, encode_oid_arcs,
        },
    };
    use reqwest::{Client, Method, StatusCode};
    use serde_json::{Value, json};
    use std::{
        fs,
        net::Ipv4Addr,
        process::{Child, Command, Stdio},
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

    struct ChildGuard(Option<Child>);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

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
            // (active_print, active_polls_returned)
            let print_state = Arc::new(Mutex::new((false, 0usize)));
            let shutdown = Arc::new(AtomicBool::new(false));

            let serial_owned = serial.to_owned();
            let state_snmp = print_state.clone();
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
                            st.1 += 1;
                            if st.1 >= 2 {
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
            let state_tcp = print_state;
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
                            if !saw_print && n > 8 {
                                saw_print = true;
                                let mut st = state_tcp.lock().unwrap();
                                st.0 = true;
                                st.1 = 0;
                            }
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

    fn png_crc32(tag: &[u8; 4], data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in tag.iter().chain(data.iter()) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
            }
        }
        !crc
    }

    fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        out.extend_from_slice(&png_crc32(tag, data).to_be_bytes());
    }

    fn make_gray_png_b64(width: u32, height: u32) -> String {
        let mut raw = Vec::with_capacity((height * (width + 1)) as usize);
        for y in 0..height {
            raw.push(0u8); // filter = None
            for x in 0..width {
                let dark = (4..24).contains(&x) && (4..24).contains(&y);
                raw.push(if dark { 0u8 } else { 255u8 });
            }
        }
        let mut zlib = Vec::with_capacity(raw.len() + 32);
        zlib.extend_from_slice(&[0x78, 0x01]);
        let chunks: Vec<&[u8]> = raw.chunks(u16::MAX as usize).collect();
        for (idx, chunk) in chunks.iter().enumerate() {
            let is_last = idx + 1 == chunks.len();
            let len = chunk.len() as u16;
            zlib.push(u8::from(is_last));
            zlib.extend_from_slice(&len.to_le_bytes());
            zlib.extend_from_slice(&(!len).to_le_bytes());
            zlib.extend_from_slice(chunk);
        }
        let mut s1 = 1u32;
        let mut s2 = 0u32;
        for &b in &raw {
            s1 = (s1 + u32::from(b)) % 65_521;
            s2 = (s2 + s1) % 65_521;
        }
        zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);

        let mut png = Vec::new();
        png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
        push_png_chunk(&mut png, b"IHDR", &ihdr);
        push_png_chunk(&mut png, b"IDAT", &zlib);
        push_png_chunk(&mut png, b"IEND", &[]);
        BASE64.encode(png)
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

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn w09_real_agent_binary_e2e_capabilities_scan_credential_register_print_disconnect() {
        let run_dir = std::env::temp_dir().join(format!("lp-agent-w09-{}", uuid::Uuid::new_v4()));
        let agent_dir = run_dir.join("agent-state");
        fs::create_dir_all(&agent_dir).unwrap();

        // 1. Start isolated real platform server + worker on an ephemeral loopback port.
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
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let srv_state = state.clone();
        let server_task = tokio::spawn(async move {
            let _ = api::serve(listener, srv_state).await;
        });
        let (worker_stop_tx, worker_stop_rx) = watch::channel(false);
        let worker_task = tokio::spawn(worker::run(state.clone(), worker_stop_rx));

        let http = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap();

        // 2. Start loopback mock Brother PT-P950NW and write the mock-wifi-cli fixture JSON.
        let printer_sim = LoopbackBrotherPrinter::start_pt_p950nw("SYNTH-W09-BIN").await;
        let device_key = "020000020009";
        let ssid = "DIRECT-90909_PT-P950NW";
        let passphrase = "synth-w09-bin-pass";
        let fixture_path = run_dir.join("mock_wifi_fixture.json");
        let fixture_json = json!({
            "supported": true,
            "uplink_hint": {
                "platform_local_ip": "203.0.113.10",
                "platform_peer_ip": "203.0.113.1",
                "protected_nic_ids": ["eth0"],
                "protected_if_indices": [1],
                "uplink_ipv4_addrs": ["203.0.113.10"]
            },
            "nics": [
                {
                    "nic_id": "wlan0",
                    "display_name": "Mock Secondary Wi-Fi #0",
                    "if_index": 20,
                    "mac_address": "02:00:00:01:00:00",
                    "is_physical_wifi": true,
                    "powered": true,
                    "is_primary_uplink": false,
                    "link_state": "disconnected"
                }
            ],
            "aps": [
                {
                    "ssid": ssid,
                    "bssid": "02:00:00:02:00:09",
                    "signal_percent": 88,
                    "security": "wpa2_psk",
                    "visible_in_scan": true,
                    "passphrase": passphrase,
                    "tcp_port": printer_sim.tcp_port,
                    "snmp_port": printer_sim.snmp_port
                }
            ]
        });
        fs::write(
            &fixture_path,
            serde_json::to_vec_pretty(&fixture_json).unwrap(),
        )
        .unwrap();

        // 3. Issue pair code and run real `lp-agent enroll`.
        let (pc_code, pc_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::POST,
            "/api/agents/pair-codes",
            None,
        )
        .await;
        assert_eq!(pc_code, StatusCode::CREATED, "{pc_body}");
        let pair_code = pc_body["pair_code"].as_str().unwrap().to_owned();

        let bin = env!("CARGO_BIN_EXE_lp-agent");
        let base_for_enroll = base_url.clone();
        let code_for_enroll = pair_code.clone();
        let dir_for_enroll = agent_dir.clone();
        let enroll_out = tokio::task::spawn_blocking(move || {
            Command::new(bin)
                .env_remove("HTTP_PROXY")
                .env_remove("HTTPS_PROXY")
                .env_remove("ALL_PROXY")
                .env_remove("http_proxy")
                .env_remove("https_proxy")
                .env_remove("all_proxy")
                .args([
                    "enroll",
                    "--server",
                    &base_for_enroll,
                    "--code",
                    &code_for_enroll,
                    "--state-dir",
                    dir_for_enroll.to_str().unwrap(),
                    "--allow-insecure-lan",
                ])
                .output()
        })
        .await
        .unwrap()
        .expect("spawn lp-agent enroll");
        assert!(
            enroll_out.status.success(),
            "lp-agent enroll failed: stdout={} stderr={}",
            String::from_utf8_lossy(&enroll_out.stdout),
            String::from_utf8_lossy(&enroll_out.stderr)
        );

        // 4. Spawn real `lp-agent run --state-dir ... --mock-wifi-fixture ...`.
        let child = Command::new(bin)
            .env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("all_proxy")
            .args([
                "run",
                "--state-dir",
                agent_dir.to_str().unwrap(),
                "--mock-wifi-fixture",
                fixture_path.to_str().unwrap(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn lp-agent run");
        let _child_guard = ChildGuard(Some(child));

        // 5. Step 1 (Capabilities): wait until agent reports online + wifi_direct ready.
        let agent_id = timeout(Duration::from_secs(15), async {
            loop {
                let (code, body) = admin_call(
                    &http,
                    &base_url,
                    &admin_token,
                    Method::GET,
                    "/api/agents",
                    None,
                )
                .await;
                if code == StatusCode::OK
                    && let Some(items) = body["items"].as_array()
                    && let Some(a) = items.first()
                    && a["online"].as_bool() == Some(true)
                    && a["wifi_direct_status"].as_str() == Some("ready")
                {
                    let has_feat = a["features"]
                        .as_array()
                        .is_some_and(|fs| fs.iter().any(|f| f.as_str() == Some("wifi_direct")));
                    if has_feat {
                        return a["agent_id"].as_str().unwrap().to_owned();
                    }
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("real lp-agent binary must connect and report wifi_direct_status=ready");

        // 6. Step 2 (Scan): POST /api/agents/{id}/wifi-direct/scan.
        let (scan_code, scan_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::POST,
            &format!("/api/agents/{agent_id}/wifi-direct/scan"),
            Some(json!({"include_unrecognized": true})),
        )
        .await;
        assert_eq!(scan_code, StatusCode::OK, "scan failed: {scan_body}");
        assert_eq!(scan_body["host_status"].as_str(), Some("ready"));
        assert!(
            scan_body["devices"].as_array().is_some_and(|ds| ds
                .iter()
                .any(|d| d["device_key"].as_str() == Some(device_key))),
            "scan must discover mock AP {device_key}: {scan_body}"
        );

        // 7. Step 3 & 4 (Set credential + verify + register): POST /api/agents/{id}/wifi-direct/credential.
        let (cred_code, cred_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::POST,
            &format!("/api/agents/{agent_id}/wifi-direct/credential"),
            Some(json!({
                "device_key": device_key,
                "ssid": ssid,
                "password": passphrase,
                "verify": true
            })),
        )
        .await;
        assert!(
            matches!(cred_code, StatusCode::OK | StatusCode::CREATED),
            "set_credential failed ({cred_code}): {cred_body}"
        );
        assert_eq!(cred_body["ok"].as_bool(), Some(true));
        assert_eq!(cred_body["verified_model"].as_str(), Some("PT-P950NW"));
        assert_eq!(cred_body["verified_serial"].as_str(), Some("SYNTH-W09-BIN"));

        let printer_id = timeout(Duration::from_secs(10), async {
            loop {
                let (code, body) = admin_call(
                    &http,
                    &base_url,
                    &admin_token,
                    Method::GET,
                    "/api/printers",
                    None,
                )
                .await;
                if code == StatusCode::OK
                    && let Some(arr) = body.as_array()
                    && let Some(p) = arr.iter().find(|p| {
                        p["model"].as_str() == Some("PT-P950NW")
                            && p["status"].as_str() == Some("ready")
                            && p["active_transport"].as_str() == Some("wifi_direct")
                    })
                {
                    return p["id"].as_str().unwrap().to_owned();
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("verified Wi-Fi Direct printer must be registered and ready");

        // 8. Step 5 (Print): query print capabilities, preview, submit native job, and confirm completion.
        let (cap_code, cap_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::GET,
            &format!("/api/printers/{printer_id}/print-capabilities"),
            None,
        )
        .await;
        assert_eq!(cap_code, StatusCode::OK, "capabilities failed: {cap_body}");
        let settings = cap_body["default_settings"].clone();
        let mode_entry = cap_body["modes"]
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
            .or_else(|| cap_body["page"]["height_px"].as_u64())
            .unwrap_or(140) as u32;
        let w = mode_entry["fixed_length_dots"]
            .as_u64()
            .or_else(|| mode_entry["min_length_dots"].as_u64().map(|v| v.max(360)))
            .or_else(|| cap_body["page"]["width_px"].as_u64())
            .unwrap_or(360) as u32;

        let pages = vec![make_gray_png_b64(w, h)];
        let (pv_code, pv_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer_id,
                "pages_base64": pages,
                "copies": 1,
                "settings": settings
            })),
        )
        .await;
        assert_eq!(pv_code, StatusCode::OK, "preview failed: {pv_body}");

        let (job_code, job_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer_id,
                "name": "W09 Binary E2E Label",
                "pages_base64": pages,
                "copies": 1,
                "settings": pv_body["effective_settings"],
                "media_signature": pv_body["media_signature"],
                "target_fingerprint": pv_body["target_fingerprint"],
                "idempotency_key": "w09-bin-e2e-job-1"
            })),
        )
        .await;
        assert_eq!(
            job_code,
            StatusCode::CREATED,
            "create job failed: {job_body}"
        );
        let job_id = job_body["job"]["id"].as_str().unwrap().to_owned();

        timeout(Duration::from_secs(15), async {
            loop {
                let (code, body) = admin_call(
                    &http,
                    &base_url,
                    &admin_token,
                    Method::GET,
                    "/api/jobs",
                    None,
                )
                .await;
                if code == StatusCode::OK
                    && let Some(arr) = body["items"].as_array()
                    && let Some(job) = arr.iter().find(|j| j["id"].as_str() == Some(&job_id))
                {
                    let status = job["status"].as_str().unwrap_or("");
                    if status == "completed" {
                        return;
                    }
                    assert!(
                        status != "failed" && status != "cancelled",
                        "print job ended unsuccessfully: {job}"
                    );
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("native print job over real lp-agent binary must complete");

        let received_len = printer_sim.tcp_bytes.lock().unwrap().len();
        assert!(
            received_len > 100,
            "loopback Brother printer must have received raster print bytes (got {received_len})"
        );

        // 9. Step 6 (Disconnect): POST /api/agents/{id}/wifi-direct/disconnect and confirm connected=false.
        let (disc_code, disc_body) = admin_call(
            &http,
            &base_url,
            &admin_token,
            Method::POST,
            &format!("/api/agents/{agent_id}/wifi-direct/disconnect"),
            Some(json!({"device_key": device_key})),
        )
        .await;
        assert_eq!(disc_code, StatusCode::OK, "disconnect failed: {disc_body}");

        timeout(Duration::from_secs(8), async {
            loop {
                let (code, body) = admin_call(
                    &http,
                    &base_url,
                    &admin_token,
                    Method::GET,
                    "/api/agents",
                    None,
                )
                .await;
                if code == StatusCode::OK
                    && let Some(items) = body["items"].as_array()
                    && let Some(a) = items
                        .iter()
                        .find(|a| a["agent_id"].as_str() == Some(&agent_id))
                    && let Some(devs) = a["devices"].as_array()
                    && let Some(dev) = devs
                        .iter()
                        .find(|d| d["device_key"].as_str() == Some(device_key))
                    && dev["wifi_direct"]["connected"].as_bool() == Some(false)
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("device must report wifi_direct.connected=false after disconnect");

        drop(_child_guard);
        let _ = worker_stop_tx.send(true);
        worker_task.abort();
        server_task.abort();
        let _ = fs::remove_dir_all(&run_dir);
    }
}
