use super::*;
use crate::wifi::{Ipv4Cidr, PrimaryUplinkKind};
use std::net::Ipv4Addr;

fn sample_nic(nic_id: &str) -> WifiInterfaceInfo {
    WifiInterfaceInfo {
        nic_id: nic_id.to_owned(),
        display_name: format!("Wi-Fi {nic_id}"),
        if_index: Some(10),
        mac_address: Some("02:00:00:00:00:10".into()),
        is_physical_wifi: true,
        powered: true,
        is_primary_uplink: false,
        link_state: WifiLinkState::Disconnected,
        current_ssid: None,
        ipv4_addrs: Vec::new(),
        role: WifiNicRole::Eligible,
    }
}

#[test]
fn pure_wifi_single_nic_is_protected_and_disables_wifi_direct() {
    let mut wlan0 = sample_nic("wlan0");
    wlan0.link_state = WifiLinkState::Connected;
    wlan0.current_ssid = Some("OfficeWiFi".into());
    wlan0.ipv4_addrs = vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)];

    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        ..Default::default()
    };
    let policy = WifiUplinkPolicy {
        allowed_interfaces: vec!["wlan0".into()],
    };
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wireless,
        vec![wlan0],
        &hint,
        &policy,
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.primary_uplink, PrimaryUplinkKind::Wireless);
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert!(assessment.eligible_nic_ids.is_empty());
    assert_eq!(assessment.interfaces[0].role, WifiNicRole::UplinkProtected);
    assert!(assessment.transport_capability(None).is_none());
}

#[test]
fn pure_wifi_with_secondary_nic_still_disables_wifi_direct() {
    let mut primary = sample_nic("wlan0");
    primary.if_index = Some(5);
    primary.is_primary_uplink = true;
    primary.link_state = WifiLinkState::Connected;
    primary.current_ssid = Some("OfficeWiFi".into());
    primary.ipv4_addrs = vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)];

    let mut secondary = sample_nic("wlan1");
    secondary.if_index = Some(6);

    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        protected_if_indices: vec![5],
        ..Default::default()
    };
    // Even if `wlan1` is idle and explicitly listed in `allowed_interfaces`, wireless uplink
    // closes Wi-Fi Direct completely.
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wireless,
        vec![primary, secondary],
        &hint,
        &WifiUplinkPolicy {
            allowed_interfaces: vec!["wlan1".into()],
        },
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.primary_uplink, PrimaryUplinkKind::Wireless);
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert!(assessment.eligible_nic_ids.is_empty());
    assert!(!assessment.can_connect());
    assert_eq!(assessment.interfaces[0].role, WifiNicRole::UplinkProtected);
    assert!(assessment.transport_capability(None).is_none());
}

#[test]
fn wired_uplink_plus_unconnected_secondary_wifi_is_ready() {
    let mut secondary = sample_nic("wlan1");
    secondary.if_index = Some(6);

    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        protected_nic_ids: vec!["eth0".into()],
        protected_if_indices: vec![1],
        ..Default::default()
    };
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![secondary],
        &hint,
        &WifiUplinkPolicy::default(),
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.primary_uplink, PrimaryUplinkKind::Wired);
    assert_eq!(assessment.host_status, WifiDirectHostStatus::Ready);
    assert_eq!(assessment.eligible_nic_ids, vec!["wlan1"]);
    assert_eq!(assessment.interfaces[0].role, WifiNicRole::Eligible);

    let cap = assessment.transport_capability(None).unwrap();
    assert_eq!(cap.max_concurrent, Some(1));
    assert_eq!(cap.adapters.len(), 1);
    assert_eq!(cap.adapters[0].adapter_id, "wifi:wlan1");
    assert_eq!(cap.adapters[0].max_concurrent, Some(1));
}

#[test]
fn wired_uplink_without_wifi_nic_reports_no_dedicated_nic() {
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        protected_nic_ids: vec!["eth0".into()],
        ..Default::default()
    };
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        Vec::new(),
        &hint,
        &WifiUplinkPolicy::default(),
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.host_status, WifiDirectHostStatus::NoDedicatedNic);
    assert!(assessment.eligible_nic_ids.is_empty());
    assert!(assessment.transport_capability(None).is_none());
}

#[test]
fn unknown_uplink_fails_closed_even_when_idle_wifi_nic_exists() {
    let secondary = sample_nic("wlan1");
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Unknown,
        vec![secondary],
        &UplinkHint::default(),
        &WifiUplinkPolicy {
            allowed_interfaces: vec!["wlan1".into()],
        },
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.primary_uplink, PrimaryUplinkKind::Unknown);
    assert_eq!(assessment.host_status, WifiDirectHostStatus::UplinkUnknown);
    assert!(assessment.eligible_nic_ids.is_empty());
    assert!(!assessment.can_connect());
    assert!(assessment.transport_capability(None).is_none());
}

#[test]
fn wired_hint_matching_wifi_local_ip_overrides_to_wireless_disabled() {
    let mut wlan0 = sample_nic("wlan0");
    wlan0.link_state = WifiLinkState::Connected;
    wlan0.ipv4_addrs = vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)];
    let wlan1 = sample_nic("wlan1");

    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        ..Default::default()
    };
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![wlan0, wlan1],
        &hint,
        &WifiUplinkPolicy::default(),
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.primary_uplink, PrimaryUplinkKind::Wireless);
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::WirelessUplinkDisabled
    );
    assert!(assessment.eligible_nic_ids.is_empty());
}

