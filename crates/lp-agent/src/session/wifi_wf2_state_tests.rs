//! Regression tests for WF2 Wi-Fi Direct discovery, host status, and catalog/uplink state fixes
//! (W-13, W-14, W-17).

use super::mocks::{
    MockBrotherConfig, MockBrotherServer, build_wifi_manager, fast_wifi_config, scan_and_find_key,
};
use crate::{
    catalog::CatalogStore,
    session::{DeviceManager, SessionConfig},
    state::WriteJournal,
    usb::mock::MockUsbBackend,
    wifi::{
        WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::WifiConnectionPool,
        secrets::WifiSecretStore,
    },
};
use lp_agent_proto::{
    SecretPassphrase, WifiDirectHostStatus, WifiDisconnectRequest, WifiScanRequest,
    WifiSecurityKind, WifiSetCredentialRequest,
};
use std::sync::Arc;

/// W-13: Online status must reflect scan visibility or active connection (NOT `registered`),
/// debounce offline transitions over 2 consecutive missed scans, preserve prior online state when
/// location permission blocks scanning, and reverse-lookup unrecognized scan APs against
/// registered custom-SSID / BSSID devices.
#[tokio::test]
async fn w13_registered_online_debounce_location_denied_and_custom_ssid_reverse_lookup() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let srv = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-W13-01".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    let ap_a = MockWifiAp::brother_pt_p950nw(1, "13001")
        .with_passphrase("synth-w13-pass-a")
        .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port));
    let ap_b = MockWifiAp::brother_pt_p950nw(2, "13002")
        .with_passphrase("synth-w13-pass-b")
        .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port));
    let mut ap_custom = MockWifiAp::custom(
        3,
        "StudioCustomPrinterAP",
        WifiSecurityKind::Wpa2Psk,
        Some("synth-w13-pass-c"),
    )
    .with_loopback_endpoints(Some(srv.tcp_port), None, Some(srv.snmp_port));
    ap_custom.signal_percent = Some(72);

    mock_wifi.add_ap(ap_a.clone());
    mock_wifi.add_ap(ap_b.clone());
    mock_wifi.add_ap(ap_custom.clone());

    let mgr = build_wifi_manager(mock_wifi.clone(), hint.clone());
    let key_a = scan_and_find_key(&mgr, "DIRECT-13001_PT-P950NW").await;
    let key_b = scan_and_find_key(&mgr, "DIRECT-13002_PT-P950NW").await;
    let key_custom = "020000020003".to_owned();

    // Register A, B, and custom-SSID device D, then disconnect so none is actively connected.
    for (key, ssid, pw, adapter, model) in [
        (
            key_a.as_str(),
            ap_a.ssid.as_str(),
            "synth-w13-pass-a",
            None,
            None,
        ),
        (
            key_b.as_str(),
            ap_b.ssid.as_str(),
            "synth-w13-pass-b",
            None,
            None,
        ),
        (
            key_custom.as_str(),
            ap_custom.ssid.as_str(),
            "synth-w13-pass-c",
            Some("brother_raster"),
            Some("PT-P950NW"),
        ),
    ] {
        let res = mgr
            .wifi_set_credential(&WifiSetCredentialRequest {
                device_key: key.to_owned(),
                ssid: ssid.to_owned(),
                password: SecretPassphrase::new(pw),
                adapter: adapter.map(str::to_owned),
                model: model.map(str::to_owned),
                verify: true,
            })
            .await;
        assert!(res.ok, "register {key} failed: {res:?}");
    }
    assert!(
        mgr.wifi_disconnect(&WifiDisconnectRequest {
            device_key: key_custom.clone(),
            adapter_id: None,
            ssid: ap_custom.ssid.clone(),
        })
        .await
        .ok
    );

    // 1. Scan with include_unrecognized=true: custom-SSID device D must reverse-match, update
    //    visibility + signal_percent, and NOT appear in `unrecognized_ssids`.
    let scan_ok = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: true,
        })
        .await;
    assert!(scan_ok.ok);
    assert!(
        scan_ok
            .unrecognized_ssids
            .iter()
            .all(|u| u.ssid != "StudioCustomPrinterAP"),
        "registered custom SSID must not be reported as unrecognized: {:?}",
        scan_ok.unrecognized_ssids
    );
    let dev_custom = scan_ok
        .devices
        .iter()
        .find(|d| d.device_key == key_custom)
        .expect("custom device must be in scan devices");
    assert!(dev_custom.online);
    assert_eq!(
        dev_custom
            .wifi_direct
            .as_ref()
            .and_then(|w| w.signal_percent),
        Some(72)
    );

    // 2. Rename custom SSID keeping the same BSSID + stronger signal -> BSSID reverse match updates
    //    signal_percent and ssid, and still excludes it from `unrecognized_ssids`.
    mock_wifi.remove_ap("StudioCustomPrinterAP");
    let mut ap_custom_renamed = ap_custom.clone();
    ap_custom_renamed.ssid = "StudioRenamedAP".into();
    ap_custom_renamed.signal_percent = Some(91);
    mock_wifi.add_ap(ap_custom_renamed);

    let scan_renamed = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: true,
        })
        .await;
    assert!(scan_renamed.ok);
    assert!(
        scan_renamed
            .unrecognized_ssids
            .iter()
            .all(|u| u.ssid != "StudioRenamedAP"),
        "BSSID-matched custom device must not appear in unrecognized_ssids"
    );
    let dev_custom_renamed = scan_renamed
        .devices
        .iter()
        .find(|d| d.device_key == key_custom)
        .expect("custom device must still be tracked");
    assert!(dev_custom_renamed.online);
    assert_eq!(
        dev_custom_renamed
            .wifi_direct
            .as_ref()
            .map(|w| w.ssid.as_str()),
        Some("StudioRenamedAP")
    );
    assert_eq!(
        dev_custom_renamed
            .wifi_direct
            .as_ref()
            .and_then(|w| w.signal_percent),
        Some(91)
    );

    // 3. Power off B and custom device D:
    //    - 1st missed scan: debounce threshold is 2 -> still online.
    //    - 2nd missed scan: registered devices transition to `online = false` (still tracked!).
    mock_wifi.remove_ap(&ap_b.ssid);
    mock_wifi.remove_ap("StudioRenamedAP");

    let miss1 = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(miss1.ok);
    assert!(
        miss1
            .devices
            .iter()
            .find(|d| d.device_key == key_b)
            .unwrap()
            .online,
        "1st missed scan should be debounced (still online)"
    );
    assert!(
        miss1
            .devices
            .iter()
            .find(|d| d.device_key == key_custom)
            .unwrap()
            .online,
        "1st missed scan for custom device should be debounced"
    );

    let miss2 = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(miss2.ok);
    let b_after = miss2
        .devices
        .iter()
        .find(|d| d.device_key == key_b)
        .expect("registered device B must remain tracked when offline");
    assert!(
        !b_after.online,
        "registered device B must go offline after 2 consecutive missed scans"
    );
    let custom_after = miss2
        .devices
        .iter()
        .find(|d| d.device_key == key_custom)
        .expect("registered custom device must remain tracked when offline");
    assert!(
        !custom_after.online,
        "registered custom device must go offline after 2 consecutive missed scans"
    );
    assert!(
        miss2
            .devices
            .iter()
            .find(|d| d.device_key == key_a)
            .unwrap()
            .online,
        "device A is still visible in scan and must remain online"
    );

    // 4. Location permission denied: scan fails with LocationPermissionDenied -> MUST preserve
    //    previous state (A stays online, B stays offline).
    mock_wifi.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "location disabled".into(),
    )));
    let loc_denied = mgr
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(!loc_denied.ok);
    assert_eq!(
        loc_denied.host_status,
        Some(WifiDirectHostStatus::LocationPermissionDenied)
    );
    assert!(
        loc_denied
            .devices
            .iter()
            .find(|d| d.device_key == key_a)
            .unwrap()
            .online,
        "device A must stay online when location permission blocks scanning"
    );
    assert!(
        !loc_denied
            .devices
            .iter()
            .find(|d| d.device_key == key_b)
            .unwrap()
            .online,
        "previously offline device B must preserve offline state under location denial"
    );

    // 5. Startup under location permission denial: hydrated registered device has never been
    //    observed offline by a scan, so location denial must NOT mark it offline.
    let (mock_loc, hint_loc) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_loc.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "location disabled from startup".into(),
    )));
    let secrets_loc = Arc::new(WifiSecretStore::in_memory());
    secrets_loc
        .set(
            "020000020009",
            "DIRECT-13009_PT-P950NW",
            SecretPassphrase::new("synth-w13-pass-loc"),
        )
        .unwrap();
    let pool_loc = WifiConnectionPool::new(
        Arc::new(mock_loc),
        secrets_loc,
        fast_wifi_config(),
        hint_loc,
    );
    let mgr_loc = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_pool(pool_loc, true);
    let startup_loc_scan = mgr_loc
        .wifi_scan(&WifiScanRequest {
            include_unrecognized: false,
        })
        .await;
    assert!(!startup_loc_scan.ok);
    assert_eq!(
        startup_loc_scan.host_status,
        Some(WifiDirectHostStatus::LocationPermissionDenied)
    );
    let dev_loc = startup_loc_scan
        .devices
        .iter()
        .find(|d| d.device_key == "020000020009")
        .expect("hydrated registered device should appear");
    assert!(
        dev_loc.online,
        "registered device must remain usable/online when location permission blocks scan from startup"
    );
}

