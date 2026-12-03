//! Maintenance, fault-injection, error-code mapping, and single/dual-NIC concurrency tests for
//! Wi-Fi Direct (`session::wifi_tests::ops_tests`).

use super::mocks::{
    MockBrotherConfig, MockBrotherServer, MockEpsonObserved, MockEpsonServer,
    assert_primary_uplink_untouched, build_wifi_manager, probe_req, scan_and_find_key, sha256_hex,
};
use crate::wifi::{
    WifiError,
    epson_tprt::{CMD_CONFIRM_OWNERSHIP, CMD_PORT_RESET, CMD_PORT_STATUS},
    mock::{MockWifiAp, MockWifiDirectBackend},
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, DeviceCancelRequest, DeviceSettingsOp,
    DeviceSettingsRequest, DeviceTapeFeedRequest, EpsonCompletionMode, EpsonGroupPlan,
    EpsonWifiDirectPlan, ErrorCode, JobDispatch, JobOutcome, SecretPassphrase, SettingChange,
    TransportKind, TransportPlan, WifiCredentialState, WifiDirectHostStatus, WifiDisconnectRequest,
    WifiScanRequest, WifiSecurityKind, WifiSetCredentialRequest,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Barrier, Notify};

#[tokio::test]
async fn wifi_maintenance_ops_epson_feed_settings_and_ql2_cancel() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let srv_ep = MockEpsonServer::start(MockEpsonObserved::default()).await;
    let srv_ql2 = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x44,
        model_code: 0x35,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-QL2-201".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    mock_wifi.add_ap(
        MockWifiAp::epson_lw_z5000(1, "MAINT").with_loopback_endpoints(
            Some(srv_ep.tcp_port),
            Some(srv_ep.udp_port),
            None,
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            2,
            "DIRECT-20100_QL-2150NWB",
            WifiSecurityKind::Wpa2Psk,
            Some("11120100"),
        )
        .with_loopback_endpoints(Some(srv_ql2.tcp_port), None, Some(srv_ql2.snmp_port)),
    );

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;
    let ep_key = scan_and_find_key(&mgr, "LW-Z5000").await;
    let ql2_key = scan_and_find_key(&mgr, "QL-2150NWB").await;

    // 1. Epson tape feed + cut succeeds on standard tape (`media_type == 0`).
    let feed_ok = mgr
        .tape_feed(&DeviceTapeFeedRequest {
            device_key: ep_key.clone(),
            transport: TransportKind::WifiDirect,
            model: "LW-Z5000".into(),
            cut: true,
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
        })
        .await;
    assert!(feed_ok.ok, "{feed_ok:?}");
    assert!(!srv_ep.observed.lock().unwrap().tcp_was_open_at_release);

    // 2. Epson feed + cut MUST be rejected on ribbon (`media_type == 146`).
    srv_ep.observed.lock().unwrap().media_type = 146;
    let feed_blocked = mgr
        .tape_feed(&DeviceTapeFeedRequest {
            device_key: ep_key.clone(),
            transport: TransportKind::WifiDirect,
            model: "LW-Z5000".into(),
            cut: true,
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
        })
        .await;
    assert!(!feed_blocked.ok);
    assert_eq!(
        feed_blocked.error_code,
        Some(ErrorCode::UnsupportedOperation)
    );
    srv_ep.observed.lock().unwrap().media_type = 0;

    // 3. Epson device settings Read & Write (must NEVER send 0x101/0x100 reset or CMD 4).
    srv_ep.observed.lock().unwrap().observed_udp_cmds.clear();
    let read_res = mgr
        .device_settings(&DeviceSettingsRequest {
            device_key: ep_key.clone(),
            transport: TransportKind::WifiDirect,
            model: "LW-Z5000".into(),
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
            op: DeviceSettingsOp::Read {
                items: vec![0x1011, 0x1009],
            },
        })
        .await;
    assert!(read_res.ok, "{read_res:?}");
    assert_eq!(read_res.values.len(), 2);
    assert_eq!(read_res.values[0].value, 3);

    let write_res = mgr
        .device_settings(&DeviceSettingsRequest {
            device_key: ep_key.clone(),
            transport: TransportKind::WifiDirect,
            model: "LW-Z5000".into(),
            status_length: 78,
            use_ownership_lock: true,
            ep0_recipient: None,
            op: DeviceSettingsOp::Write {
                changes: vec![SettingChange {
                    item_id: 0x1011,
                    value: 5,
                }],
            },
        })
        .await;
    assert!(write_res.ok, "{write_res:?}");
    assert_eq!(write_res.writes.len(), 1);
    assert_eq!(write_res.writes[0].value, 5);
    assert_eq!(
        srv_ep.observed.lock().unwrap().settings.get(&0x1011),
        Some(&5)
    );
    let cmds = srv_ep.observed.lock().unwrap().observed_udp_cmds.clone();
    assert!(!cmds.contains(&CMD_PORT_RESET));
    assert!(!cmds.contains(&CMD_PORT_STATUS));
    assert!(!cmds.contains(&CMD_CONFIRM_OWNERSHIP));
    assert!(!srv_ep.observed.lock().unwrap().tcp_was_open_at_release);

    // 4. Brother QL2 cancel sends `661 * 0x00 + 1B 69 18`.
    let cancel_notified = srv_ql2.cancel_received.notified();
    let cancel_res = mgr
        .cancel_device(&DeviceCancelRequest {
            device_key: ql2_key,
            transport: TransportKind::WifiDirect,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-2150NWB".into()),
            timeout_ms: Some(1_500),
        })
        .await;
    assert!(cancel_res.ok, "{cancel_res:?}");
    tokio::time::timeout(Duration::from_secs(2), cancel_notified)
        .await
        .expect("mock QL2 server should receive cancel bytes");
    let wire = srv_ql2.observed.lock().unwrap().tcp_bytes.clone();
    assert_eq!(wire.len(), 664);
    assert!(wire[..661].iter().all(|&b| b == 0x00));
    assert_eq!(&wire[661..], &[0x1B, 0x69, 0x18]);
}

