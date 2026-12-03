use super::*;
use crate::{
    cli::{Command, parse_args},
    wifi::{
        Ipv4Cidr, WifiError,
        mock::{MockWifiAp, MockWifiDirectBackend, MockWifiNic},
        windows_ip::{
            Ipv4CidrSerde, WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, isolated_dns_target,
            isolated_ip_interface_target,
        },
    },
};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TestInspector {
    primary_if: u32,
    secondary_if: u32,
    probe_denied: bool,
    audit_calls: AtomicUsize,
}

impl DiagHostInspector for TestInspector {
    fn machine_location_consent(&self) -> LocationConsentState {
        if self.probe_denied {
            LocationConsentState::Denied
        } else {
            LocationConsentState::Allowed
        }
    }

    fn probe_location_on_nic(&self, nic_id: &str) -> LiveLocationProbe {
        if self.probe_denied {
            LiveLocationProbe::Denied {
                nic_id: nic_id.to_owned(),
                detail: "模拟位置权限关闭".into(),
            }
        } else {
            LiveLocationProbe::Allowed {
                nic_id: nic_id.to_owned(),
                cached_networks: 2,
            }
        }
    }

    fn capture_audit_point(
        &self,
        _nic_id: &str,
        _if_index: u32,
        restore_store: &WindowsNicRestoreStore,
    ) -> HostNetAuditPoint {
        let step = self.audit_calls.fetch_add(1, Ordering::SeqCst);
        let base_ip = WindowsIpInterfaceSnapshot {
            use_automatic_metric: true,
            metric: 35,
            disable_default_routes: false,
        };
        let base_dns = WindowsDnsSnapshot {
            domain: None,
            name_server: Some(String::new()),
            search_list: None,
            registration_enabled: 1,
            register_adapter_name: 0,
            enable_llmnr: 1,
            query_adapter_name: 1,
            profile_name_server: None,
        };
        let default_routes = vec![DefaultRouteEntry {
            if_index: self.primary_if,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }];
        let primary_dns = vec![Ipv4Addr::new(203, 0, 113, 53)];
        if step == 1 {
            HostNetAuditPoint {
                secondary_if_index: self.secondary_if,
                secondary_ip_interface: Some(isolated_ip_interface_target()),
                secondary_dns_settings: Some(isolated_dns_target()),
                secondary_dns_servers_v4: Vec::new(),
                secondary_ipv4_addrs: vec![Ipv4CidrSerde {
                    addr: Ipv4Addr::new(198, 51, 100, 20),
                    prefix_len: 24,
                }],
                default_routes,
                primary_dns_servers_v4: primary_dns,
                restore_file_exists: restore_store.exists(),
            }
        } else {
            HostNetAuditPoint {
                secondary_if_index: self.secondary_if,
                secondary_ip_interface: Some(base_ip),
                secondary_dns_settings: Some(base_dns),
                secondary_dns_servers_v4: Vec::new(),
                secondary_ipv4_addrs: Vec::new(),
                default_routes,
                primary_dns_servers_v4: primary_dns,
                restore_file_exists: restore_store.exists(),
            }
        }
    }

    fn enrich_interface_row(&self, iface: &WifiInterfaceInfo) -> DiagInterfaceRow {
        basic_interface_row(iface)
    }

    fn system_routes_and_primary_dns(&self) -> (Vec<DefaultRouteEntry>, Vec<Ipv4Addr>, UplinkHint) {
        let routes = vec![DefaultRouteEntry {
            if_index: self.primary_if,
            next_hop: Ipv4Addr::new(203, 0, 113, 1),
            route_metric: 0,
            interface_metric: 25,
        }];
        let dns = vec![Ipv4Addr::new(203, 0, 113, 53)];
        let hint = UplinkHint {
            protected_if_indices: vec![self.primary_if],
            uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
            ..UplinkHint::default()
        };
        (routes, dns, hint)
    }

    fn post_disconnect_settle_delay(&self) -> Duration {
        Duration::ZERO
    }
}

