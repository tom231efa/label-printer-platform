//! Parity tests for legacy Brother QL (`ql-g`) direct-thermal rolls (`0x8A`/`0x8B` on
//! `QL-1115NWB`) across USB, generic `ByteChannel` (shared with BT Classic and Wi-Fi Direct TCP
//! fallback), and Wi-Fi Direct SNMP one-way, plus isolation from non-`QL-1115NWB` and `brother_ql2`.

use super::{
    DeviceManager, DeviceSlot, SessionConfig,
    brother_parity_tests::{make_usb_manager, sha256_hex},
    brother_ql::{BrotherQlJobParams, execute_brother_ql_job_on_channel},
    usb_families_tests::{brother_32b_frame, mock_brother_usb},
};
use crate::{
    catalog::CatalogStore,
    channel::{ByteChannel, ChannelError, ChannelResult},
    state::WriteJournal,
    usb::mock::MockUsbBackend,
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::WifiConnectionPool,
        secrets::WifiSecretStore,
        snmp::{
            BROTHER_SERIAL_OID, BROTHER_STATUS_OID, ber_tlv, build_snmp_test_reply,
            encode_oid_arcs, requested_oid_arcs,
        },
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherQl2UsbPlan, BrotherQl2WifiDirectPlan, BrotherQlUsbPlan,
    BrotherQlWifiDirectPlan, ByteRange, ErrorCode, ExpectedBrotherQl2Media, ExpectedBrotherQlMedia,
    ExpectedMedia, JobDispatch, JobOutcome, TransportKind, TransportPlan, WifiScanRequest,
    WifiSecurityKind,
};
use std::{
    collections::VecDeque,
    future::Future,
    net::Ipv4Addr,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, UdpSocket},
    time::timeout,
};

const QL_SERIES: u8 = 0x34;
const QL2_SERIES: u8 = 0x44;
const QL_1115NWB_MODEL: u8 = 0x45;
const QL_1110NWB_MODEL: u8 = 0x44;
const QL_2150NWB_MODEL: u8 = 0x35;
const QL_1115NWB_PID: u16 = 0x20AB;
const QL_1110NWB_PID: u16 = 0x20A8;
const QL_2150NWB_PID: u16 = 0x222A;

struct MemoryByteChannel {
    reads: VecDeque<Vec<u8>>,
    written: Vec<u8>,
}

impl MemoryByteChannel {
    fn new(reads: Vec<Vec<u8>>) -> Self {
        Self {
            reads: reads.into(),
            written: Vec::new(),
        }
    }
}

impl ByteChannel for MemoryByteChannel {
    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        _timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = ChannelResult<usize>> + Send + 'a>> {
        self.written.extend_from_slice(data);
        Box::pin(std::future::ready(Ok(data.len())))
    }

    fn read<'a>(
        &'a mut self,
        _max_len: usize,
        _timeout: Duration,
    ) -> Pin<Box<dyn Future<Output = ChannelResult<Vec<u8>>> + Send + 'a>> {
        let next = if self.written.is_empty() {
            Err(ChannelError::Timeout)
        } else {
            self.reads.pop_front().ok_or(ChannelError::Timeout)
        };
        Box::pin(std::future::ready(next))
    }

    fn close<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = ChannelResult<()>> + Send + 'a>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

fn ql_frame(s: u8, m: u8, mt: u8, w: u8, l: u8, st: u8, ph: u8) -> Vec<u8> {
    brother_32b_frame(s, m, 0x30, 0x00, 0x00, w, mt, l, st, ph, 0x00)
}

fn exp_ql(model: u8, media_type: u8, width: u8, length: u8) -> ExpectedBrotherQlMedia {
    ExpectedBrotherQlMedia {
        series_code: QL_SERIES,
        model_code: model,
        media_type,
        media_width_code: width,
        media_length_code: length,
        require_two_color_detected: false,
    }
}

fn ql_usb_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
    payload: &[u8],
    expected: Option<ExpectedBrotherQlMedia>,
) -> JobDispatch {
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::Usb,
        adapter: "brother_ql".into(),
        model: model.into(),
        payload_url: format!("/p/{job_id}"),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: expected.map(ExpectedMedia::BrotherQl),
        transport_plan: TransportPlan::BrotherQlUsb(BrotherQlUsbPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            chunk_size: 4096,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 500,
            print_timeout_ms: 1_500,
        }),
    }
}