#[test]
fn user_connected_secondary_wifi_is_not_preempted_unless_explicitly_allowed() {
    let mut secondary = sample_nic("wlan1");
    secondary.link_state = WifiLinkState::Connected;
    secondary.current_ssid = None;

    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        protected_nic_ids: vec!["eth0".into()],
        ..Default::default()
    };

    let blocked = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![secondary.clone()],
        &hint,
        &WifiUplinkPolicy::default(),
        &HashSet::new(),
        false,
    );
    assert_eq!(blocked.host_status, WifiDirectHostStatus::UserWifiBusy);
    assert!(blocked.eligible_nic_ids.is_empty());
    assert_eq!(blocked.interfaces[0].role, WifiNicRole::BusyUserWifi);

    let allowed = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![secondary.clone()],
        &hint,
        &WifiUplinkPolicy {
            allowed_interfaces: vec!["wifi:wlan1".into()],
        },
        &HashSet::new(),
        false,
    );
    assert_eq!(allowed.host_status, WifiDirectHostStatus::Ready);
    assert_eq!(allowed.eligible_nic_ids, vec!["wlan1"]);
    assert_eq!(allowed.interfaces[0].role, WifiNicRole::Eligible);

    let mut managed = HashSet::new();
    managed.insert("wlan1".to_owned());
    let self_managed = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![secondary],
        &hint,
        &WifiUplinkPolicy::default(),
        &managed,
        false,
    );
    assert_eq!(self_managed.host_status, WifiDirectHostStatus::Ready);
    assert_eq!(self_managed.eligible_nic_ids, vec!["wlan1"]);
}

#[test]
fn location_permission_denied_still_exposes_eligible_nics_for_direct_connect() {
    let secondary = sample_nic("wlan1");
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![secondary],
        &UplinkHint::default(),
        &WifiUplinkPolicy::default(),
        &HashSet::new(),
        true,
    );
    assert_eq!(
        assessment.host_status,
        WifiDirectHostStatus::LocationPermissionDenied
    );
    assert!(assessment.can_connect());
    assert_eq!(assessment.eligible_nic_ids, vec!["wlan1"]);
    assert!(assessment.transport_capability(None).is_some());
}

#[test]
fn virtual_adapters_are_ignored() {
    let mut virt = sample_nic("wlan-virt");
    virt.display_name = "Microsoft Wi-Fi Direct Virtual Adapter #2".into();
    let assessment = assess_interfaces(
        true,
        PrimaryUplinkKind::Wired,
        vec![virt],
        &UplinkHint::default(),
        &WifiUplinkPolicy::default(),
        &HashSet::new(),
        false,
    );
    assert_eq!(assessment.host_status, WifiDirectHostStatus::NoDedicatedNic);
    assert_eq!(assessment.interfaces[0].role, WifiNicRole::VirtualIgnored);
}

#[test]
fn subnet_conflict_distinguishes_overlap_warning_and_exact_ip_collision() {
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(198, 51, 100, 10)),
        uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 10), 24)],
        ..Default::default()
    };
    let make_lease = |ip| WifiLease {
        nic_id: "wlan1".into(),
        interface_name: Some("wlan1".into()),
        if_index: Some(11),
        ssid: "Brother VC-500W 1234".into(),
        bssid: None,
        local_ip: ip,
        prefix_len: 24,
        dhcp_server_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
        gateway_ip: None,
        mock_endpoints: None,
    };

    assert_eq!(
        check_lease_conflict(&make_lease(Ipv4Addr::new(203, 0, 113, 25)), &hint),
        SubnetConflictCheck::Clear
    );
    assert_eq!(
        check_lease_conflict(&make_lease(Ipv4Addr::new(198, 51, 100, 42)), &hint),
        SubnetConflictCheck::OverlappingSubnetWarning
    );
    assert_eq!(
        check_lease_conflict(&make_lease(Ipv4Addr::new(198, 51, 100, 10)), &hint),
        SubnetConflictCheck::ExactLocalIpConflict
    );
    assert_eq!(
        check_lease_conflict(&make_lease(Ipv4Addr::LOCALHOST), &hint),
        SubnetConflictCheck::Clear
    );
}

#[test]
fn wifi_direct_config_loads_json_and_validates_bounds() {
    let dir = std::env::temp_dir().join(format!("lp-agent-wd-cfg-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join(CONFIG_FILE_NAME),
        r#"{"wifi_idle_timeout_secs": 120, "wifi_scan_interval_secs": 45, "wifi_direct_interfaces": ["wlan1", "wlan2"]}"#,
    )
    .unwrap();

    let cfg = WifiDirectConfig::from_config_file(&dir).unwrap();
    assert_eq!(cfg.idle_timeout, Duration::from_secs(120));
    assert_eq!(cfg.scan_interval, Duration::from_secs(45));
    assert_eq!(
        cfg.uplink_policy.allowed_interfaces,
        vec!["wlan1".to_owned(), "wlan2".to_owned()]
    );

    fs::write(
        dir.join(CONFIG_FILE_NAME),
        r#"{"wifi_idle_timeout_secs": 5}"#,
    )
    .unwrap();
    assert!(WifiDirectConfig::from_config_file(&dir).is_err());

    let _ = fs::remove_dir_all(&dir);
}
