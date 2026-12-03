//! In-process loopback mock Wi-Fi Direct printers (Brother SNMP/TCP and VC-500W short-lived TCP)
//! plus shared test helpers for `session::wifi_tests`.

#[path = "wifi_test_epson_mock.rs"]
mod epson_mock;

pub(super) use epson_mock::{MockEpsonObserved, MockEpsonServer};

use crate::{
    catalog::CatalogStore,
    session::{DeviceManager, SessionConfig},
    state::WriteJournal,
    usb::mock::{MockUsbBackend, brother_status_frame},
    wifi::{
        UplinkHint,
        mock::MockWifiDirectBackend,
        pool::WifiConnectionPool,
        secrets::WifiSecretStore,
        snmp::{
            BROTHER_QL2_MEDIA_CHIP_OID, BROTHER_SERIAL_OID, BROTHER_STATUS_OID, ber_tlv,
            build_snmp_test_reply, encode_oid_arcs, requested_oid_arcs, wrap_ql2_bson_as_dc1,
        },
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    DeviceProbeRequest, TransportKind, VC500W_REQUEST_CONFIG_XML, VC500W_REQUEST_STATUS_XML,
    WifiScanRequest,
};
use sha2::{Digest, Sha256};
use std::{
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
    sync::{Barrier, Notify},
    time::timeout,
};

pub(super) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn fast_wifi_config() -> WifiDirectConfig {
    WifiDirectConfig {
        idle_timeout: Duration::from_secs(60),
        scan_interval: Duration::from_secs(30),
        connect_timeout: Duration::from_secs(5),
        scan_timeout: Duration::from_secs(3),
        offline_miss_threshold: 2,
        uplink_policy: Default::default(),
    }
}

pub(super) fn build_wifi_manager(
    mock_wifi: MockWifiDirectBackend,
    uplink_hint: UplinkHint,
) -> DeviceManager {
    let secrets = Arc::new(WifiSecretStore::in_memory());
    let pool = WifiConnectionPool::new(
        Arc::new(mock_wifi),
        secrets,
        fast_wifi_config(),
        uplink_hint,
    );
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_pool(pool, true);
    mgr.set_wifi_feature_active(true);
    mgr
}

pub(super) fn assert_primary_uplink_untouched(mock: &MockWifiDirectBackend) {
    if let Some(nic) = mock.nic_snapshot("wlan0")
        && nic.is_primary_uplink
    {
        assert!(
            !nic.touched_by_agent,
            "primary uplink NIC wlan0 must never be touched by Wi-Fi Direct"
        );
    }
}

pub(super) fn probe_req(device_key: &str, no_connect: bool) -> DeviceProbeRequest {
    DeviceProbeRequest {
        device_key: device_key.to_owned(),
        transport: TransportKind::WifiDirect,
        adapter: None,
        model: None,
        timeout_ms: Some(1_500),
        no_connect,
    }
}

pub(super) async fn scan_and_find_key(mgr: &DeviceManager, ssid_contains: &str) -> String {
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok, "scan failed: {scan:?}");
    scan.devices
        .into_iter()
        .find(|d| {
            d.wifi_direct
                .as_ref()
                .is_some_and(|w| w.ssid.contains(ssid_contains))
        })
        .unwrap_or_else(|| panic!("device matching `{ssid_contains}` not discovered"))
        .device_key
}

pub(super) fn brother_wifi_status(
    series_code: u8,
    model_code: u8,
    width_code: u8,
    media_type: u8,
    state_type: u8,
    phase_type: u8,
) -> Vec<u8> {
    let mut f = brother_status_frame(
        model_code, width_code, media_type, state_type, phase_type, 0, 0,
    );
    f[3] = series_code;
    f[5] = 0x30;
    f
}

// ============================================================================
// Mock Brother SNMP + TCP 9100 printer
// ============================================================================

#[derive(Clone)]
pub(crate) struct MockBrotherConfig {
    pub series_code: u8,
    pub model_code: u8,
    pub width_code: u8,
    pub media_type: u8,
    pub serial: String,
    pub ql2_bson_chip: Option<Vec<u8>>,
    pub snmp_enabled: bool,
    pub drop_after_bytes: Option<usize>,
    pub print_gate: Option<Arc<Notify>>,
    pub parallel_barrier: Option<Arc<Barrier>>,
}

#[derive(Default)]
pub(crate) struct MockBrotherObserved {
    pub tcp_bytes: Vec<u8>,
    pub tcp_connections: usize,
    pub tcp_closed_connections: usize,
    pub snmp_status_queries: usize,
    pub snmp_serial_queries: usize,
    pub snmp_chip_queries: usize,
    pub dropped: bool,
    printing_active: bool,
    tcp_finished: bool,
    active_snmp_polls_seen: usize,
    gate_released: bool,
}