fn mock_dual_nic_backend(passphrase: &str) -> MockWifiDirectBackend {
    let backend = MockWifiDirectBackend::new();
    backend.set_primary_uplink(crate::wifi::PrimaryUplinkKind::Wired);
    let mut primary =
        MockWifiNic::primary_wifi_uplink(0, "Office-LAN", Ipv4Addr::new(203, 0, 113, 10));
    primary.nic_id = "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}".into();
    primary.display_name = "Wi-Fi Primary".into();
    primary.if_index = 7;
    backend.add_nic(primary);

    let mut secondary = MockWifiNic::secondary(1);
    secondary.nic_id = "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}".into();
    secondary.display_name = "Wi-Fi Secondary".into();
    secondary.if_index = 14;
    backend.add_nic(secondary);

    backend.add_ap(MockWifiAp {
        ssid: "DIRECT-12345_QL-810W".into(),
        bssid: Some("02:00:00:00:01:01".into()),
        signal_percent: Some(88),
        security: WifiSecurityKind::Wpa2Psk,
        visible_in_scan: true,
        expected_passphrase: Some(passphrase.to_owned()),
        assigned_local_ip: Ipv4Addr::new(198, 51, 100, 20),
        prefix_len: 24,
        dhcp_server_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
        gateway_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
        mock_endpoints: None,
        connect_error: None,
        connect_failures_remaining: 0,
        transient_connect_error: None,
        connect_delay: Duration::ZERO,
    });
    backend
}

#[test]
fn parses_wifi_diag_commands_and_rejects_plaintext_password_flags() {
    assert_eq!(
        parse_args(["wifi-diag", "status", "--json", "--state-dir", "/tmp/wd"]).unwrap(),
        Command::WifiDiag(WifiDiagCommand::Status {
            state_dir: PathBuf::from("/tmp/wd"),
            json: true,
        })
    );
    assert_eq!(
        parse_args([
            "wifi-diag",
            "test-connect",
            "--nic",
            "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}",
            "--ssid",
            "DIRECT-12345_QL-810W",
            "--password-file",
            "/tmp/pw.txt",
            "--timeout-secs",
            "15"
        ])
        .unwrap(),
        Command::WifiDiag(WifiDiagCommand::TestConnect {
            nic: "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}".into(),
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: None,
            security: WifiSecurityKind::Wpa2Psk,
            password_file: Some(PathBuf::from("/tmp/pw.txt")),
            timeout_secs: 15,
            state_dir: default_state_dir(),
            json: false,
        })
    );

    // Plaintext password flags MUST be rejected.
    for bad in [
        "--password",
        "--passphrase",
        "--psk",
        "-p",
        "--password=secret",
    ] {
        let err = parse_args([
            "wifi-diag",
            "test-connect",
            "--nic",
            "wlan1",
            "--ssid",
            "TEST",
            bad,
        ])
        .unwrap_err()
        .to_string();
        assert!(err.contains("禁止"), "expected rejection for {bad}: {err}");
    }

    // Conflicting open + password-file or wpa2 without password-file rejected.
    assert!(
        parse_args([
            "wifi-diag",
            "test-connect",
            "--nic",
            "wlan1",
            "--ssid",
            "TEST",
            "--security",
            "open",
            "--password-file",
            "/tmp/pw.txt"
        ])
        .is_err()
    );
    assert!(
        parse_args([
            "wifi-diag",
            "test-connect",
            "--nic",
            "wlan1",
            "--ssid",
            "TEST",
            "--security",
            "wpa2"
        ])
        .is_err()
    );
}

