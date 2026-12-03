//! Regression tests for WF2 Wi-Fi Direct agent session fixes (W-03, W-04, W-08, W-13, W-14,
//! W-15, W-17).

use super::mocks::{
    MockBrotherConfig, MockBrotherServer, MockEpsonObserved, MockEpsonServer, MockVc500wServer,
    assert_primary_uplink_untouched, build_wifi_manager, fast_wifi_config, scan_and_find_key,
    sha256_hex,
};
use crate::{
    catalog::CatalogStore,
    session::{DeviceManager, SessionConfig},
    state::WriteJournal,
    usb::mock::MockUsbBackend,
    wifi::{
        UplinkHint,
        mock::{MockWifiAp, MockWifiDirectBackend},
        pool::WifiConnectionPool,
        secrets::{WIFI_SECRETS_FILE, WifiSecretStore},
    },
};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherWifiDirectPlan, ByteRange, DeviceProbeRequest, DeviceSettingsOp,
    DeviceSettingsRequest, DeviceTapeFeedRequest, ErrorCode, IdentificationConfidence, JobDispatch,
    JobOutcome, SecretPassphrase, TransportKind, TransportPlan, WifiCredentialState,
    WifiSecurityKind, WifiSetCredentialRequest,
};
use std::{fs, path::Path, sync::Arc};