pub(crate) struct MockBrotherServer {
    pub tcp_port: u16,
    pub snmp_port: u16,
    pub observed: Arc<Mutex<MockBrotherObserved>>,
    pub writing_started: Arc<Notify>,
    pub cancel_received: Arc<Notify>,
    tcp_closed: Arc<Notify>,
    _shutdown: Arc<AtomicBool>,
}

impl MockBrotherServer {
    pub(super) async fn wait_tcp_closed(&self, expected_closed: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            let notified = self.tcp_closed.notified();
            if self.observed.lock().unwrap().tcp_closed_connections >= expected_closed {
                return;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for mock TCP EOF");
            let _ = timeout(remaining, notified).await;
        }
    }

    pub(crate) async fn start(cfg: MockBrotherConfig) -> Self {
        let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = tcp_listener.local_addr().unwrap().port();
        let snmp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let snmp_port = snmp_sock.local_addr().unwrap().port();

        let observed = Arc::new(Mutex::new(MockBrotherObserved::default()));
        let writing_started = Arc::new(Notify::new());
        let cancel_received = Arc::new(Notify::new());
        let tcp_closed = Arc::new(Notify::new());
        let shutdown = Arc::new(AtomicBool::new(false));

        {
            let cfg = cfg.clone();
            let observed = observed.clone();
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                let status_oid = encode_oid_arcs(&BROTHER_STATUS_OID);
                let serial_oid = encode_oid_arcs(&BROTHER_SERIAL_OID);
                let chip_oid = encode_oid_arcs(&BROTHER_QL2_MEDIA_CHIP_OID);
                let mut buf = [0u8; 512];
                while !shutdown.load(Ordering::Acquire) {
                    let Ok(Ok((n, from))) =
                        timeout(Duration::from_millis(50), snmp_sock.recv_from(&mut buf)).await
                    else {
                        continue;
                    };
                    if !cfg.snmp_enabled {
                        continue;
                    }
                    let req = &buf[..n];
                    let Ok(asked) = requested_oid_arcs(req) else {
                        continue;
                    };
                    let reply_tlv = {
                        let mut st = observed.lock().unwrap();
                        if st.dropped {
                            continue;
                        }
                        if asked == status_oid {
                            st.snmp_status_queries += 1;
                            let is_active = if st.printing_active {
                                st.active_snmp_polls_seen += 1;
                                let gate_ok = cfg.print_gate.is_none() || st.gate_released;
                                if st.tcp_finished && gate_ok && st.active_snmp_polls_seen >= 2 {
                                    st.printing_active = false;
                                    false
                                } else {
                                    true
                                }
                            } else {
                                false
                            };
                            let phase = if is_active { 0x01 } else { 0x00 };
                            let state = if is_active { 0x06 } else { 0x00 };
                            let frame = brother_wifi_status(
                                cfg.series_code,
                                cfg.model_code,
                                cfg.width_code,
                                cfg.media_type,
                                state,
                                phase,
                            );
                            Some(ber_tlv(0x04, &frame))
                        } else if asked == serial_oid {
                            st.snmp_serial_queries += 1;
                            Some(ber_tlv(0x04, cfg.serial.as_bytes()))
                        } else if asked == chip_oid {
                            st.snmp_chip_queries += 1;
                            cfg.ql2_bson_chip.as_ref().map(|b| ber_tlv(0x04, b))
                        } else {
                            None
                        }
                    };
                    if let Some(tlv) = reply_tlv {
                        let reply = build_snmp_test_reply(req, None, &tlv);
                        let _ = snmp_sock.send_to(&reply, from).await;
                    }
                }
            });
        }

        {
            let cfg = cfg.clone();
            let observed = observed.clone();
            let writing_started = writing_started.clone();
            let cancel_received = cancel_received.clone();
            let tcp_closed = tcp_closed.clone();
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                while !shutdown.load(Ordering::Acquire) {
                    let Ok(Ok((mut stream, _))) =
                        timeout(Duration::from_millis(50), tcp_listener.accept()).await
                    else {
                        continue;
                    };
                    let cfg = cfg.clone();
                    let observed = observed.clone();
                    let writing_started = writing_started.clone();
                    let cancel_received = cancel_received.clone();
                    let tcp_closed = tcp_closed.clone();
                    tokio::spawn(async move {
                        observed.lock().unwrap().tcp_connections += 1;
                        let mut buf = [0u8; 4096];
                        let mut conn_bytes = Vec::new();
                        let mut notified_write = false;
                        let mut barrier_crossed = false;
                        let mut gate_spawned = false;
                        while let Ok(n) = stream.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let chunk = &buf[..n];
                            conn_bytes.extend_from_slice(chunk);
                            observed.lock().unwrap().tcp_bytes.extend_from_slice(chunk);

                            let is_cancel = conn_bytes.ends_with(&[0x1B, 0x69, 0x18]);
                            if is_cancel {
                                cancel_received.notify_waiters();
                                continue;
                            }
                            let is_status_req = chunk == [0x1B, 0x69, 0x53]
                                || (conn_bytes.len() <= 8
                                    && conn_bytes.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));

                            if !cfg.snmp_enabled {
                                if chunk.windows(3).any(|w| w == [0x1B, 0x69, 0x53]) {
                                    let idle = brother_wifi_status(
                                        cfg.series_code,
                                        cfg.model_code,
                                        cfg.width_code,
                                        cfg.media_type,
                                        0x00,
                                        0x00,
                                    );
                                    let _ = stream.write_all(&idle).await;
                                    let _ = stream.flush().await;
                                    continue;
                                }
                                if chunk.windows(3).any(|w| w == [0x1B, 0x69, 0x58])
                                    && let Some(ref bson) = cfg.ql2_bson_chip
                                    && let Some(dc1) = wrap_ql2_bson_as_dc1(bson)
                                {
                                    let _ = stream.write_all(&dc1).await;
                                    let _ = stream.flush().await;
                                    continue;
                                }
                                if chunk.iter().any(|&b| b == 0x1A || b == 0x0C) {
                                    let p_print = brother_wifi_status(
                                        cfg.series_code,
                                        cfg.model_code,
                                        cfg.width_code,
                                        cfg.media_type,
                                        0x06,
                                        0x01,
                                    );
                                    let p_done = brother_wifi_status(
                                        cfg.series_code,
                                        cfg.model_code,
                                        cfg.width_code,
                                        cfg.media_type,
                                        0x01,
                                        0x01,
                                    );
                                    let p_wait = brother_wifi_status(
                                        cfg.series_code,
                                        cfg.model_code,
                                        cfg.width_code,
                                        cfg.media_type,
                                        0x06,
                                        0x00,
                                    );
                                    let mut seq = Vec::with_capacity(96);
                                    seq.extend_from_slice(&p_print);
                                    seq.extend_from_slice(&p_done);
                                    seq.extend_from_slice(&p_wait);
                                    let _ = stream.write_all(&seq).await;
                                    let _ = stream.flush().await;
                                }
                                continue;
                            }

                            if !is_status_req {
                                if let Some(ref barrier) = cfg.parallel_barrier
                                    && !barrier_crossed
                                {
                                    barrier_crossed = true;
                                    barrier.wait().await;
                                }
                                if let Some(limit) = cfg.drop_after_bytes
                                    && conn_bytes.len() >= limit
                                {
                                    observed.lock().unwrap().dropped = true;
                                    drop(stream);
                                    return;
                                }
                                {
                                    let mut st = observed.lock().unwrap();
                                    st.printing_active = true;
                                    st.tcp_finished = true;
                                    st.active_snmp_polls_seen = 0;
                                }
                                if !notified_write {
                                    notified_write = true;
                                    writing_started.notify_waiters();
                                }
                                if let Some(ref gate) = cfg.print_gate
                                    && !gate_spawned
                                {
                                    gate_spawned = true;
                                    let gate = gate.clone();
                                    let obs_gate = observed.clone();
                                    tokio::spawn(async move {
                                        gate.notified().await;
                                        obs_gate.lock().unwrap().gate_released = true;
                                    });
                                }
                            }
                        }
                        observed.lock().unwrap().tcp_closed_connections += 1;
                        tcp_closed.notify_waiters();
                    });
                }
            });
        }

        Self {
            tcp_port,
            snmp_port,
            observed,
            writing_started,
            cancel_received,
            tcp_closed,
            _shutdown: shutdown,
        }
    }
}

