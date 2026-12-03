use super::*;
use lp_agent_proto::{ErrorCode, SecretPassphrase, WifiDirectHostStatus, WifiSecurityKind};
use std::{net::Ipv4Addr, time::Duration};

#[test]
fn ipv4_cidr_contains_and_overlap_checks() {
    let net_a = Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 10), 24);
    let net_b = Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 99), 24);
    let net_c = Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24);
    let wide = Ipv4Cidr::new(Ipv4Addr::new(198, 51, 0, 1), 16);

    assert!(net_a.contains(Ipv4Addr::new(198, 51, 100, 1)));
    assert!(!net_a.contains(Ipv4Addr::new(203, 0, 113, 1)));
    assert!(net_a.overlaps(net_b));
    assert!(net_a.overlaps(wide));
    assert!(wide.overlaps(net_a));
    assert!(!net_a.overlaps(net_c));
}

#[test]
fn wifi_lease_candidate_printer_ips_order_and_dedup() {
    let lease = WifiLease {
        nic_id: "wlan1".into(),
        interface_name: Some("wlan1".into()),
        if_index: Some(12),
        ssid: "Brother VC-500W 1234".into(),
        bssid: Some("02:00:00:00:01:01".into()),
        local_ip: Ipv4Addr::new(198, 51, 100, 20),
        prefix_len: 24,
        dhcp_server_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
        gateway_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
        mock_endpoints: None,
    };
    assert_eq!(
        lease.candidate_printer_ips(Some(Ipv4Addr::new(198, 51, 100, 2))),
        vec![
            Ipv4Addr::new(198, 51, 100, 1),
            Ipv4Addr::new(198, 51, 100, 2),
        ]
    );
    assert_eq!(
        lease.candidate_printer_ips(Some(Ipv4Addr::UNSPECIFIED)),
        vec![Ipv4Addr::new(198, 51, 100, 1)]
    );
}

#[test]
fn connect_request_debug_redacts_passphrase() {
    let pw = SecretPassphrase::new("synthetic-test-pass-001");
    let hint = UplinkHint::default();
    let req = WifiConnectRequest {
        nic_id: "wlan1",
        ssid: "DIRECT-12345_QL-810W",
        bssid: None,
        security: WifiSecurityKind::Wpa2Psk,
        passphrase: Some(&pw),
        timeout: Duration::from_secs(5),
        uplink_hint: &hint,
    };
    let dbg = format!("{req:?}");
    assert!(dbg.contains("[REDACTED]"));
    assert!(!dbg.contains("synthetic-test-pass-001"));
}

#[test]
fn wifi_error_maps_to_expected_error_codes_and_host_status() {
    assert_eq!(
        WifiError::AuthFailed("bad key".into()).to_error_code(),
        ErrorCode::WifiAuthFailed
    );
    assert_eq!(
        WifiError::CredentialRequired.to_error_code(),
        ErrorCode::WifiAuthFailed
    );
    assert_eq!(
        WifiError::NoDedicatedNic.to_error_code(),
        ErrorCode::WifiNoDedicatedNic
    );
    assert_eq!(
        WifiError::LocationPermissionDenied("off".into()).to_error_code(),
        ErrorCode::WifiPermissionDenied
    );
    assert_eq!(
        WifiError::SubnetConflict("same ip".into()).to_error_code(),
        ErrorCode::WifiSubnetConflict
    );
    assert_eq!(
        WifiError::DeviceBusyPrinting.to_error_code(),
        ErrorCode::DeviceBusyPrinting
    );
    assert_eq!(
        WifiError::LocationPermissionDenied("off".into()).to_host_status(),
        Some(WifiDirectHostStatus::LocationPermissionDenied)
    );
    assert_eq!(
        WifiError::UserWifiBusy.to_host_status(),
        Some(WifiDirectHostStatus::UserWifiBusy)
    );
    assert_eq!(
        WifiError::WirelessUplinkDisabled.to_host_status(),
        Some(WifiDirectHostStatus::WirelessUplinkDisabled)
    );
    assert_eq!(
        WifiError::UplinkUnknown.to_host_status(),
        Some(WifiDirectHostStatus::UplinkUnknown)
    );
}