#[test]
fn read_passphrase_file_strips_only_trailing_crlf_and_rejects_empty() {
    let dir = std::env::temp_dir().join(format!("lp-wd-pw-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let pw_path = dir.join("pass.txt");
    fs::write(&pw_path, "  keep-spaces-001  \r\n").unwrap();
    let secret = read_passphrase_file(&pw_path).unwrap();
    assert_eq!(secret.as_str(), "  keep-spaces-001  ");

    let empty_path = dir.join("empty.txt");
    fs::write(&empty_path, "\r\n").unwrap();
    assert!(read_passphrase_file(&empty_path).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn wifi_diag_refuses_primary_uplink_and_never_leaks_passphrase() {
    let secret_token = "SYNTHETIC-SECRET-PASS-99887766";
    let dir = std::env::temp_dir().join(format!("lp-wd-diag-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let pw_path = dir.join("pw.txt");
    fs::write(&pw_path, format!("{secret_token}\n")).unwrap();

    let backend = mock_dual_nic_backend(secret_token);
    let backend_arc: std::sync::Arc<dyn WifiDirectBackend> = std::sync::Arc::new(backend.clone());
    let inspector = TestInspector {
        primary_if: 7,
        secondary_if: 14,
        probe_denied: true,
        audit_calls: AtomicUsize::new(0),
    };

    // 1. Read-only status succeeds and reports LocationPermissionDenied while keeping secondary eligible.
    let status_json = run_wifi_diag_with(
        WifiDiagCommand::Status {
            state_dir: dir.clone(),
            json: true,
        },
        std::sync::Arc::clone(&backend_arc),
        &inspector,
    )
    .await
    .unwrap();
    assert!(status_json.contains("location_permission_denied"));
    assert!(status_json.contains("{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}"));

    // 2. Scan and test-connect MUST unconditionally refuse the primary uplink NIC.
    let scan_uplink_err = run_wifi_diag_with(
        WifiDiagCommand::Scan {
            nic: "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}".into(),
            state_dir: dir.clone(),
            timeout_ms: 2_000,
            json: false,
        },
        std::sync::Arc::clone(&backend_arc),
        &inspector,
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(scan_uplink_err.contains("主上行网卡"));

    let connect_uplink_err = run_wifi_diag_with(
        WifiDiagCommand::TestConnect {
            nic: "{AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA}".into(),
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: None,
            security: WifiSecurityKind::Wpa2Psk,
            password_file: Some(pw_path.clone()),
            timeout_secs: 10,
            state_dir: dir.clone(),
            json: false,
        },
        std::sync::Arc::clone(&backend_arc),
        &inspector,
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(connect_uplink_err.contains("主上行网卡"));
    assert!(!connect_uplink_err.contains(secret_token));

    // 3. Direct connect on secondary NIC succeeds (even with scan location denied), disconnects,
    // audits cleanly, and NEVER leaks passphrase in JSON or text output.
    backend.set_scan_error(Some(WifiError::LocationPermissionDenied(
        "模拟位置权限关闭".into(),
    )));
    let report_json = run_wifi_diag_with(
        WifiDiagCommand::TestConnect {
            nic: "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into(),
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: None,
            security: WifiSecurityKind::Wpa2Psk,
            password_file: Some(pw_path.clone()),
            timeout_secs: 10,
            state_dir: dir.clone(),
            json: true,
        },
        std::sync::Arc::clone(&backend_arc),
        &inspector,
    )
    .await
    .unwrap();
    assert!(report_json.contains("\"connected\": true"));
    assert!(report_json.contains("\"disconnect_ok\": true"));
    assert!(report_json.contains("\"default_route_polluted\": false"));
    assert!(report_json.contains("\"dns_polluted\": false"));
    assert!(report_json.contains("\"restored_to_baseline\": true"));
    assert!(!report_json.contains(secret_token));

    // 4. Wrong passphrase returns AuthFailed report and still never leaks passphrase.
    let wrong_pw_path = dir.join("wrong.txt");
    let wrong_token = "SYNTHETIC-WRONG-PASS-11223344";
    fs::write(&wrong_pw_path, wrong_token).unwrap();
    let failed_text = run_wifi_diag_with(
        WifiDiagCommand::TestConnect {
            nic: "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}".into(),
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: None,
            security: WifiSecurityKind::Wpa2Psk,
            password_file: Some(wrong_pw_path),
            timeout_secs: 10,
            state_dir: dir.clone(),
            json: false,
        },
        backend_arc,
        &inspector,
    )
    .await
    .unwrap();
    assert!(failed_text.contains("连接结果：失败"));
    assert!(!failed_text.contains(wrong_token));
    assert!(!failed_text.contains(secret_token));

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn wifi_diag_recover_and_probe_error_reporting_work() {
    let dir = std::env::temp_dir().join(format!("lp-wd-rec-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let backend = mock_dual_nic_backend("SYNTHETIC-PASS-00001");
    let inspector = TestInspector {
        primary_if: 7,
        secondary_if: 14,
        probe_denied: false,
        audit_calls: AtomicUsize::new(0),
    };

    let recover_text = run_wifi_diag_with(
        WifiDiagCommand::Recover {
            state_dir: dir.clone(),
            json: false,
        },
        std::sync::Arc::new(backend),
        &inspector,
    )
    .await
    .unwrap();
    assert!(recover_text.contains("残留恢复：ok=true"));

    // Verify LiveLocationProbe::Error serializes cleanly too.
    let probe_err = LiveLocationProbe::Error {
        nic_id: "{BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB}".into(),
        detail: "WlanSvc stopped".into(),
    };
    let serialized = serde_json::to_string(&probe_err).unwrap();
    assert!(serialized.contains("\"status\":\"error\""));

    let _ = fs::remove_dir_all(&dir);
}