#[tokio::test]
async fn wifi_mid_print_drop_returns_uncertain_and_restores_nic() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-DROP-1".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: Some(8),
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let mut ep_drop = MockEpsonObserved::default();
    ep_drop.drop_tcp_mid_print = true;
    let srv_ep = MockEpsonServer::start(ep_drop).await;

    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "77777").with_loopback_endpoints(
            Some(srv_pt.tcp_port),
            None,
            Some(srv_pt.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::epson_lw_z5000(2, "DROP").with_loopback_endpoints(
            Some(srv_ep.tcp_port),
            Some(srv_ep.udp_port),
            None,
        ),
    );

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;
    let pt_key = scan_and_find_key(&mgr, "PT-P950NW").await;
    let ep_key = scan_and_find_key(&mgr, "LW-Z5000").await;

    let payload = vec![0x42_u8; 64];
    let pt_disp = JobDispatch {
        job_id: "job-drop-pt".into(),
        device_key: pt_key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/p/drop-pt".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 16,
            invalidate_bytes: 0,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 1_500,
            snmp_timeout_ms: 150,
            status_timeout_ms: 1_000,
            write_timeout_ms: 1_000,
            print_timeout_ms: 1_500,
        }),
    };
    let r_pt = mgr.execute_job(&pt_disp, &payload, None).await;
    assert_eq!(r_pt.outcome, JobOutcome::Uncertain, "{r_pt:?}");
    assert!(
        mock_wifi.all_nics_clean(),
        "NIC must be restored after broken link"
    );
    assert!(
        mgr.recent_job_outcomes()
            .iter()
            .any(|o| o.job_id == "job-drop-pt" && o.outcome == JobOutcome::Uncertain)
    );

    let ep_disp = JobDispatch {
        job_id: "job-drop-ep".into(),
        device_key: ep_key,
        transport: TransportKind::WifiDirect,
        adapter: "epson_labelworks".into(),
        model: "LW-Z5000".into(),
        payload_url: "/p/drop-ep".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::EpsonWifiDirect(EpsonWifiDirectPlan {
            groups: vec![EpsonGroupPlan {
                offset: 0,
                len: payload.len(),
                expected_pages: 1,
            }],
            tcp_port: 9100,
            udp_port: 9100,
            chunk_size: 32,
            status_length: 78,
            use_ownership_lock: true,
            completion_mode: EpsonCompletionMode::PageCounter,
            connect_timeout_ms: 1_500,
            udp_timeout_ms: 150,
            port_ready_timeout_ms: 1_000,
            completion_timeout_ms: 1_000,
        }),
    };
    let r_ep = mgr.execute_job(&ep_disp, &payload, None).await;
    assert_eq!(r_ep.outcome, JobOutcome::Uncertain, "{r_ep:?}");
    assert!(mock_wifi.all_nics_clean());
}