/// W-14: All 7 `WifiDirectHostStatus` variants must be accurately mapped into the cached
/// assessment and reported across cold startup, `refresh_capabilities()`, and `wifi_scan()`,
/// never silently falling back to `None` or a stale `Ready`.
#[tokio::test]
async fn w14_all_seven_host_statuses_reported_on_startup_refresh_and_scan() {
    use crate::wifi::mock::MockWifiNic;
    use lp_agent_proto::TransportKind;
    use std::net::Ipv4Addr;

    // 1. Ready
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let mgr = build_wifi_manager(mock, hint);
        let (caps, _) = mgr.refresh_capabilities().await;
        assert_eq!(caps.wifi_direct_status, Some(WifiDirectHostStatus::Ready));
        assert_eq!(
            caps.transport(TransportKind::WifiDirect)
                .and_then(|t| t.max_concurrent),
            Some(1)
        );
        let scan = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(scan.ok);
        assert_eq!(scan.host_status, Some(WifiDirectHostStatus::Ready));
    }

    // 2. NoDedicatedNic (wired uplink with zero Wi-Fi NICs)
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(0);
        let mgr = build_wifi_manager(mock, hint);
        let (caps, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps.wifi_direct_status,
            Some(WifiDirectHostStatus::NoDedicatedNic)
        );
        assert!(caps.transport(TransportKind::WifiDirect).is_none());
        let scan = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(!scan.ok);
        assert_eq!(scan.host_status, Some(WifiDirectHostStatus::NoDedicatedNic));
    }

    // 2b. WirelessUplinkDisabled (pure WLAN with 1 or 2 Wi-Fi NICs) & UplinkUnknown (fail closed)
    {
        for (mock, hint, expected) in [
            (
                MockWifiDirectBackend::with_single_wifi_uplink_only().0,
                MockWifiDirectBackend::with_single_wifi_uplink_only().1,
                WifiDirectHostStatus::WirelessUplinkDisabled,
            ),
            (
                MockWifiDirectBackend::with_wifi_uplink_and_secondary(1).0,
                MockWifiDirectBackend::with_wifi_uplink_and_secondary(1).1,
                WifiDirectHostStatus::WirelessUplinkDisabled,
            ),
            (
                MockWifiDirectBackend::with_unknown_uplink_and_secondary(1).0,
                MockWifiDirectBackend::with_unknown_uplink_and_secondary(1).1,
                WifiDirectHostStatus::UplinkUnknown,
            ),
        ] {
            let mgr = build_wifi_manager(mock, hint);
            let (caps, _) = mgr.refresh_capabilities().await;
            assert_eq!(caps.wifi_direct_status, Some(expected));
            assert!(caps.transport(TransportKind::WifiDirect).is_none());
            let scan = mgr
                .wifi_scan(&WifiScanRequest {
                    include_unrecognized: false,
                })
                .await;
            assert!(!scan.ok);
            assert_eq!(scan.host_status, Some(expected));
        }
    }

    // 3. UserWifiBusy
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(0);
        mock.add_nic(MockWifiNic::user_occupied_secondary(
            0,
            Some("UserHomeWifi"),
            Ipv4Addr::new(198, 51, 100, 50),
        ));
        let mgr = build_wifi_manager(mock, hint);
        let (caps, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps.wifi_direct_status,
            Some(WifiDirectHostStatus::UserWifiBusy)
        );
        assert!(caps.transport(TransportKind::WifiDirect).is_none());
        let scan = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(!scan.ok);
        assert_eq!(scan.host_status, Some(WifiDirectHostStatus::UserWifiBusy));
    }

    // 4. LocationPermissionDenied (on scan AND on cold-start list_interfaces)
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        mock.set_scan_error(Some(WifiError::LocationPermissionDenied(
            "location off".into(),
        )));
        let mgr = build_wifi_manager(mock, hint);
        let scan = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(!scan.ok);
        assert_eq!(
            scan.host_status,
            Some(WifiDirectHostStatus::LocationPermissionDenied)
        );
        let (caps, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps.wifi_direct_status,
            Some(WifiDirectHostStatus::LocationPermissionDenied)
        );
        // Direct connect remains usable under LocationPermissionDenied.
        assert_eq!(
            caps.transport(TransportKind::WifiDirect)
                .and_then(|t| t.max_concurrent),
            Some(1)
        );
    }

    // 5. PermissionDenied: cold startup list error, transition Ready -> list error, AND scan error
    //    (with subsequent recovery back to Ready once permission is granted).
    {
        let (mock_cold, hint_cold) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        mock_cold.set_list_error(Some(WifiError::PermissionDenied("polkit denied".into())));
        let mgr_cold = build_wifi_manager(mock_cold, hint_cold);
        let (caps_cold, _) = mgr_cold.refresh_capabilities().await;
        assert_eq!(
            caps_cold.wifi_direct_status,
            Some(WifiDirectHostStatus::PermissionDenied),
            "cold-start list PermissionDenied must report PermissionDenied (not None)"
        );
        assert!(caps_cold.transport(TransportKind::WifiDirect).is_none());
        let scan_cold = mgr_cold
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert_eq!(
            scan_cold.host_status,
            Some(WifiDirectHostStatus::PermissionDenied)
        );

        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let mgr = build_wifi_manager(mock.clone(), hint);
        let (caps_ready, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps_ready.wifi_direct_status,
            Some(WifiDirectHostStatus::Ready)
        );

        // Scan returns PermissionDenied while list_interfaces still succeeds -> MUST record
        // PermissionDenied in cache/capabilities until a later scan succeeds.
        mock.set_scan_error(Some(WifiError::PermissionDenied(
            "nm scan polkit denied".into(),
        )));
        let scan_perm = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(!scan_perm.ok);
        assert_eq!(
            scan_perm.host_status,
            Some(WifiDirectHostStatus::PermissionDenied)
        );
        let (caps_after_scan, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps_after_scan.wifi_direct_status,
            Some(WifiDirectHostStatus::PermissionDenied),
            "scan PermissionDenied must persist into refresh_capabilities (not revert to Ready)"
        );
        assert!(
            caps_after_scan
                .transport(TransportKind::WifiDirect)
                .is_none(),
            "PermissionDenied must not advertise usable WifiDirect capacity"
        );

        // Recover once permission is granted and a scan succeeds.
        mock.set_scan_error(None);
        let scan_recovered = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(scan_recovered.ok);
        assert_eq!(
            scan_recovered.host_status,
            Some(WifiDirectHostStatus::Ready)
        );
        let (caps_recovered, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps_recovered.wifi_direct_status,
            Some(WifiDirectHostStatus::Ready)
        );
        assert_eq!(
            caps_recovered
                .transport(TransportKind::WifiDirect)
                .and_then(|t| t.max_concurrent),
            Some(1)
        );

        // Transition Ready -> list_interfaces PermissionDenied must overwrite stale Ready.
        mock.set_list_error(Some(WifiError::PermissionDenied("dbus denied".into())));
        let (caps_tr, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps_tr.wifi_direct_status,
            Some(WifiDirectHostStatus::PermissionDenied)
        );
        assert!(caps_tr.transport(TransportKind::WifiDirect).is_none());
    }

    // 6. NmUnavailable: cold startup + transition from Ready + scan failure.
    {
        let (mock_cold, hint_cold) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        mock_cold.set_list_error(Some(WifiError::NmUnavailable("nm stopped".into())));
        let mgr_cold = build_wifi_manager(mock_cold, hint_cold);
        let (caps_cold, _) = mgr_cold.refresh_capabilities().await;
        assert_eq!(
            caps_cold.wifi_direct_status,
            Some(WifiDirectHostStatus::NmUnavailable),
            "cold-start NmUnavailable must report NmUnavailable (not None)"
        );
        assert!(caps_cold.transport(TransportKind::WifiDirect).is_none());
        let scan_cold = mgr_cold
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert_eq!(
            scan_cold.host_status,
            Some(WifiDirectHostStatus::NmUnavailable)
        );

        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let mgr = build_wifi_manager(mock.clone(), hint);
        assert_eq!(
            mgr.refresh_capabilities().await.0.wifi_direct_status,
            Some(WifiDirectHostStatus::Ready)
        );
        mock.set_list_error(Some(WifiError::NmUnavailable("nm crashed".into())));
        let (caps_nm, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps_nm.wifi_direct_status,
            Some(WifiDirectHostStatus::NmUnavailable),
            "transition Ready -> NmUnavailable must NOT keep stale Ready"
        );
        assert!(caps_nm.transport(TransportKind::WifiDirect).is_none());
    }

    // 7. Unsupported
    {
        let (mock, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let mgr = build_wifi_manager(mock.clone(), hint);
        mock.set_list_error(Some(WifiError::NotSupported));
        let (caps, _) = mgr.refresh_capabilities().await;
        assert_eq!(
            caps.wifi_direct_status,
            Some(WifiDirectHostStatus::Unsupported)
        );
        assert!(caps.transport(TransportKind::WifiDirect).is_none());
        let scan = mgr
            .wifi_scan(&WifiScanRequest {
                include_unrecognized: false,
            })
            .await;
        assert!(!scan.ok);
        assert_eq!(scan.host_status, Some(WifiDirectHostStatus::Unsupported));
    }
}