fn ql_wifi_dispatch(
    job_id: &str,
    device_key: &str,
    model: &str,
    payload: &[u8],
    expected: Option<ExpectedBrotherQlMedia>,
) -> JobDispatch {
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::WifiDirect,
        adapter: "brother_ql".into(),
        model: model.into(),
        payload_url: format!("/p/{job_id}"),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: expected.map(ExpectedMedia::BrotherQl),
        transport_plan: TransportPlan::BrotherQlWifiDirect(BrotherQlWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 4096,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 200,
            status_timeout_ms: 1_500,
            write_timeout_ms: 2_000,
            print_timeout_ms: 4_000,
        }),
    }
}

#[derive(Clone, Copy)]
struct QlSnmpFrameState {
    series: u8,
    model: u8,
    media_type: u8,
    width: u8,
    length: u8,
    post_media_type: Option<u8>,
}

struct MockQlWifiServer {
    tcp_port: u16,
    snmp_port: u16,
    tcp_bytes: Arc<AtomicUsize>,
    _shutdown: Arc<AtomicBool>,
}

impl MockQlWifiServer {
    async fn start(state: QlSnmpFrameState) -> Self {
        let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = tcp_listener.local_addr().unwrap().port();
        let snmp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let snmp_port = snmp_sock.local_addr().unwrap().port();
        let frame_cfg = Arc::new(Mutex::new(state));
        let active = Arc::new(Mutex::new((false, 0usize)));
        let tcp_bytes = Arc::new(AtomicUsize::new(0));
        let shutdown = Arc::new(AtomicBool::new(false));

        let (cfg_s, act_s, sd_s) = (frame_cfg.clone(), active.clone(), shutdown.clone());
        tokio::spawn(async move {
            let status_oid = encode_oid_arcs(&BROTHER_STATUS_OID);
            let serial_oid = encode_oid_arcs(&BROTHER_SERIAL_OID);
            let mut buf = [0u8; 512];
            while !sd_s.load(Ordering::Acquire) {
                let Ok(Ok((n, from))) =
                    timeout(Duration::from_millis(50), snmp_sock.recv_from(&mut buf)).await
                else {
                    continue;
                };
                let Ok(asked) = requested_oid_arcs(&buf[..n]) else {
                    continue;
                };
                let tlv = if asked == status_oid {
                    let (is_active, completed, cfg) = {
                        let mut a = act_s.lock().unwrap();
                        let (is_active, completed) = if a.0 {
                            a.1 += 1;
                            if a.1 >= 2 {
                                a.0 = false;
                                (false, true)
                            } else {
                                (true, false)
                            }
                        } else {
                            (false, false)
                        };
                        (is_active, completed, *cfg_s.lock().unwrap())
                    };
                    let mt = if completed {
                        cfg.post_media_type.unwrap_or(cfg.media_type)
                    } else {
                        cfg.media_type
                    };
                    let (st, ph) = if is_active {
                        (0x06, 0x01)
                    } else {
                        (0x00, 0x00)
                    };
                    Some(ber_tlv(
                        0x04,
                        &ql_frame(cfg.series, cfg.model, mt, cfg.width, cfg.length, st, ph),
                    ))
                } else if asked == serial_oid {
                    Some(ber_tlv(0x04, b"QLDT1115"))
                } else {
                    None
                };
                if let Some(tlv) = tlv {
                    let reply = build_snmp_test_reply(&buf[..n], None, &tlv);
                    let _ = snmp_sock.send_to(&reply, from).await;
                }
            }
        });

        let (act_t, bytes_t, sd_t) = (active.clone(), tcp_bytes.clone(), shutdown.clone());
        tokio::spawn(async move {
            while !sd_t.load(Ordering::Acquire) {
                let Ok(Ok((mut stream, _))) =
                    timeout(Duration::from_millis(50), tcp_listener.accept()).await
                else {
                    continue;
                };
                let (act_c, bytes_c) = (act_t.clone(), bytes_t.clone());
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = stream.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        bytes_c.fetch_add(n, Ordering::AcqRel);
                        let mut a = act_c.lock().unwrap();
                        a.0 = true;
                        a.1 = 0;
                    }
                });
            }
        });

        Self {
            tcp_port,
            snmp_port,
            tcp_bytes,
            _shutdown: shutdown,
        }
    }
}

