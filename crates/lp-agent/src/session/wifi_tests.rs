//! End-to-end Wi-Fi Direct session tests using [`MockWifiDirectBackend`] and in-process
//! loopback mock printers covering all 6 families, maintenance operations, mid-print disconnect,
//! error code mappings, single/dual NIC concurrency, and platform WebSocket session lifecycle.

#[path = "wifi_brother_tests.rs"]
mod brother_tests;
#[path = "wifi_test_mocks.rs"]
pub(crate) mod mocks;
#[path = "wifi_ops_tests.rs"]
mod ops_tests;
#[path = "wifi_r3b_recheck_tests.rs"]
mod r3b_recheck_tests;
#[path = "wifi_r3c_identity_sm_tests.rs"]
mod r3c_identity_sm_tests;
#[path = "wifi_r3c_identity_tests.rs"]
mod r3c_identity_tests;
#[path = "wifi_r4_identity_tests.rs"]
mod r4_identity_tests;
#[path = "wifi_security_tests.rs"]
mod security_tests;

#[path = "wifi_security_b5_tests.rs"]
mod security_b5_tests;
#[path = "wifi_security_matrix_tests.rs"]
mod security_matrix_tests;
#[path = "wifi_shutdown_drain_tests.rs"]
mod shutdown_drain_tests;
#[path = "wifi_wf2_state_tests.rs"]
mod wf2_state_tests;
#[path = "wifi_wf2_tests.rs"]
mod wf2_tests;
#[path = "wifi_wf2_ws_tests.rs"]
mod wf2_ws_tests;
#[path = "wifi_ws_tests.rs"]
mod ws_tests;

use self::mocks::{
    MockBrotherConfig, MockBrotherServer, MockEpsonObserved, MockEpsonServer, MockVc500wServer,
    build_wifi_manager, probe_req, scan_and_find_key, sha256_hex,
};
use crate::wifi::mock::{MockWifiAp, MockWifiDirectBackend, MockWifiEvent};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherQl2WifiDirectPlan, BrotherQlWifiDirectPlan,
    BrotherTdRjWifiDirectPlan, BrotherVc500wDispatchPlan, BrotherVc500wUsbPlan,
    BrotherWifiDirectPlan, ByteRange, EpsonCompletionMode, EpsonGroupPlan, EpsonWifiDirectPlan,
    ErrorCode, ExpectedBrotherMedia, ExpectedBrotherQl2Media, ExpectedBrotherQlMedia,
    ExpectedBrotherTdRjMedia, ExpectedBrotherVc500wMedia, ExpectedEpsonMedia, ExpectedMedia,
    JobDispatch, JobOutcome, RawStatusFormat, TransportKind, TransportPlan, WifiSecurityKind,
};
use std::collections::{BTreeMap, VecDeque};

