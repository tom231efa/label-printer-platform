//! Wi-Fi Direct SNMP one-way and TCP two-way fallback parity tests for Brother PT dual-bay PVC
//! tube printing (`PT-E850TKW`).

use super::{
    DeviceManager, SessionConfig,
    brother_parity_tests::{dual_bay_status, normal_tape_page, pvc_tube_page, sha256_hex},
};
use crate::{
    catalog::CatalogStore,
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
    BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, ExpectedBrotherMedia, ExpectedMedia,
    JobDispatch, JobOutcome, TransportKind, TransportPlan, WifiScanRequest, WifiSecurityKind,
};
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
    time::timeout,
};

#[derive(Clone, Copy)]
struct DualBayFrameState {
    width: u8,
    media_type: u8,
    tube: u8,
    ribbon: u8,
    level: u8,
}

struct MockDualBayWifiServer {
    tcp_port: u16,
    snmp_port: u16,
    frame_cfg: Arc<Mutex<DualBayFrameState>>,
    _shutdown: Arc<AtomicBool>,
}

impl MockDualBayWifiServer {
    async fn start(snmp_enabled: bool, initial: DualBayFrameState) -> Self {
        let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = tcp_listener.local_addr().unwrap().port();
        let snmp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let snmp_port = snmp_sock.local_addr().unwrap().port();
        let frame_cfg = Arc::new(Mutex::new(initial));
        let active = Arc::new(Mutex::new((false, 0usize)));
        let shutdown = Arc::new(AtomicBool::new(false));

        {
            let frame_cfg = frame_cfg.clone();
            let active = active.clone();
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                let status_oid = encode_oid_arcs(&BROTHER_STATUS_OID);
                let serial_oid = encode_oid_arcs(&BROTHER_SERIAL_OID);
                let mut buf = [0u8; 512];
                while !shutdown.load(Ordering::Acquire) {
                    let Ok(Ok((n, from))) =
                        timeout(Duration::from_millis(50), snmp_sock.recv_from(&mut buf)).await
                    else {
                        continue;
                    };
                    if !snmp_enabled {
                        continue;
                    }
                    let Ok(asked) = requested_oid_arcs(&buf[..n]) else {
                        continue;
                    };
                    let tlv = if asked == status_oid {
                        let (is_active, cfg) = {
                            let mut a = active.lock().unwrap();
                            let is_active = if a.0 {
                                a.1 += 1;
                                if a.1 >= 2 {
                                    a.0 = false;
                                    false
                                } else {
                                    true
                                }
                            } else {
                                false
                            };
                            (is_active, *frame_cfg.lock().unwrap())
                        };
                        let (st, ph) = if is_active {
                            (0x06, 0x01)
                        } else {
                            (0x00, 0x00)
                        };
                        Some(ber_tlv(
                            0x04,
                            &dual_bay_status(
                                0x6D,
                                cfg.width,
                                cfg.media_type,
                                st,
                                ph,
                                cfg.tube,
                                cfg.ribbon,
                                cfg.level,
                            ),
                        ))
                    } else if asked == serial_oid {
                        Some(ber_tlv(0x04, b"E850-WD-01"))
                    } else {
                        None
                    };
                    if let Some(tlv) = tlv {
                        let reply = build_snmp_test_reply(&buf[..n], None, &tlv);
                        let _ = snmp_sock.send_to(&reply, from).await;
                    }
                }
            });
        }

        {
            let frame_cfg = frame_cfg.clone();
            let active = active.clone();
            let shutdown = shutdown.clone();
            tokio::spawn(async move {
                while !shutdown.load(Ordering::Acquire) {
                    let Ok(Ok((mut stream, _))) =
                        timeout(Duration::from_millis(50), tcp_listener.accept()).await
                    else {
                        continue;
                    };
                    let frame_cfg = frame_cfg.clone();
                    let active = active.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = stream.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let chunk = &buf[..n];
                            let cfg = *frame_cfg.lock().unwrap();
                            if !snmp_enabled {
                                if chunk.windows(3).any(|s| s == [0x1B, 0x69, 0x53]) {
                                    let idle = dual_bay_status(
                                        0x6D,
                                        cfg.width,
                                        cfg.media_type,
                                        0x00,
                                        0x00,
                                        cfg.tube,
                                        cfg.ribbon,
                                        cfg.level,
                                    );
                                    let _ = stream.write_all(&idle).await;
                                    continue;
                                }
                                if chunk.iter().any(|&b| b == 0x1A || b == 0x0C) {
                                    let mut seq = Vec::with_capacity(96);
                                    seq.extend_from_slice(&dual_bay_status(
                                        0x6D,
                                        cfg.width,
                                        cfg.media_type,
                                        0x06,
                                        0x01,
                                        cfg.tube,
                                        cfg.ribbon,
                                        cfg.level,
                                    ));
                                    seq.extend_from_slice(&dual_bay_status(
                                        0x6D,
                                        cfg.width,
                                        cfg.media_type,
                                        0x01,
                                        0x01,
                                        cfg.tube,
                                        cfg.ribbon,
                                        cfg.level,
                                    ));
                                    seq.extend_from_slice(&dual_bay_status(
                                        0x6D,
                                        cfg.width,
                                        cfg.media_type,
                                        0x06,
                                        0x00,
                                        cfg.tube,
                                        cfg.ribbon,
                                        cfg.level,
                                    ));
                                    let _ = stream.write_all(&seq).await;
                                }
                                continue;
                            }
                            if !chunk.windows(3).any(|s| s == [0x1B, 0x69, 0x53]) {
                                let mut a = active.lock().unwrap();
                                a.0 = true;
                                a.1 = 0;
                            }
                        }
                    });
                }
            });
        }

        Self {
            tcp_port,
            snmp_port,
            frame_cfg,
            _shutdown: shutdown,
        }
    }
}