#[tokio::test]
async fn wifi_error_code_mappings_auth_conflict_no_nic_and_location_denied() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-ERR-1".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "88888")
            .with_passphrase("correct-unit-pw")
            .with_loopback_endpoints(Some(srv_pt.tcp_port), None, Some(srv_pt.snmp_port)),
    );
    let mgr = build_wifi_manager(mock_wifi.clone(), hint.clone());
    mgr.refresh_capabilities().await;
    let key = scan_and_find_key(&mgr, "88888_PT-P950NW").await;

    let bad = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: key.clone(),
            ssid: "DIRECT-88888_PT-P950NW".into(),
            password: SecretPassphrase::new("wrong-pass-01"),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(!bad.ok);
    assert_eq!(bad.error_code, Some(ErrorCode::WifiAuthFailed));
    assert_eq!(bad.credential_state, Some(WifiCredentialState::AuthFailed));
    assert!(
        mgr.wifi_pool().secrets().get(&key).unwrap().is_none(),
        "wrong passphrase must not be persisted"
    );

    let mut conflict_ap = MockWifiAp::brother_vc500w(2, "9999");
    conflict_ap.assigned_local_ip = hint.platform_local_ip.unwrap();
    mock_wifi.add_ap(conflict_ap);
    let conflict_key = scan_and_find_key(&mgr, "VC-500W").await;
    let conflict_probe = mgr.probe(&probe_req(&conflict_key, false)).await;
    assert!(!conflict_probe.ok);
    assert_eq!(
        conflict_probe.error_code,
        Some(ErrorCode::WifiSubnetConflict)
    );

    mock_wifi.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "location denied".into(),
    )));
    let scan_denied = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(!scan_denied.ok);
    assert_eq!(
        scan_denied.error_code,
        Some(ErrorCode::WifiPermissionDenied)
    );
    assert_eq!(
        scan_denied.host_status,
        Some(WifiDirectHostStatus::LocationPermissionDenied)
    );

    let direct_ok = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: key.clone(),
            ssid: "DIRECT-88888_PT-P950NW".into(),
            password: SecretPassphrase::new("correct-unit-pw"),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(direct_ok.ok, "{direct_ok:?}");
    assert_eq!(direct_ok.verified_model.as_deref(), Some("PT-P950NW"));
    assert_eq!(direct_ok.verified_serial.as_deref(), Some("SYNTH-ERR-1"));
    assert!(
        mgr.wifi_disconnect(&WifiDisconnectRequest {
            device_key: key,
            adapter_id: None,
            ssid: "DIRECT-88888_PT-P950NW".into(),
        })
        .await
        .ok
    );

    let (single_wifi, single_hint) = MockWifiDirectBackend::with_single_wifi_uplink_only();
    single_wifi.add_ap(MockWifiAp::brother_vc500w(3, "1212"));
    let single_mgr = build_wifi_manager(single_wifi.clone(), single_hint);
    let (caps, _) = single_mgr.refresh_capabilities().await;
    assert_eq!(
        caps.wifi_direct_status,
        Some(WifiDirectHostStatus::WirelessUplinkDisabled)
    );
    assert!(caps.transport(TransportKind::WifiDirect).is_none());
    let no_nic_res = single_mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: "020000020003".into(),
            ssid: "Brother VC-500W 1212".into(),
            password: SecretPassphrase::new(""),
            adapter: Some("brother_vc500w".into()),
            model: Some("VC-500W".into()),
            verify: true,
        })
        .await;
    assert!(!no_nic_res.ok);
    assert_eq!(no_nic_res.error_code, Some(ErrorCode::WifiNoDedicatedNic));
    assert_primary_uplink_untouched(&single_wifi);
}