async fn setup_wifi_manager(
    slot_id: u8,
    ssid: &str,
    passphrase: &str,
    srv: &MockQlWifiServer,
) -> (DeviceManager, String) {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(
        MockWifiAp::custom(slot_id, ssid, WifiSecurityKind::Wpa2Psk, Some(passphrase))
            .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port)),
    );
    let pool = WifiConnectionPool::new(
        Arc::new(mock_wifi),
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(5),
            scan_timeout: Duration::from_secs(3),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
        hint,
    );
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_pool(pool, true);
    mgr.set_wifi_feature_active(true);
    mgr.refresh_capabilities().await;
    let scan = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(scan.ok, "scan failed: {scan:?}");
    let dev = scan
        .devices
        .iter()
        .find(|d| d.wifi_direct.as_ref().is_some_and(|w| w.ssid == ssid))
        .expect("target AP discovered");
    (mgr, dev.device_key.clone())
}

#[tokio::test]
async fn ql_1115nwb_usb_prints_all_four_dt_rolls() {
    for (idx, (code, mt, w, l)) in [
        ("dt90", 0x8Au8, 90u8, 0u8),
        ("dt102", 0x8A, 102, 0),
        ("dt102x51", 0x8B, 102, 51),
        ("dt102x152", 0x8B, 102, 152),
    ]
    .into_iter()
    .enumerate()
    {
        let serial = format!("QL1115DT{idx}");
        let mut dev = mock_brother_usb(
            QL_1115NWB_PID,
            &serial,
            Some("QL-1115NWB"),
            Some("QL-1115NWB"),
        );
        let key = dev.summary.device_key.clone();
        for (st, ph) in [(0x00, 0x00), (0x06, 0x01), (0x01, 0x00), (0x06, 0x00)] {
            dev.push_bulk_read(ql_frame(QL_SERIES, QL_1115NWB_MODEL, mt, w, l, st, ph));
        }
        let backend = Arc::new(MockUsbBackend::new());
        backend.attach(dev);
        let mgr = make_usb_manager(backend.clone());
        let payload = b"\x1B@\x1Bia\x01DT-PAGE\x1A".to_vec();
        let dispatch = ql_usb_dispatch(
            &format!("job-usb-{code}"),
            &key,
            "QL-1115NWB",
            &payload,
            Some(exp_ql(QL_1115NWB_MODEL, mt, w, l)),
        );
        let res = mgr.execute_job(&dispatch, &payload, None).await;
        assert_eq!(
            res.outcome,
            JobOutcome::Completed,
            "USB DT roll {code} should complete, got {:?} ({:?})",
            res.error_code,
            res.message
        );
        assert_eq!(res.confirmed_pages, 1);
        assert!(backend.written_bytes(&key).len() > 3);
    }
}