#[tokio::test]
async fn wifi_probe_all_six_families_tcp_fallback_and_no_connect_guard() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);

    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-PT-0001".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_ql = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-QL-0002".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let bson_154 = vec![0x5A_u8; 154];
    let srv_ql2 = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x44,
        model_code: 0x35,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-QL2-0003".into(),
        ql2_bson_chip: Some(bson_154.clone()),
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_tdrj = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x35,
        model_code: 0x42,
        width_code: 102,
        media_type: 0x0B,
        serial: "SYNTH-TD-0004".into(),
        ql2_bson_chip: None,
        snmp_enabled: false,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_vc = MockVc500wServer::start("SYNTH-VC-0005", "2", false).await;
    let srv_epson = MockEpsonServer::start(MockEpsonObserved::default()).await;

    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "10001").with_loopback_endpoints(
            Some(srv_pt.tcp_port),
            None,
            Some(srv_pt.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::brother_ql810w(2, "20002").with_loopback_endpoints(
            Some(srv_ql.tcp_port),
            None,
            Some(srv_ql.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            3,
            "DIRECT-30003_QL-2150NWB",
            WifiSecurityKind::Wpa2Psk,
            Some("11130003"),
        )
        .with_loopback_endpoints(Some(srv_ql2.tcp_port), None, Some(srv_ql2.snmp_port)),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            4,
            "DIRECT-40004_TD-4550DNWB",
            WifiSecurityKind::Wpa2Psk,
            Some("45540004"),
        )
        .with_loopback_endpoints(Some(srv_tdrj.tcp_port), None, Some(srv_tdrj.snmp_port)),
    );
    mock_wifi.add_ap(
        MockWifiAp::brother_vc500w(5, "5555").with_loopback_endpoints(
            Some(srv_vc.tcp_port),
            None,
            None,
        ),
    );
    mock_wifi.add_ap(MockWifiAp::epson_lw_z5000(6, "AA").with_loopback_endpoints(
        Some(srv_epson.tcp_port),
        Some(srv_epson.udp_port),
        None,
    ));

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;

    let pt_key = scan_and_find_key(&mgr, "PT-P950NW").await;
    let ql_key = scan_and_find_key(&mgr, "QL-810W").await;
    let ql2_key = scan_and_find_key(&mgr, "QL-2150NWB").await;
    let tdrj_key = scan_and_find_key(&mgr, "TD-4550DNWB").await;
    let vc_key = scan_and_find_key(&mgr, "VC-500W").await;
    let epson_key = scan_and_find_key(&mgr, "LW-Z5000").await;

    let before_connects = mock_wifi.events().len();
    let skipped = mgr.probe(&probe_req(&pt_key, true)).await;
    assert!(!skipped.ok);
    assert_eq!(skipped.error_code, Some(ErrorCode::DeviceNotFound));
    assert!(
        !mock_wifi.events()[before_connects..]
            .iter()
            .any(|e| matches!(e, MockWifiEvent::ConnectAttempt { .. })),
        "no_connect probe must never trigger a Wi-Fi connect"
    );

    let res_pt = mgr.probe(&probe_req(&pt_key, false)).await;
    assert!(res_pt.ok, "{res_pt:?}");
    assert_eq!(res_pt.status_format, Some(RawStatusFormat::Brother32b));
    assert_eq!(res_pt.model_hint.as_deref(), Some("PT-P950NW"));
    assert_eq!(srv_pt.observed.lock().unwrap().snmp_serial_queries, 1);

    let res_pt_sticky = mgr.probe(&probe_req(&pt_key, true)).await;
    assert!(res_pt_sticky.ok, "{res_pt_sticky:?}");

    let res_ql = mgr.probe(&probe_req(&ql_key, false)).await;
    assert!(res_ql.ok, "{res_ql:?}");
    assert_eq!(res_ql.model_hint.as_deref(), Some("QL-810W"));

    let res_ql2 = mgr.probe(&probe_req(&ql2_key, false)).await;
    assert!(res_ql2.ok, "{res_ql2:?}");
    assert_eq!(res_ql2.model_hint.as_deref(), Some("QL-2150NWB"));
    let chip = BASE64
        .decode(res_ql2.raw_media_chip_b64.as_ref().expect("ql2 chip b64"))
        .unwrap();
    assert_eq!(chip.len(), 159);
    assert_eq!(&chip[..5], &[0x49, 0x4C, 0x00, 154, 0x00]);
    assert_eq!(&chip[5..], bson_154.as_slice());
    let listed = mgr.list_wifi_devices().await;
    let ql2_rep = listed.iter().find(|d| d.device_key == ql2_key).unwrap();
    assert_eq!(ql2_rep.serial.as_deref(), Some("SYNTH-QL2-0003"));

    let res_td = mgr.probe(&probe_req(&tdrj_key, false)).await;
    assert!(res_td.ok, "{res_td:?}");
    assert_eq!(res_td.model_hint.as_deref(), Some("TD-4550DNWB"));
    assert!(srv_tdrj.observed.lock().unwrap().tcp_connections >= 1);

    let res_vc = mgr.probe(&probe_req(&vc_key, false)).await;
    assert!(res_vc.ok, "{res_vc:?}");
    assert_eq!(
        res_vc.status_format,
        Some(RawStatusFormat::BrotherVc500wXml)
    );
    let vc_raw = BASE64
        .decode(res_vc.raw_status_b64.as_ref().unwrap())
        .unwrap();
    assert!(vc_raw.contains(&0x00));
    let listed_vc = mgr.list_wifi_devices().await;
    let vc_rep = listed_vc.iter().find(|d| d.device_key == vc_key).unwrap();
    assert_eq!(vc_rep.serial.as_deref(), Some("SYNTH-VC-0005"));

    let res_ep = mgr.probe(&probe_req(&epson_key, false)).await;
    assert!(res_ep.ok, "{res_ep:?}");
    assert_eq!(res_ep.status_format, Some(RawStatusFormat::EpsonBinary78b));
    assert_eq!(res_ep.model_hint.as_deref(), Some("LW-Z5000"));
}