/// W-17: Reconnecting the platform WS replaces the previous WS-added local IPv4 instead of
/// accumulating stale IPs; catalog refresh preserves `Confirmed` identity + serial for online
/// verified devices whose model stays in the new catalog (while downgrading removed models).
#[tokio::test]
async fn w17_ws_uplink_replaces_stale_ip_and_catalog_refresh_preserves_confirmed_identity() {
    use super::mocks::MockVc500wServer;
    use crate::wifi::UplinkHint;
    use lp_agent_proto::IdentificationConfidence;
    use std::net::Ipv4Addr;

    let (mock_wifi, _) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    let static_ip = Ipv4Addr::new(203, 0, 113, 5);
    let initial_hint = UplinkHint {
        platform_local_ip: None,
        platform_peer_ip: None,
        protected_nic_ids: vec!["eth0".into()],
        protected_if_indices: vec![1],
        uplink_ipv4_subnets: Vec::new(),
        uplink_ipv4_addrs: vec![static_ip],
        ..UplinkHint::default()
    };

    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-W17-PT".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_vc = MockVc500wServer::start("SYNTH-W17-VC", "CZ-1004", false).await;

    let ap_pt = MockWifiAp::brother_pt_p950nw(1, "17001")
        .with_passphrase("synth-w17-pass")
        .with_loopback_endpoints(Some(srv_pt.tcp_port), None, Some(srv_pt.snmp_port));
    let ap_vc = MockWifiAp::brother_vc500w(2, "1702").with_loopback_endpoints(
        Some(srv_vc.tcp_port),
        None,
        None,
    );
    mock_wifi.add_ap(ap_pt.clone());
    mock_wifi.add_ap(ap_vc.clone());

    let mgr = build_wifi_manager(mock_wifi.clone(), initial_hint);

    // 1. Repeated WS reconnects with changing local IPs must replace prior WS-added IP while
    //    preserving pre-existing static uplink IPs.
    let ip1 = Ipv4Addr::new(203, 0, 113, 10);
    let ip2 = Ipv4Addr::new(198, 51, 100, 20);
    let ip3 = Ipv4Addr::new(192, 0, 2, 30);

    mgr.update_wifi_ws_uplink(Some(ip1), Some(Ipv4Addr::new(203, 0, 113, 1)));
    let h1 = mgr.wifi_pool().uplink_hint();
    assert_eq!(h1.platform_local_ip, Some(ip1));
    assert_eq!(h1.uplink_ipv4_addrs, vec![static_ip, ip1]);

    mgr.update_wifi_ws_uplink(Some(ip2), Some(Ipv4Addr::new(198, 51, 100, 1)));
    let h2 = mgr.wifi_pool().uplink_hint();
    assert_eq!(h2.platform_local_ip, Some(ip2));
    assert_eq!(
        h2.uplink_ipv4_addrs,
        vec![static_ip, ip2],
        "previous WS IP must be replaced rather than appended"
    );

    mgr.update_wifi_ws_uplink(Some(ip3), Some(Ipv4Addr::new(192, 0, 2, 1)));
    let h3 = mgr.wifi_pool().uplink_hint();
    assert_eq!(h3.platform_local_ip, Some(ip3));
    assert_eq!(h3.uplink_ipv4_addrs, vec![static_ip, ip3]);

    mgr.update_wifi_ws_uplink(None, None);
    let h4 = mgr.wifi_pool().uplink_hint();
    assert_eq!(h4.platform_local_ip, None);
    assert_eq!(h4.uplink_ipv4_addrs, vec![static_ip]);

    // 2. Scan and live-verify both PT-P950NW and VC-500W so both are Confirmed + online.
    let key_pt = scan_and_find_key(&mgr, &ap_pt.ssid).await;
    let key_vc = scan_and_find_key(&mgr, &ap_vc.ssid).await;
    assert!(
        mgr.wifi_set_credential(&WifiSetCredentialRequest {
            device_key: key_pt.clone(),
            ssid: ap_pt.ssid.clone(),
            password: SecretPassphrase::new("synth-w17-pass"),
            adapter: None,
            model: None,
            verify: true,
        })
        .await
        .ok
    );
    assert!(
        mgr.wifi_set_credential(&WifiSetCredentialRequest {
            device_key: key_vc.clone(),
            ssid: ap_vc.ssid.clone(),
            password: SecretPassphrase::new(""),
            adapter: None,
            model: None,
            verify: true,
        })
        .await
        .ok
    );

    // Refresh with a new catalog where PT-P950NW remains and VC-500W is removed.
    let mut updated_catalog = mgr.catalog().current();
    updated_catalog.models.retain(|m| m.model != "VC-500W");
    updated_catalog.catalog_hash = updated_catalog.compute_hash();
    mgr.catalog().apply_update(updated_catalog).unwrap();
    mgr.clear_wifi_identity_cache();

    let after = mgr.list_wifi_devices().await;
    let pt_after = after
        .iter()
        .find(|d| d.device_key == key_pt)
        .expect("PT-P950NW still tracked");
    assert_eq!(
        pt_after.identification_confidence,
        IdentificationConfidence::Confirmed,
        "confirmed online device still in catalog must NOT degrade back to Candidate"
    );
    assert_eq!(pt_after.model.as_deref(), Some("PT-P950NW"));
    assert_eq!(pt_after.serial.as_deref(), Some("SYNTH-W17-PT"));

    let vc_after = after
        .iter()
        .find(|d| d.device_key == key_vc)
        .expect("VC-500W still tracked");
    assert_eq!(
        vc_after.identification_confidence,
        IdentificationConfidence::Candidate,
        "device whose model was removed from catalog must downgrade to Candidate"
    );
    assert_eq!(vc_after.model, None);
}