#[tokio::test]
async fn ql_1115nwb_channel_prints_dt_and_rejects_dk_dt_mismatch_and_mid_print_swap() {
    let mgr = make_usb_manager(Arc::new(MockUsbBackend::new()));
    let catalog = mgr.catalog().current();
    let slot = DeviceSlot::default();
    let payload = b"\x1B@\x1Bia\x01DT-CH\x1A".to_vec();
    let page_ranges = [ByteRange {
        offset: 0,
        len: payload.len(),
    }];
    let params = BrotherQlJobParams {
        pages: &page_ranges,
        chunk_size: 4096,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        status_timeout_ms: 500,
        print_timeout_ms: 1_500,
    };

    // 1. Happy path for dt102 over generic ByteChannel.
    let mut ok_ch = MemoryByteChannel::new(vec![
        ql_frame(QL_SERIES, QL_1115NWB_MODEL, 0x8A, 102, 0, 0x00, 0x00),
        ql_frame(QL_SERIES, QL_1115NWB_MODEL, 0x8A, 102, 0, 0x06, 0x01),
        ql_frame(QL_SERIES, QL_1115NWB_MODEL, 0x8A, 102, 0, 0x01, 0x00),
        ql_frame(QL_SERIES, QL_1115NWB_MODEL, 0x8A, 102, 0, 0x06, 0x00),
    ]);
    let dispatch = ql_usb_dispatch(
        "job-ch-dt102",
        "bt:ql1115",
        "QL-1115NWB",
        &payload,
        Some(exp_ql(QL_1115NWB_MODEL, 0x8A, 102, 0)),
    );
    let res = execute_brother_ql_job_on_channel(
        &mgr, &mut ok_ch, &slot, &catalog, &dispatch, params, &payload, None,
    )
    .await;
    assert_eq!(res.outcome, JobOutcome::Completed, "{:?}", res.message);

    // 2. Pre-start cross-mismatch between identical-size DK and DT rolls fails with 0 print bytes.
    for (loaded_mt, expected_mt, w, l) in [
        (0x0Au8, 0x8Au8, 102u8, 0u8),
        (0x4A, 0x8A, 102, 0),
        (0x8A, 0x0A, 102, 0),
        (0x0B, 0x8B, 102, 51),
        (0x4B, 0x8B, 102, 51),
        (0x8B, 0x0B, 102, 51),
    ] {
        let mut ch = MemoryByteChannel::new(vec![ql_frame(
            QL_SERIES,
            QL_1115NWB_MODEL,
            loaded_mt,
            w,
            l,
            0x00,
            0x00,
        )]);
        let mismatch_dispatch = ql_usb_dispatch(
            &format!("job-ch-mis-{loaded_mt:02x}-{expected_mt:02x}"),
            "bt:ql1115",
            "QL-1115NWB",
            &payload,
            Some(exp_ql(QL_1115NWB_MODEL, expected_mt, w, l)),
        );
        let res = execute_brother_ql_job_on_channel(
            &mgr,
            &mut ch,
            &slot,
            &catalog,
            &mismatch_dispatch,
            params,
            &payload,
            None,
        )
        .await;
        assert_eq!(res.outcome, JobOutcome::PreStartFailed);
        assert_eq!(res.error_code, Some(ErrorCode::MediaChanged));
        assert_eq!(ch.written, b"\x1BiS");
    }

    // 3. Mid-print swap on completion frame between DT and DK of identical size fails Uncertain.
    for (start_mt, done_mt, w, l) in [(0x8Au8, 0x0Au8, 102u8, 0u8), (0x8B, 0x0B, 102, 51)] {
        let mut swap_ch = MemoryByteChannel::new(vec![
            ql_frame(QL_SERIES, QL_1115NWB_MODEL, start_mt, w, l, 0x00, 0x00),
            ql_frame(QL_SERIES, QL_1115NWB_MODEL, start_mt, w, l, 0x06, 0x01),
            ql_frame(QL_SERIES, QL_1115NWB_MODEL, start_mt, w, l, 0x01, 0x00),
            ql_frame(QL_SERIES, QL_1115NWB_MODEL, done_mt, w, l, 0x06, 0x00),
        ]);
        let swap_dispatch = ql_usb_dispatch(
            &format!("job-ch-swap-{start_mt:02x}-{done_mt:02x}"),
            "bt:ql1115",
            "QL-1115NWB",
            &payload,
            Some(exp_ql(QL_1115NWB_MODEL, start_mt, w, l)),
        );
        let res = execute_brother_ql_job_on_channel(
            &mgr,
            &mut swap_ch,
            &slot,
            &catalog,
            &swap_dispatch,
            params,
            &payload,
            None,
        )
        .await;
        assert_eq!(res.outcome, JobOutcome::Uncertain);
        assert_eq!(res.error_code, Some(ErrorCode::MediaChanged));
    }
}