fn build_persistent_wifi_manager(
    mock_wifi: MockWifiDirectBackend,
    uplink_hint: UplinkHint,
    state_dir: &Path,
) -> DeviceManager {
    let secrets = Arc::new(WifiSecretStore::open(state_dir).unwrap());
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

#[tokio::test]
async fn w03_empty_password_connects_open_and_tries_documented_default_once() {
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);

    let srv_vc = MockVc500wServer::start("SYNTH-W03-VC", "2", false).await;
    let srv_ql_default = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-W03-QL1".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_ql_wdp = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x34,
        model_code: 0x39,
        width_code: 62,
        media_type: 0x0A,
        serial: "SYNTH-W03-QL2".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;

    // 1. Open AP (VC-500W, no passphrase required)
    mock_wifi.add_ap(
        MockWifiAp::brother_vc500w(1, "4040").with_loopback_endpoints(
            Some(srv_vc.tcp_port),
            None,
            None,
        ),
    );
    // 2. Documented default password still active (QL-810W -> 81012345)
    mock_wifi.add_ap(
        MockWifiAp::brother_ql810w(2, "12345").with_loopback_endpoints(
            Some(srv_ql_default.tcp_port),
            None,
            Some(srv_ql_default.snmp_port),
        ),
    );
    // 3. New-batch QL-810W whose password was changed away from documented default `81054321`
    mock_wifi.add_ap(
        MockWifiAp::brother_ql810w(3, "54321")
            .with_passphrase("synth-wdp-random-99")
            .with_loopback_endpoints(Some(srv_ql_wdp.tcp_port), None, Some(srv_ql_wdp.snmp_port)),
    );
    // 4. Pure random-WDP model (TD-2350D): empty password must be rejected without connecting.
    mock_wifi.add_ap(MockWifiAp::brother_td2350d(4, "67890", "synth-td-wdp-88"));

    let mgr = build_wifi_manager(mock_wifi.clone(), hint);
    mgr.refresh_capabilities().await;
    let vc_key = scan_and_find_key(&mgr, "VC-500W").await;
    let ql_ok_key = scan_and_find_key(&mgr, "12345_QL-810W").await;
    let ql_wdp_key = scan_and_find_key(&mgr, "54321_QL-810W").await;
    let td_key = scan_and_find_key(&mgr, "67890_TD-2350D").await;

    // Case A: Open AP connects directly with empty password and verifies to Confirmed.
    let vc_res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: vc_key.clone(),
            ssid: "Brother VC-500W 4040".into(),
            password: SecretPassphrase::new(""),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(vc_res.ok, "{vc_res:?}");
    assert_eq!(
        vc_res.credential_state,
        Some(WifiCredentialState::NotRequired)
    );
    assert_eq!(vc_res.verified_model.as_deref(), Some("VC-500W"));
    assert_eq!(vc_res.verified_serial.as_deref(), Some("SYNTH-W03-VC"));

    // Case B: Documented default password succeeds on first try with empty password.
    let ql_ok_res = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: ql_ok_key.clone(),
            ssid: "DIRECT-12345_QL-810W".into(),
            password: SecretPassphrase::new(""),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(ql_ok_res.ok, "{ql_ok_res:?}");
    assert_eq!(
        ql_ok_res.credential_state,
        Some(WifiCredentialState::FactoryDefaultAvailable)
    );
    assert_eq!(ql_ok_res.verified_model.as_deref(), Some("QL-810W"));
    assert_eq!(ql_ok_res.verified_serial.as_deref(), Some("SYNTH-W03-QL1"));
    assert_eq!(
        mock_wifi.connect_attempts_for_ssid("DIRECT-12345_QL-810W"),
        1
    );

    // Case C: Documented default fails -> AuthFailed, stops after 1 attempt, never retries default.
    let ql_fail_1 = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: ql_wdp_key.clone(),
            ssid: "DIRECT-54321_QL-810W".into(),
            password: SecretPassphrase::new(""),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(!ql_fail_1.ok);
    assert_eq!(ql_fail_1.error_code, Some(ErrorCode::WifiAuthFailed));
    assert_eq!(
        ql_fail_1.credential_state,
        Some(WifiCredentialState::AuthFailed)
    );
    assert_eq!(
        mock_wifi.connect_attempts_for_ssid("DIRECT-54321_QL-810W"),
        1
    );

    // Reported device list also reflects AuthFailed.
    let listed = mgr.list_wifi_devices().await;
    let wdp_dev = listed
        .iter()
        .find(|d| d.device_key == ql_wdp_key)
        .expect("wdp device tracked");
    assert_eq!(
        wdp_dev.wifi_direct.as_ref().unwrap().credential_state,
        WifiCredentialState::AuthFailed
    );
    assert_eq!(
        wdp_dev.identification_confidence,
        IdentificationConfidence::Candidate
    );

    // Second empty-password request must NOT attempt another connection.
    let ql_fail_2 = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: ql_wdp_key.clone(),
            ssid: "DIRECT-54321_QL-810W".into(),
            password: SecretPassphrase::new(""),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(!ql_fail_2.ok);
    assert_eq!(ql_fail_2.error_code, Some(ErrorCode::WifiAuthFailed));
    assert_eq!(
        ql_fail_2.credential_state,
        Some(WifiCredentialState::AuthFailed)
    );
    assert_eq!(
        mock_wifi.connect_attempts_for_ssid("DIRECT-54321_QL-810W"),
        1,
        "documented default password must never be retried after failing once"
    );

    // Supplying the actual password succeeds and upgrades to Confirmed + Configured.
    let ql_fixed = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: ql_wdp_key.clone(),
            ssid: "DIRECT-54321_QL-810W".into(),
            password: SecretPassphrase::new("synth-wdp-random-99"),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(ql_fixed.ok, "{ql_fixed:?}");
    assert_eq!(
        ql_fixed.credential_state,
        Some(WifiCredentialState::Configured)
    );
    assert_eq!(ql_fixed.verified_serial.as_deref(), Some("SYNTH-W03-QL2"));

    // Case D: UserRequired model rejects empty password without trying any connection.
    let td_empty = mgr
        .wifi_set_credential(&WifiSetCredentialRequest {
            device_key: td_key,
            ssid: "DIRECT-67890_TD-2350D".into(),
            password: SecretPassphrase::new(""),
            adapter: None,
            model: None,
            verify: true,
        })
        .await;
    assert!(!td_empty.ok);
    assert_eq!(td_empty.error_code, Some(ErrorCode::WifiAuthFailed));
    assert_eq!(
        td_empty.credential_state,
        Some(WifiCredentialState::Required)
    );
    assert_eq!(
        mock_wifi.connect_attempts_for_ssid("DIRECT-67890_TD-2350D"),
        0
    );
    assert_primary_uplink_untouched(&mock_wifi);
}