fn wifi_pt_dispatch(
    job_id: &str,
    device_key: &str,
    payload: &[u8],
    expected: Option<ExpectedBrotherMedia>,
) -> JobDispatch {
    JobDispatch {
        job_id: job_id.into(),
        device_key: device_key.into(),
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-E850TKW".into(),
        payload_url: format!("/p/{job_id}"),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: expected.map(ExpectedMedia::Brother),
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            invalidate_bytes: 200,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 150,
            status_timeout_ms: 1_500,
            write_timeout_ms: 2_000,
            print_timeout_ms: 4_000,
        }),
    }
}

#[tokio::test]
async fn wifi_direct_snmp_and_tcp_fallback_dual_bay_pvc_tube_parity() {
    let ready_tube = DualBayFrameState {
        width: 0,
        media_type: 0x00,
        tube: 1,
        ribbon: 1,
        level: 0,
    };
    let srv_snmp = MockDualBayWifiServer::start(true, ready_tube).await;
    let srv_tcp = MockDualBayWifiServer::start(false, ready_tube).await;

    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_wifi.add_ap(
        MockWifiAp::custom(
            11,
            "DIRECT-11111_PT-E850TKW",
            WifiSecurityKind::Wpa2Psk,
            Some("00000000"),
        )
        .with_loopback_endpoints(Some(srv_snmp.tcp_port), None, Some(srv_snmp.snmp_port)),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            12,
            "DIRECT-22222_PT-E850TKW",
            WifiSecurityKind::Wpa2Psk,
            Some("00000000"),
        )
        .with_loopback_endpoints(Some(srv_tcp.tcp_port), None, Some(srv_tcp.snmp_port)),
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
    assert!(scan.ok, "{scan:?}");
    let find_key = |needle: &str| {
        scan.devices
            .iter()
            .find(|d| {
                d.wifi_direct
                    .as_ref()
                    .is_some_and(|w| w.ssid.contains(needle))
            })
            .unwrap()
            .device_key
            .clone()
    };
    let snmp_key = find_key("11111_PT-E850TKW");
    let tcp_key = find_key("22222_PT-E850TKW");

    let pvc_payload = pvc_tube_page(true, 7, 0x1A);
    let expected_empty = ExpectedBrotherMedia {
        model_code: 0x6D,
        media_type: 0x00,
        media_width_code: 0,
        media_length_mm: 0,
        tape_color: 0x70,
        text_color: 0x08,
    };

    // 1. SNMP one-way PVC tube with empty tape bay & ready tube bay -> Completed.
    let res_snmp = mgr
        .execute_job(
            &wifi_pt_dispatch(
                "job-wd-pvc-snmp",
                &snmp_key,
                &pvc_payload,
                Some(expected_empty.clone()),
            ),
            &pvc_payload,
            None,
        )
        .await;
    assert_eq!(res_snmp.outcome, JobOutcome::Completed, "{res_snmp:?}");

    // 2. TCP two-way fallback PVC tube with empty tape bay & ready tube bay -> Completed.
    let res_tcp = mgr
        .execute_job(
            &wifi_pt_dispatch(
                "job-wd-pvc-tcp",
                &tcp_key,
                &pvc_payload,
                Some(expected_empty.clone()),
            ),
            &pvc_payload,
            None,
        )
        .await;
    assert_eq!(res_tcp.outcome, JobOutcome::Completed, "{res_tcp:?}");

    // 3. SNMP one-way normal tape job with empty tape bay -> still PreStartFailed ("未装标签带").
    let normal_payload = normal_tape_page(24);
    let res_normal = mgr
        .execute_job(
            &wifi_pt_dispatch("job-wd-normal-empty", &snmp_key, &normal_payload, None),
            &normal_payload,
            None,
        )
        .await;
    assert_eq!(res_normal.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_normal.message.as_deref(), Some("未装标签带"));

    // 4. SNMP one-way PVC tube with missing ribbon -> PreStartFailed ("未装套管碳带").
    *srv_snmp.frame_cfg.lock().unwrap() = DualBayFrameState {
        ribbon: 0,
        ..ready_tube
    };
    let res_no_ribbon = mgr
        .execute_job(
            &wifi_pt_dispatch(
                "job-wd-pvc-no-ribbon",
                &snmp_key,
                &pvc_payload,
                Some(expected_empty),
            ),
            &pvc_payload,
            None,
        )
        .await;
    assert_eq!(res_no_ribbon.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_no_ribbon.message.as_deref(), Some("未装套管碳带"));
}