#[tokio::test]
async fn wifi_print_all_six_families_with_snmp_patch_and_tcp_fallback() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);

    let srv_pt_snmp = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-PT-101".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_pt_tcp = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-PT-102".into(),
        ql2_bson_chip: None,
        snmp_enabled: false,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_ql = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-QL-103".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_ql2 = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x44,
        model_code: 0x35,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-QL2-104".into(),
        ql2_bson_chip: Some(vec![0x33_u8; 154]),
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_tdrj = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x35,
        model_code: 0x42,
        width_code: 102,
        media_type: 0x0B,
        serial: "SYNTH-TD-105".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_vc = MockVc500wServer::start("SYNTH-VC-106", "2", true).await;
    let mut ep_init = MockEpsonObserved::default();
    ep_init.group_pages = VecDeque::from([2, 1]);
    let srv_ep = MockEpsonServer::start(ep_init).await;

    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "11111").with_loopback_endpoints(
            Some(srv_pt_snmp.tcp_port),
            None,
            Some(srv_pt_snmp.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(2, "22222").with_loopback_endpoints(
            Some(srv_pt_tcp.tcp_port),
            None,
            Some(srv_pt_tcp.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::brother_ql810w(3, "33333").with_loopback_endpoints(
            Some(srv_ql.tcp_port),
            None,
            Some(srv_ql.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            4,
            "DIRECT-44444_QL-2150NWB",
            WifiSecurityKind::Wpa2Psk,
            Some("11144444"),
        )
        .with_loopback_endpoints(Some(srv_ql2.tcp_port), None, Some(srv_ql2.snmp_port)),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            5,
            "DIRECT-55555_TD-4550DNWB",
            WifiSecurityKind::Wpa2Psk,
            Some("45555555"),
        )
        .with_loopback_endpoints(Some(srv_tdrj.tcp_port), None, Some(srv_tdrj.snmp_port)),
    );
    mock_wifi.add_ap(
        MockWifiAp::brother_vc500w(6, "6666").with_loopback_endpoints(
            Some(srv_vc.tcp_port),
            None,
            None,
        ),
    );
    mock_wifi.add_ap(MockWifiAp::epson_lw_z5000(7, "BB").with_loopback_endpoints(
        Some(srv_ep.tcp_port),
        Some(srv_ep.udp_port),
        None,
    ));

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;

    let pt_snmp_key = scan_and_find_key(&mgr, "11111_PT-P950NW").await;
    let pt_tcp_key = scan_and_find_key(&mgr, "22222_PT-P950NW").await;
    let ql_key = scan_and_find_key(&mgr, "QL-810W").await;
    let ql2_key = scan_and_find_key(&mgr, "QL-2150NWB").await;
    let tdrj_key = scan_and_find_key(&mgr, "TD-4550DNWB").await;
    let vc_key = scan_and_find_key(&mgr, "VC-500W").await;
    let ep_key = scan_and_find_key(&mgr, "LW-Z5000").await;

    // 1. Brother PT over SNMP + TCP 9100.
    let pt_payload = b"\x1b@\x1bi!0PAGE1-DATA\x1a".to_vec();
    let pt_disp = JobDispatch {
        job_id: "job-wd-pt".into(),
        device_key: pt_snmp_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/p/pt".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&pt_payload),
        payload_bytes: pt_payload.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::Brother(ExpectedBrotherMedia {
            model_code: 0x70,
            media_type: 0x01,
            media_width_code: 24,
            media_length_mm: 0,
            tape_color: 0x01,
            text_color: 0x08,
        })),
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: pt_payload.len(),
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
            snmp_timeout_ms: 400,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };
    let r_pt = mgr.execute_job(&pt_disp, &pt_payload, None).await;
    assert_eq!(r_pt.outcome, JobOutcome::Completed, "{r_pt:?}");
    assert_eq!(r_pt.confirmed_pages, 1);

    // 2. Brother PT with silent SNMP -> falls back to two-way TCP 9100 3-frame completion.
    let pt_tcp_payload = b"PAGE1\x0cPAGE2\x1a".to_vec();
    let pt_tcp_disp = JobDispatch {
        job_id: "job-wd-pt-tcp".into(),
        device_key: pt_tcp_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/p/pt-tcp".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&pt_tcp_payload),
        payload_bytes: pt_tcp_payload.len(),
        total_pages: 2,
        expected_media: None,
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![
                ByteRange { offset: 0, len: 6 },
                ByteRange { offset: 6, len: 6 },
            ],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            invalidate_bytes: 0,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 120,
            status_timeout_ms: 1_500,
            write_timeout_ms: 2_000,
            print_timeout_ms: 3_000,
        }),
    };
    let r_pt_tcp = mgr.execute_job(&pt_tcp_disp, &pt_tcp_payload, None).await;
    assert_eq!(r_pt_tcp.outcome, JobOutcome::Completed, "{r_pt_tcp:?}");
    assert_eq!(r_pt_tcp.confirmed_pages, 2);

    // 3. Brother QL over SNMP: verify `ESC i ! 00` is patched to `ESC i ! 01` on the wire!
    let ql_payload = b"\x1b@\x1bi!\x00QL-RASTER-PAGE\x1a".to_vec();
    let ql_disp = JobDispatch {
        job_id: "job-wd-ql".into(),
        device_key: ql_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_ql".into(),
        model: "QL-810W".into(),
        payload_url: "/p/ql".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&ql_payload),
        payload_bytes: ql_payload.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::BrotherQl(ExpectedBrotherQlMedia {
            series_code: 0x34,
            model_code: 0x39,
            media_type: 0x0A,
            media_width_code: 62,
            media_length_code: 0,
            require_two_color_detected: false,
        })),
        transport_plan: TransportPlan::BrotherQlWifiDirect(BrotherQlWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: ql_payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 400,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };
    let r_ql = mgr.execute_job(&ql_disp, &ql_payload, None).await;
    assert_eq!(r_ql.outcome, JobOutcome::Completed, "{r_ql:?}");
    let ql_wire = srv_ql.observed.lock().unwrap().tcp_bytes.clone();
    assert!(
        ql_wire.windows(4).any(|w| w == [0x1B, 0x69, 0x21, 0x01]),
        "SNMP one-way QL print must patch ESC i ! 00 -> 01"
    );

    // 4. Brother QL2 over SNMP.
    let ql2_payload = b"\x1b@\x1bi!\x00QL2-RASTER\x1a".to_vec();
    let ql2_disp = JobDispatch {
        job_id: "job-wd-ql2".into(),
        device_key: ql2_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_ql2".into(),
        model: "QL-2150NWB".into(),
        payload_url: "/p/ql2".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&ql2_payload),
        payload_bytes: ql2_payload.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::BrotherQl2(ExpectedBrotherQl2Media {
            series_code: 0x44,
            model_code: 0x35,
            media_type: 0x0A,
            media_width_code: 62,
            media_length_code: 0,
            require_two_color: false,
            require_mode9: false,
            expected_color_mode_code: None,
        })),
        transport_plan: TransportPlan::BrotherQl2WifiDirect(BrotherQl2WifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: ql2_payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_240,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 400,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };
    let r_ql2 = mgr.execute_job(&ql2_disp, &ql2_payload, None).await;
    assert_eq!(r_ql2.outcome, JobOutcome::Completed, "{r_ql2:?}");
    let ql2_wire = srv_ql2.observed.lock().unwrap().tcp_bytes.clone();
    assert!(ql2_wire.windows(4).any(|w| w == [0x1B, 0x69, 0x21, 0x01]));

    // 5. Brother TD-RJ over SNMP including `job_trailer`.
    let tdrj_payload = b"TDRJ-PAGE\x1aTRAILER!".to_vec();
    let tdrj_disp = JobDispatch {
        job_id: "job-wd-tdrj".into(),
        device_key: tdrj_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_tdrj".into(),
        model: "TD-4550DNWB".into(),
        payload_url: "/p/tdrj".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&tdrj_payload),
        payload_bytes: tdrj_payload.len(),
        total_pages: 1,
        expected_media: Some(ExpectedMedia::BrotherTdRj(ExpectedBrotherTdRjMedia {
            series_code: 0x35,
            model_code: 0x42,
        })),
        transport_plan: TransportPlan::BrotherTdRjWifiDirect(BrotherTdRjWifiDirectPlan {
            pages: vec![ByteRange { offset: 0, len: 10 }],
            job_trailer: Some(ByteRange { offset: 10, len: 8 }),
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 400,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };
    let r_td = mgr.execute_job(&tdrj_disp, &tdrj_payload, None).await;
    assert_eq!(r_td.outcome, JobOutcome::Completed, "{r_td:?}");
    srv_tdrj.wait_tcp_closed(1).await;
    assert!(
        srv_tdrj
            .observed
            .lock()
            .unwrap()
            .tcp_bytes
            .ends_with(b"TRAILER!")
    );

    // 6. Brother VC-500W 2-copy short-lived TCP 9100 with 1st-ACK Busy retry.
    let rgb = vec![0x66_u8; 48];
    let mut vc_blob = rgb.clone();
    let mut dispatches = Vec::new();
    for idx in 0..2 {
        let cut = if idx == 0 { "half" } else { "full" };
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<print>\n<mode>vivid</mode>\n<datasize>{}</datasize>\n<cutmode>{cut}</cutmode>\n</print>",
            rgb.len()
        );
        let offset = vc_blob.len();
        vc_blob.extend_from_slice(xml.as_bytes());
        dispatches.push(BrotherVc500wDispatchPlan {
            xml_command: ByteRange {
                offset,
                len: xml.len(),
            },
            raw_rgb: ByteRange {
                offset: 0,
                len: rgb.len(),
            },
        });
    }
    let vc_disp = JobDispatch {
        job_id: "job-wd-vc".into(),
        device_key: vc_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_vc500w".into(),
        model: "VC-500W".into(),
        payload_url: "/p/vc".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&vc_blob),
        payload_bytes: vc_blob.len(),
        total_pages: 2,
        expected_media: Some(ExpectedMedia::BrotherVc500w(ExpectedBrotherVc500wMedia {
            cassette_type: "2".into(),
        })),
        transport_plan: TransportPlan::BrotherVc500wWifiDirect(BrotherVc500wUsbPlan {
            dispatches,
            chunk_size: 24,
            read_ack_timeout_ms: 1_500,
            data_ack_timeout_ms: 1_500,
            write_timeout_ms: 1_500,
            completion_timeout_ms: 3_000,
            busy_send_retries: 2,
        }),
    };
    let r_vc = mgr.execute_job(&vc_disp, &vc_blob, None).await;
    assert_eq!(r_vc.outcome, JobOutcome::Completed, "{r_vc:?}");
    assert_eq!(r_vc.confirmed_pages, 2);
    {
        let obs = srv_vc.observed.lock().unwrap();
        assert_eq!(obs.dispatches_accepted, 2);
        assert_eq!(obs.busy_retries_triggered, 1);
        assert_eq!(obs.rgb_bytes_received, 96);
        assert!(obs.tcp_connections >= 6);
    }

    // 7. Epson LW-Z5000 multi-group print: verifies TCP closed strictly before CMD 3 release!
    let ep_payload = b"EPSON-GROUP1-EPSON-G2".to_vec();
    let ep_disp = JobDispatch {
        job_id: "job-wd-epson".into(),
        device_key: ep_key,
        transport: TransportKind::WifiDirect,
        adapter: "epson_labelworks".into(),
        model: "LW-Z5000".into(),
        payload_url: "/p/epson".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&ep_payload),
        payload_bytes: ep_payload.len(),
        total_pages: 3,
        expected_media: Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
            media_width_code: 5,
            media_type: 0,
            raw_fields: BTreeMap::new(),
        })),
        transport_plan: TransportPlan::EpsonWifiDirect(EpsonWifiDirectPlan {
            groups: vec![
                EpsonGroupPlan {
                    offset: 0,
                    len: 13,
                    expected_pages: 2,
                },
                EpsonGroupPlan {
                    offset: 13,
                    len: 8,
                    expected_pages: 1,
                },
            ],
            tcp_port: 9100,
            udp_port: 9100,
            chunk_size: 8_192,
            status_length: 78,
            use_ownership_lock: true,
            completion_mode: EpsonCompletionMode::PageCounter,
            connect_timeout_ms: 2_000,
            udp_timeout_ms: 1_500,
            port_ready_timeout_ms: 2_000,
            completion_timeout_ms: 5_000,
        }),
    };
    let r_ep = mgr.execute_job(&ep_disp, &ep_payload, None).await;
    assert_eq!(r_ep.outcome, JobOutcome::Completed, "{r_ep:?}");
    assert_eq!(r_ep.confirmed_pages, 3);
    assert!(
        !srv_ep.observed.lock().unwrap().tcp_was_open_at_release,
        "TCP 9100 must be closed strictly before TPRT CMD 3 release"
    );
}