#[tokio::test]
async fn w04_custom_ssid_persists_identity_across_restart_and_honors_request_hints() {
    let dir = std::env::temp_dir().join(format!("lp-agent-w04-{}", uuid::Uuid::new_v4()));
    let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);

    let srv_pt = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-CUSTOM-01".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_pt_default = MockBrotherServer::start(MockBrotherConfig {
        series_code: 0x30,
        model_code: 0x70,
        width_code: 24,
        media_type: 0x01,
        serial: "SYNTH-DEF-02".into(),
        ql2_bson_chip: None,
        snmp_enabled: true,
        drop_after_bytes: None,
        print_gate: None,
        parallel_barrier: None,
    })
    .await;
    let srv_ep = MockEpsonServer::start(MockEpsonObserved::default()).await;

    mock_wifi.add_ap(
        MockWifiAp::custom(
            11,
            "OfficeCustomPrinterAP",
            WifiSecurityKind::Wpa2Psk,
            Some("synth-custom-pw-01"),
        )
        .with_loopback_endpoints(Some(srv_pt.tcp_port), None, Some(srv_pt.snmp_port)),
    );
    mock_wifi.add_ap(
        MockWifiAp::brother_pt_p950nw(12, "33445").with_loopback_endpoints(
            Some(srv_pt_default.tcp_port),
            None,
            Some(srv_pt_default.snmp_port),
        ),
    );
    mock_wifi.add_ap(
        MockWifiAp::custom(
            13,
            "OfficeCustomEpsonAP",
            WifiSecurityKind::Wpa2Psk,
            Some("synth-epson-pw-01"),
        )
        .with_loopback_endpoints(Some(srv_ep.tcp_port), Some(srv_ep.udp_port), None),
    );

    let custom_key = "02000002000B";
    let default_key = "02000002000C";
    {
        let mgr1 = build_persistent_wifi_manager(mock_wifi.clone(), hint.clone(), &dir);
        mgr1.refresh_capabilities().await;
        let reg1 = mgr1
            .wifi_set_credential(&WifiSetCredentialRequest {
                device_key: custom_key.into(),
                ssid: "OfficeCustomPrinterAP".into(),
                password: SecretPassphrase::new("synth-custom-pw-01"),
                adapter: Some("brother_raster".into()),
                model: Some("PT-P950NW".into()),
                verify: true,
            })
            .await;
        assert!(reg1.ok, "{reg1:?}");
        assert_eq!(reg1.verified_serial.as_deref(), Some("SYNTH-CUSTOM-01"));

        let reg2 = mgr1
            .wifi_set_credential(&WifiSetCredentialRequest {
                device_key: default_key.into(),
                ssid: "DIRECT-33445_PT-P950NW".into(),
                password: SecretPassphrase::new(""),
                adapter: None,
                model: None,
                verify: true,
            })
            .await;
        assert!(reg2.ok, "{reg2:?}");
        assert_eq!(reg2.verified_serial.as_deref(), Some("SYNTH-DEF-02"));
        mgr1.shutdown_wifi().await;
    }

    // Simulate full agent restart on the same state_dir.
    {
        let mgr2 = build_persistent_wifi_manager(mock_wifi.clone(), hint.clone(), &dir);
        mgr2.refresh_capabilities().await;
        let listed = mgr2.list_wifi_devices().await;
        let custom_dev = listed
            .iter()
            .find(|d| d.device_key == custom_key)
            .expect("custom-SSID device must survive restart");
        assert_eq!(
            custom_dev.identification_confidence,
            IdentificationConfidence::Confirmed
        );
        assert_eq!(custom_dev.adapter.as_deref(), Some("brother_raster"));
        assert_eq!(custom_dev.model.as_deref(), Some("PT-P950NW"));
        assert_eq!(custom_dev.serial.as_deref(), Some("SYNTH-CUSTOM-01"));
        assert!(custom_dev.wifi_direct.as_ref().unwrap().custom_ssid);
        assert_eq!(
            custom_dev.wifi_direct.as_ref().unwrap().bssid.as_deref(),
            Some("02:00:00:02:00:0B")
        );

        let default_dev = listed
            .iter()
            .find(|d| d.device_key == default_key)
            .expect("factory-default verified device must survive restart");
        assert_eq!(
            default_dev.identification_confidence,
            IdentificationConfidence::Confirmed
        );
        assert_eq!(default_dev.serial.as_deref(), Some("SYNTH-DEF-02"));
        assert_eq!(
            default_dev.wifi_direct.as_ref().unwrap().credential_state,
            WifiCredentialState::FactoryDefaultAvailable
        );

        let probe = mgr2
            .probe(&DeviceProbeRequest {
                device_key: custom_key.into(),
                transport: TransportKind::WifiDirect,
                adapter: Some("brother_raster".into()),
                model: Some("PT-P950NW".into()),
                timeout_ms: Some(1_500),
                no_connect: false,
            })
            .await;
        assert!(probe.ok, "{probe:?}");

        let payload = b"CUSTOM-RESTART-PRINT\x1a".to_vec();
        let disp = JobDispatch {
            job_id: "job-w04-restart".into(),
            device_key: custom_key.into(),
            transport: TransportKind::WifiDirect,
            adapter: "brother_raster".into(),
            model: "PT-P950NW".into(),
            payload_url: "/p/w04".into(),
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
        let job_res = mgr2.execute_job(&disp, &payload, None).await;
        assert_eq!(job_res.outcome, JobOutcome::Completed, "{job_res:?}");
        mgr2.shutdown_wifi().await;
    }

    // Minimal v2 wifi_secrets.json (without identity metadata) must load and probe/tape_feed/
    // device_settings must use request adapter/model hints to locate custom SSIDs.
    let legacy_dir =
        std::env::temp_dir().join(format!("lp-agent-w04-legacy-{}", uuid::Uuid::new_v4()));
    let epson_key = "02000002000D";
    let legacy_path = legacy_dir.join(WIFI_SECRETS_FILE);
    let write_minimal_v2 = || {
        let s = WifiSecretStore::open(&legacy_dir).unwrap();
        s.clear_all().unwrap();
        s.set(
            epson_key,
            "OfficeCustomEpsonAP",
            SecretPassphrase::new("synth-epson-pw-01"),
        )
        .unwrap();
        let mut raw: serde_json::Value =
            serde_json::from_slice(&fs::read(&legacy_path).unwrap()).unwrap();
        raw["version"] = serde_json::json!(2);
        let entry = raw["entries"][epson_key].as_object_mut().unwrap();
        entry.retain(|k, _| {
            matches!(
                k.as_str(),
                "ssid" | "scheme" | "ciphertext_b64" | "updated_at"
            )
        });
        raw.as_object_mut().unwrap().remove("devices");
        fs::write(&legacy_path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();
    };
    write_minimal_v2();

    {
        let mgr_probe = build_persistent_wifi_manager(mock_wifi.clone(), hint.clone(), &legacy_dir);
        mgr_probe.refresh_capabilities().await;
        let p = mgr_probe
            .probe(&DeviceProbeRequest {
                device_key: epson_key.into(),
                transport: TransportKind::WifiDirect,
                adapter: Some("epson_labelworks".into()),
                model: Some("LW-Z5000".into()),
                timeout_ms: Some(1_500),
                no_connect: false,
            })
            .await;
        assert!(p.ok, "legacy custom-SSID probe with hints failed: {p:?}");
        let upgraded: serde_json::Value =
            serde_json::from_slice(&fs::read(&legacy_path).unwrap()).unwrap();
        assert_eq!(upgraded["version"], serde_json::json!(2));
        assert_eq!(
            upgraded["entries"][epson_key]["model"],
            serde_json::json!("LW-Z5000")
        );
        mgr_probe.shutdown_wifi().await;
    }

    write_minimal_v2();
    {
        let mgr_feed = build_persistent_wifi_manager(mock_wifi.clone(), hint.clone(), &legacy_dir);
        mgr_feed.refresh_capabilities().await;
        let feed = mgr_feed
            .tape_feed(&DeviceTapeFeedRequest {
                device_key: epson_key.into(),
                transport: TransportKind::WifiDirect,
                model: "LW-Z5000".into(),
                cut: false,
                status_length: 78,
                use_ownership_lock: true,
                ep0_recipient: None,
            })
            .await;
        assert!(
            feed.ok,
            "legacy custom-SSID tape_feed with model hint failed: {feed:?}"
        );
        mgr_feed.shutdown_wifi().await;
    }

    write_minimal_v2();
    {
        let mgr_cfg = build_persistent_wifi_manager(mock_wifi.clone(), hint, &legacy_dir);
        mgr_cfg.refresh_capabilities().await;
        let cfg = mgr_cfg
            .device_settings(&DeviceSettingsRequest {
                device_key: epson_key.into(),
                transport: TransportKind::WifiDirect,
                model: "LW-Z5000".into(),
                status_length: 78,
                use_ownership_lock: true,
                ep0_recipient: None,
                op: DeviceSettingsOp::Read {
                    items: vec![0x1011],
                },
            })
            .await;
        assert!(
            cfg.ok,
            "legacy custom-SSID device_settings with model hint failed: {cfg:?}"
        );
        mgr_cfg.shutdown_wifi().await;
    }

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&legacy_dir);
}