impl Drop for MockBrotherServer {
    fn drop(&mut self) {
        self._shutdown.store(true, Ordering::Release);
    }
}

// ============================================================================
// Mock Brother VC-500W short-lived TCP 9100 printer
// ============================================================================

#[derive(Default)]
pub(crate) struct MockVc500wObserved {
    pub tcp_connections: usize,
    pub dispatches_accepted: usize,
    pub busy_retries_triggered: usize,
    pub rgb_bytes_received: usize,
    pub hold_printing_after_dispatch: bool,
    pub dispatch_received: Arc<Notify>,
    busy_first_dispatch: bool,
    status_polls_left_printing: usize,
    status_stage_success: bool,
}

pub(crate) struct MockVc500wServer {
    pub tcp_port: u16,
    pub observed: Arc<Mutex<MockVc500wObserved>>,
    _shutdown: Arc<AtomicBool>,
}

fn vc_framed_xml(body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    out.push(0x00);
    out.extend_from_slice(body);
    out
}

fn vc_ack_xml(code: i32) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><status><code>{code}</code></status>")
        .into_bytes()
}

fn extract_xml_usize(xml: &str, tag: &str) -> Option<usize> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    xml[start..end].trim().parse().ok()
}

impl MockVc500wServer {
    pub(crate) async fn start(serial: &str, cassette: &str, busy_first_dispatch: bool) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = listener.local_addr().unwrap().port();
        let observed = Arc::new(Mutex::new(MockVc500wObserved {
            busy_first_dispatch,
            ..Default::default()
        }));
        let shutdown = Arc::new(AtomicBool::new(false));
        let config_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><config><model_name>Brother VC-500W</model_name><serial_number>{serial}</serial_number><crossweb_dpi>313</crossweb_dpi><cassette_type>{cassette}</cassette_type><mediaModes><mediaMode><mode>vivid</mode><speed>1</speed><lpi>313</lpi></mediaMode></mediaModes></config>"#
        )
        .into_bytes();

        let obs_bg = observed.clone();
        let shut_bg = shutdown.clone();
        tokio::spawn(async move {
            while !shut_bg.load(Ordering::Acquire) {
                let Ok(Ok((mut stream, _))) =
                    timeout(Duration::from_millis(50), listener.accept()).await
                else {
                    continue;
                };
                let obs = obs_bg.clone();
                let cfg_bytes = config_xml.clone();
                tokio::spawn(async move {
                    obs.lock().unwrap().tcp_connections += 1;
                    let mut req_buf = Vec::new();
                    let mut tmp = [0u8; 2048];
                    let text = loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        req_buf.extend_from_slice(&tmp[..n]);
                        let s = String::from_utf8_lossy(&req_buf);
                        if s.contains("config.xml")
                            || s.contains("status.xml")
                            || s.contains("</print>")
                        {
                            break s.into_owned();
                        }
                    };

                    if text.as_bytes().starts_with(VC500W_REQUEST_CONFIG_XML)
                        || text.contains("config.xml")
                    {
                        let _ = stream.write_all(&vc_framed_xml(&cfg_bytes)).await;
                        let _ = stream.flush().await;
                        return;
                    }

                    if text.as_bytes().starts_with(VC500W_REQUEST_STATUS_XML)
                        || text.contains("status.xml")
                    {
                        let (state, stage) = {
                            let mut st = obs.lock().unwrap();
                            if st.status_polls_left_printing > 0 {
                                st.status_polls_left_printing -= 1;
                                ("BUSY", "PRINTING")
                            } else if st.status_stage_success {
                                ("IDLE", "SUCCESS")
                            } else {
                                ("IDLE", "READY FOR PRINT")
                            }
                        };
                        let status_xml = format!(
                            r#"<?xml version="1.0" encoding="UTF-8"?><status><print_state>{state}</print_state><print_job_stage>{stage}</print_job_stage><print_job_error>NONE</print_job_error><remain>115.0</remain></status>"#
                        );
                        let _ = stream
                            .write_all(&vc_framed_xml(status_xml.as_bytes()))
                            .await;
                        let _ = stream.flush().await;
                        return;
                    }

                    if text.contains("</print>") {
                        let datasize = extract_xml_usize(&text, "datasize").unwrap_or(0);
                        let should_busy = {
                            let mut st = obs.lock().unwrap();
                            if st.busy_first_dispatch {
                                st.busy_first_dispatch = false;
                                st.busy_retries_triggered += 1;
                                true
                            } else {
                                false
                            }
                        };
                        if should_busy {
                            let _ = stream.write_all(&vc_ack_xml(1)).await;
                            let _ = stream.flush().await;
                            return;
                        }
                        let _ = stream.write_all(&vc_ack_xml(0)).await;
                        let _ = stream.flush().await;

                        let xml_end = text.find("</print>").unwrap() + "</print>".len();
                        let mut got = req_buf.len().saturating_sub(xml_end);
                        while got < datasize {
                            let Ok(n) = stream.read(&mut tmp).await else {
                                return;
                            };
                            if n == 0 {
                                return;
                            }
                            got += n;
                        }
                        let notify = {
                            let mut st = obs.lock().unwrap();
                            st.dispatches_accepted += 1;
                            st.rgb_bytes_received += got;
                            st.status_polls_left_printing = if st.hold_printing_after_dispatch {
                                200
                            } else {
                                1
                            };
                            st.status_stage_success = !st.hold_printing_after_dispatch;
                            st.dispatch_received.clone()
                        };
                        let _ = stream.write_all(&vc_ack_xml(0)).await;
                        let _ = stream.flush().await;
                        notify.notify_waiters();
                    }
                });
            }
        });

        Self {
            tcp_port,
            observed,
            _shutdown: shutdown,
        }
    }
}

impl Drop for MockVc500wServer {
    fn drop(&mut self) {
        self._shutdown.store(true, Ordering::Release);
    }
}