#[tokio::test]
async fn ql_1115nwb_wifi_direct_snmp_prints_dt_and_rejects_dk_dt_mismatch_and_swap() {
    let payload = b"\x1B@\x1Bia\x01\x1Bi!\x00DT-WIFI\x1A".to_vec();

    // 1. dt102x51 completes cleanly via SNMP precheck + TCP 9100 + SNMP completion.
    let srv_ok = MockQlWifiServer::start(QlSnmpFrameState {
        series: QL_SERIES,
        model: QL_1115NWB_MODEL,
        media_type: 0x8B,
        width: 102,
        length: 51,
        post_media_type: None,
    })
    .await;
    let (mgr_ok, key_ok) =
        setup_wifi_manager(21, "DIRECT-11150_QL-1115NWB", "11111150", &srv_ok).await;
    let res_ok = mgr_ok
        .execute_job(
            &ql_wifi_dispatch(
                "job-wifi-dt102x51",
                &key_ok,
                "QL-1115NWB",
                &payload,
                Some(exp_ql(QL_1115NWB_MODEL, 0x8B, 102, 51)),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(
        res_ok.outcome,
        JobOutcome::Completed,
        "{:?}",
        res_ok.message
    );
    assert!(srv_ok.tcp_bytes.load(Ordering::Acquire) >= payload.len());

    // 2. Pre-start mismatch: loaded DT (0x8B) vs expected DK (0x0B) sends 0 TCP bytes.
    let srv_mis = MockQlWifiServer::start(QlSnmpFrameState {
        series: QL_SERIES,
        model: QL_1115NWB_MODEL,
        media_type: 0x8B,
        width: 102,
        length: 51,
        post_media_type: None,
    })
    .await;
    let (mgr_mis, key_mis) =
        setup_wifi_manager(22, "DIRECT-11151_QL-1115NWB", "11111151", &srv_mis).await;
    let res_mis = mgr_mis
        .execute_job(
            &ql_wifi_dispatch(
                "job-wifi-dk-vs-dt",
                &key_mis,
                "QL-1115NWB",
                &payload,
                Some(exp_ql(QL_1115NWB_MODEL, 0x0B, 102, 51)),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(res_mis.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_mis.error_code, Some(ErrorCode::MediaChanged));
    assert_eq!(srv_mis.tcp_bytes.load(Ordering::Acquire), 0);

    // 3. Mid-print SNMP completion swap (0x8B -> 0x0B) fails Uncertain with MediaChanged.
    let srv_swap = MockQlWifiServer::start(QlSnmpFrameState {
        series: QL_SERIES,
        model: QL_1115NWB_MODEL,
        media_type: 0x8B,
        width: 102,
        length: 51,
        post_media_type: Some(0x0B),
    })
    .await;
    let (mgr_swap, key_swap) =
        setup_wifi_manager(23, "DIRECT-11152_QL-1115NWB", "11111152", &srv_swap).await;
    let res_swap = mgr_swap
        .execute_job(
            &ql_wifi_dispatch(
                "job-wifi-dt-swap",
                &key_swap,
                "QL-1115NWB",
                &payload,
                Some(exp_ql(QL_1115NWB_MODEL, 0x8B, 102, 51)),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(res_swap.outcome, JobOutcome::Uncertain);
    assert_eq!(res_swap.error_code, Some(ErrorCode::MediaChanged));
}

#[tokio::test]
async fn non_ql1115_and_ql2_reject_dt_codes_pre_start() {
    let payload = b"\x1B@\x1Bia\x01REJECT-DT\x1A".to_vec();

    // 1. QL-1110NWB (USB) reporting 0x8A must reject pre-start as unsupported media.
    let mut dev_1110 = mock_brother_usb(
        QL_1110NWB_PID,
        "QL1110DT",
        Some("QL-1110NWB"),
        Some("QL-1110NWB"),
    );
    let key_1110 = dev_1110.summary.device_key.clone();
    dev_1110.push_bulk_read(ql_frame(
        QL_SERIES,
        QL_1110NWB_MODEL,
        0x8A,
        102,
        0,
        0x00,
        0x00,
    ));
    let usb_backend = Arc::new(MockUsbBackend::new());
    usb_backend.attach(dev_1110);
    let usb_mgr = make_usb_manager(usb_backend.clone());
    let res_1110 = usb_mgr
        .execute_job(
            &ql_usb_dispatch(
                "job-1110-dt",
                &key_1110,
                "QL-1110NWB",
                &payload,
                Some(exp_ql(QL_1110NWB_MODEL, 0x8A, 102, 0)),
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(res_1110.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_1110.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(res_1110.message.as_deref(), Some("不支持该标签规格"));
    assert_eq!(usb_backend.written_bytes(&key_1110), b"\x1BiS");

    // 2. QL-1110NWB (Wi-Fi Direct SNMP) reporting 0x8A rejects pre-start with 0 TCP bytes.
    let srv_1110 = MockQlWifiServer::start(QlSnmpFrameState {
        series: QL_SERIES,
        model: QL_1110NWB_MODEL,
        media_type: 0x8A,
        width: 102,
        length: 0,
        post_media_type: None,
    })
    .await;
    let (wifi_mgr_1110, wifi_key_1110) =
        setup_wifi_manager(24, "DIRECT-11100_QL-1110NWB", "11111100", &srv_1110).await;
    let res_1110_wifi = wifi_mgr_1110
        .execute_job(
            &ql_wifi_dispatch(
                "job-1110-wifi-dt",
                &wifi_key_1110,
                "QL-1110NWB",
                &payload,
                None,
            ),
            &payload,
            None,
        )
        .await;
    assert_eq!(res_1110_wifi.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_1110_wifi.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(res_1110_wifi.message.as_deref(), Some("不支持该标签规格"));
    assert_eq!(srv_1110.tcp_bytes.load(Ordering::Acquire), 0);

    // 3. QL-2150NWB (brother_ql2) rejects 0x8A over USB and Wi-Fi Direct SNMP as unrecognized roll.
    let mut dev_ql2 = mock_brother_usb(
        QL_2150NWB_PID,
        "QL2150DT",
        Some("QL-2150NWB"),
        Some("Brother QL-2150NWB"),
    );
    let key_ql2 = dev_ql2.summary.device_key.clone();
    dev_ql2.push_bulk_read(ql_frame(
        QL2_SERIES,
        QL_2150NWB_MODEL,
        0x8A,
        62,
        0,
        0x00,
        0x00,
    ));
    usb_backend.attach(dev_ql2);
    let res_ql2_usb = usb_mgr
        .execute_job(
            &JobDispatch {
                job_id: "job-ql2-usb-dt".into(),
                device_key: key_ql2.clone(),
                transport: TransportKind::Usb,
                adapter: "brother_ql2".into(),
                model: "QL-2150NWB".into(),
                payload_url: "/p/ql2".into(),
                payload_ticket: "t".into(),
                payload_sha256: sha256_hex(&payload),
                payload_bytes: payload.len(),
                total_pages: 1,
                expected_media: Some(ExpectedMedia::BrotherQl2(ExpectedBrotherQl2Media {
                    series_code: QL2_SERIES,
                    model_code: QL_2150NWB_MODEL,
                    media_type: 0x8A,
                    media_width_code: 62,
                    media_length_code: 0,
                    require_two_color: false,
                    require_mode9: false,
                    expected_color_mode_code: None,
                })),
                transport_plan: TransportPlan::BrotherQl2Usb(BrotherQl2UsbPlan {
                    pages: vec![ByteRange {
                        offset: 0,
                        len: payload.len(),
                    }],
                    chunk_size: 4096,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 500,
                    write_timeout_ms: 500,
                    print_timeout_ms: 1_500,
                }),
            },
            &payload,
            None,
        )
        .await;
    assert_eq!(res_ql2_usb.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_ql2_usb.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(res_ql2_usb.message.as_deref(), Some("未识别标签卷"));
    assert_eq!(usb_backend.written_bytes(&key_ql2), b"\x1BiS");

    let srv_ql2 = MockQlWifiServer::start(QlSnmpFrameState {
        series: QL2_SERIES,
        model: QL_2150NWB_MODEL,
        media_type: 0x8A,
        width: 62,
        length: 0,
        post_media_type: None,
    })
    .await;
    let (wifi_mgr_ql2, wifi_key_ql2) =
        setup_wifi_manager(25, "DIRECT-21500_QL-2150NWB", "11121500", &srv_ql2).await;
    let res_ql2_wifi = wifi_mgr_ql2
        .execute_job(
            &JobDispatch {
                job_id: "job-ql2-wifi-dt".into(),
                device_key: wifi_key_ql2,
                transport: TransportKind::WifiDirect,
                adapter: "brother_ql2".into(),
                model: "QL-2150NWB".into(),
                payload_url: "/p/ql2-wifi".into(),
                payload_ticket: "t".into(),
                payload_sha256: sha256_hex(&payload),
                payload_bytes: payload.len(),
                total_pages: 1,
                expected_media: None,
                transport_plan: TransportPlan::BrotherQl2WifiDirect(BrotherQl2WifiDirectPlan {
                    pages: vec![ByteRange {
                        offset: 0,
                        len: payload.len(),
                    }],
                    tcp_port: 9100,
                    prefer_snmp: true,
                    chunk_size: 4096,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    connect_timeout_ms: 2_000,
                    snmp_timeout_ms: 200,
                    status_timeout_ms: 1_500,
                    write_timeout_ms: 2_000,
                    print_timeout_ms: 4_000,
                }),
            },
            &payload,
            None,
        )
        .await;
    assert_eq!(res_ql2_wifi.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_ql2_wifi.error_code, Some(ErrorCode::DeviceErrorState));
    assert_eq!(res_ql2_wifi.message.as_deref(), Some("未识别标签卷"));
    assert_eq!(srv_ql2.tcp_bytes.load(Ordering::Acquire), 0);
}