#[tokio::test]
async fn wifi_single_nic_serializes_and_dual_nic_runs_concurrently() {
    let (mock1, hint1) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let gate = Arc::new(Notify::new());
    let srv_a = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-C1".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: Some(gate.clone()),
        parallel_barrier: None,
    })
    .await;
    let srv_b = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-C2".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    mock1.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "10101").with_loopback_endpoints(
            Some(srv_a.tcp_port),
            None,
            Some(srv_a.snmp_port),
        ),
    );
    mock1.add_ap(
        MockWifiAp::brother_pt_p950nw(2, "20202").with_loopback_endpoints(
            Some(srv_b.tcp_port),
            None,
            Some(srv_b.snmp_port),
        ),
    );
    let mgr1 = build_wifi_manager(mock1, hint1);
    let (caps1, _) = mgr1.refresh_capabilities().await;
    assert_eq!(
        caps1
            .transport(TransportKind::WifiDirect)
            .and_then(|t| t.max_concurrent),
        Some(1)
    );
    let key_a = scan_and_find_key(&mgr1, "10101_PT-P950NW").await;
    let key_b = scan_and_find_key(&mgr1, "20202_PT-P950NW").await;

    let payload = b"SLOW-PAGE\x1a".to_vec();
    let make_disp = |id: &str, key: String| JobDispatch {
        job_id: id.into(),
        device_key: key,
        transport: TransportKind::WifiDirect,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "/p".into(),
        payload_ticket: "t".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 1,
        expected_media: None,
        transport_plan: TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
            pages: vec![ByteRange {
                offset: 0,
                len: payload.len(),
            }],
            tcp_port: 9100,
            prefer_snmp: true,
            chunk_size: 10_000,
            invalidate_bytes: 0,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            connect_timeout_ms: 2_000,
            snmp_timeout_ms: 300,
            status_timeout_ms: 2_000,
            write_timeout_ms: 2_000,
            print_timeout_ms: 5_000,
        }),
    };

    let mgr1_bg = mgr1.clone();
    let disp_a = make_disp("job-1nic-a", key_a);
    let p_a = payload.clone();
    let task_a = tokio::spawn(async move { mgr1_bg.execute_job(&disp_a, &p_a, None).await });

    tokio::time::timeout(Duration::from_secs(3), srv_a.writing_started.notified())
        .await
        .expect("job A started writing");

    let res_b = mgr1
        .execute_job(&make_disp("job-1nic-b", key_b), &payload, None)
        .await;
    assert_eq!(res_b.outcome, JobOutcome::PreStartFailed);
    assert_eq!(res_b.error_code, Some(ErrorCode::AgentBusy));

    gate.notify_one();
    let res_a = task_a.await.unwrap();
    assert_eq!(res_a.outcome, JobOutcome::Completed, "{res_a:?}");

    let (mock2, hint2) = MockWifiDirectBackend::with_wired_uplink_and_secondary(2);
    let barrier = Arc::new(Barrier::new(2));
    let srv_p1 = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-D1".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: Some(barrier.clone()),
    })
    .await;
    let srv_p2 = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-D2".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: Some(barrier),
    })
    .await;
    mock2.add_ap(
        MockWifiAp::brother_pt_p950nw(1, "30303").with_loopback_endpoints(
            Some(srv_p1.tcp_port),
            None,
            Some(srv_p1.snmp_port),
        ),
    );
    mock2.add_ap(
        MockWifiAp::brother_pt_p950nw(2, "40404").with_loopback_endpoints(
            Some(srv_p2.tcp_port),
            None,
            Some(srv_p2.snmp_port),
        ),
    );
    let mgr2 = build_wifi_manager(mock2.clone(), hint2);
    let (caps2, _) = mgr2.refresh_capabilities().await;
    assert_eq!(
        caps2
            .transport(TransportKind::WifiDirect)
            .and_then(|t| t.max_concurrent),
        Some(2)
    );
    let k1 = scan_and_find_key(&mgr2, "30303_PT-P950NW").await;
    let k2 = scan_and_find_key(&mgr2, "40404_PT-P950NW").await;

    let d1 = make_disp("job-2nic-1", k1);
    let d2 = make_disp("job-2nic-2", k2);
    let (r1, r2) = tokio::join!(
        mgr2.execute_job(&d1, &payload, None),
        mgr2.execute_job(&d2, &payload, None),
    );
    assert_eq!(r1.outcome, JobOutcome::Completed, "{r1:?}");
    assert_eq!(r2.outcome, JobOutcome::Completed, "{r2:?}");
    assert_primary_uplink_untouched(&mock2);
}