/// W-08: Corrupt `wifi_secrets.json` (quarantined with timestamp) or corrupt `config.json` (or
/// unreadable secret store) must NOT disable Wi-Fi Direct or skip startup leftover NIC recovery.
#[tokio::test]
async fn w08_corrupt_secrets_and_config_fallback_and_still_run_startup_recovery() {
    use crate::{
        session::concurrency::{CONFIG_FILE_NAME, ConcurrencyOverrides},
        wifi::uplink::WifiDirectConfig,
    };

    // Case A: corrupt JSON in both `wifi_secrets.json` (0600) and `config.json`.
    let dir_a = std::env::temp_dir().join(format!("lp-agent-w08-a-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir_a).unwrap();
    let secrets_a = dir_a.join(WIFI_SECRETS_FILE);
    fs::write(&secrets_a, b"{broken-secrets-json").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir_a, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&secrets_a, fs::Permissions::from_mode(0o600)).unwrap();
    }
    fs::write(dir_a.join(CONFIG_FILE_NAME), b"{broken-config-json").unwrap();

    let (mock_a, hint_a) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_a.set_leftover_dirty_state("wlan0", true);
    assert!(!mock_a.all_nics_clean());

    // Concurrency overrides also tolerate corrupt `config.json` without aborting startup.
    let eff_conc =
        ConcurrencyOverrides::load_effective(&dir_a, ConcurrencyOverrides::default()).unwrap();
    assert_eq!(eff_conc, ConcurrencyOverrides::default());

    let mgr_a = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_state_dir(Arc::new(mock_a.clone()), &dir_a);
    mgr_a.set_wifi_uplink_hint(hint_a);
    assert!(
        mgr_a.has_wifi_direct(),
        "corrupt secrets/config must not disable Wi-Fi Direct"
    );
    assert_eq!(mgr_a.wifi_pool().config(), &WifiDirectConfig::default());
    assert!(
        !secrets_a.exists(),
        "corrupt wifi_secrets.json must be renamed aside"
    );
    let quarantined_a: Vec<_> = fs::read_dir(&dir_a)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("wifi_secrets.json.corrupt."))
        })
        .collect();
    assert_eq!(quarantined_a.len(), 1);

    mgr_a.recover_wifi_on_startup().await;
    assert!(
        mock_a.all_nics_clean(),
        "startup leftover NIC recovery MUST run even when secrets & config were corrupt"
    );
    assert_primary_uplink_untouched(&mock_a);

    // Case B: out-of-range `config.json` + overly permissive `wifi_secrets.json` (0644 on Unix).
    let dir_b = std::env::temp_dir().join(format!("lp-agent-w08-b-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir_b).unwrap();
    fs::write(
        dir_b.join(CONFIG_FILE_NAME),
        br#"{"wifi_idle_timeout_secs": 5, "max_concurrent_total": 0}"#,
    )
    .unwrap();
    let secrets_b = dir_b.join(WIFI_SECRETS_FILE);
    fs::write(&secrets_b, br#"{"version": 2, "entries": {}}"#).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&secrets_b, fs::Permissions::from_mode(0o644)).unwrap();
    }

    let (mock_b, hint_b) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
    mock_b.set_leftover_dirty_state("wlan0", true);

    let mgr_b = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_state_dir(Arc::new(mock_b.clone()), &dir_b);
    mgr_b.set_wifi_uplink_hint(hint_b);
    assert!(mgr_b.has_wifi_direct());
    assert_eq!(mgr_b.wifi_pool().config(), &WifiDirectConfig::default());

    mgr_b.recover_wifi_on_startup().await;
    assert!(
        mock_b.all_nics_clean(),
        "startup leftover NIC recovery MUST still run on permission/config fallback"
    );
    assert_primary_uplink_untouched(&mock_b);

    let _ = fs::remove_dir_all(&dir_a);
    let _ = fs::remove_dir_all(&dir_b);
}
