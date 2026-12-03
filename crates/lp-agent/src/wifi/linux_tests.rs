use super::{
    dbus::timeout_error_for_state,
    nm::{
        NM_802_11_AP_FLAGS_PRIVACY, NM_802_11_AP_SEC_KEY_MGMT_PSK, NM_802_11_MODE_ADHOC,
        NM_802_11_MODE_MESH, NM_ACTIVE_CONNECTION_STATE_REASON_CONNECT_TIMEOUT,
        NM_ACTIVE_CONNECTION_STATE_REASON_DEVICE_DISCONNECTED,
        NM_ACTIVE_CONNECTION_STATE_REASON_IP_CONFIG_INVALID,
        NM_ACTIVE_CONNECTION_STATE_REASON_LOGIN_FAILED,
        NM_ACTIVE_CONNECTION_STATE_REASON_NO_SECRETS, NM_AUTH_RETRIES_ONCE,
        NM_CONNECTION_ID_PREFIX, NM_DEVICE_STATE_ACTIVATED, NM_DEVICE_STATE_CONFIG,
        NM_DEVICE_STATE_DEACTIVATING, NM_DEVICE_STATE_DISCONNECTED, NM_DEVICE_STATE_FAILED,
        NM_DEVICE_STATE_IP_CHECK, NM_DEVICE_STATE_IP_CONFIG, NM_DEVICE_STATE_NEED_AUTH,
        NM_DEVICE_STATE_PREPARE, NM_DEVICE_STATE_REASON_DHCP_FAILED,
        NM_DEVICE_STATE_REASON_IP_ADDRESS_DUPLICATE, NM_DEVICE_STATE_REASON_IP_CONFIG_UNAVAILABLE,
        NM_DEVICE_STATE_REASON_NO_SECRETS, NM_DEVICE_STATE_REASON_REMOVED,
        NM_DEVICE_STATE_REASON_SSID_NOT_FOUND, NM_DEVICE_STATE_REASON_SUPPLICANT_DISCONNECT,
        NM_DEVICE_STATE_REASON_SUPPLICANT_TIMEOUT, NM_DEVICE_STATE_UNAVAILABLE,
        NM_DEVICE_STATE_UNMANAGED, NM_SETTING_SECRET_FLAG_NONE,
        NM_SETTINGS_CONNECTION_FLAG_UNSAVED, NM_SETTINGS_CONNECTION_FLAG_VOLATILE,
        NM_WIFI_DIRECT_ROUTE_METRIC, build_add_and_activate_options, build_connection_id,
        build_volatile_connection_settings, deduplicate_and_sort_aps, device_is_primary_uplink,
        is_agent_leftover_settings_profile, is_agent_managed_connection_id,
        is_scan_rate_limited_error, is_valid_object_path, map_active_connection_reason,
        map_ap_security, map_device_state, map_device_state_reason, map_nm_dbus_error,
        normalize_mac_str, parse_dhcp4_options, parse_ip4_config, parse_mac_bytes,
        parse_scanned_ap, prop_bool, prop_bytes, prop_str, prop_u32,
    },
    test_owned_variant as ov,
};
use crate::wifi::{
    Ipv4Cidr, UplinkHint, WifiError, WifiLinkState, default_wifi_backend, wifi_direct_supported,
};
use lp_agent_proto::{
    ErrorCode, ScannedWifiAp, SecretPassphrase, WifiDirectHostStatus, WifiSecurityKind,
};
use std::{
    collections::{HashMap, HashSet},
    net::Ipv4Addr,
};
use zbus::{
    OwnedVariant, Variant,
    wire::{LE, serialized::Context, to_bytes},
};

#[test]
fn volatile_wpa2_connection_settings_fields_and_dbus_wire_encoding() {
    let pw = SecretPassphrase::new("synthetic-test-psk-01");
    let conn_id = build_connection_id("wlan1", "12345678-abcd-ef00");
    assert_eq!(conn_id, "lp-agent-wd-wlan1-12345678");
    assert!(is_agent_managed_connection_id(&conn_id));

    let settings = build_volatile_connection_settings(
        "wlan1",
        "DIRECT-12345_QL-810W",
        Some("02:00:00:11:22:33"),
        WifiSecurityKind::Wpa2Psk,
        Some(&pw),
        &conn_id,
        "12345678-1234-4123-8123-123456789abc",
    )
    .expect("valid WPA2 volatile settings");

    let conn = settings.get("connection").expect("connection section");
    assert_eq!(prop_str(conn, "id").as_deref(), Some(conn_id.as_str()));
    assert_eq!(prop_str(conn, "type").as_deref(), Some("802-11-wireless"));
    assert_eq!(prop_str(conn, "interface-name").as_deref(), Some("wlan1"));
    assert_eq!(prop_bool(conn, "autoconnect"), Some(false));
    assert_eq!(
        i32::try_from(conn.get("auth-retries").unwrap().clone()).unwrap(),
        NM_AUTH_RETRIES_ONCE
    );
    // Headless system service accounts have no interactive logind session, so `permissions` must
    // remain unset.
    assert!(!conn.contains_key("permissions"));

    let wifi = settings.get("802-11-wireless").expect("wireless section");
    assert_eq!(
        prop_bytes(wifi, "ssid").as_deref(),
        Some(b"DIRECT-12345_QL-810W".as_slice())
    );
    assert_eq!(prop_str(wifi, "mode").as_deref(), Some("infrastructure"));
    assert_eq!(
        prop_bytes(wifi, "bssid").as_deref(),
        Some([0x02, 0x00, 0x00, 0x11, 0x22, 0x33].as_slice())
    );

    let sec = settings
        .get("802-11-wireless-security")
        .expect("security section");
    assert_eq!(prop_str(sec, "key-mgmt").as_deref(), Some("wpa-psk"));
    assert_eq!(
        prop_str(sec, "psk").as_deref(),
        Some("synthetic-test-psk-01")
    );
    assert_eq!(
        prop_u32(sec, "psk-flags"),
        Some(NM_SETTING_SECRET_FLAG_NONE)
    );

    let ipv4 = settings.get("ipv4").expect("ipv4 section");
    assert_eq!(prop_str(ipv4, "method").as_deref(), Some("auto"));
    assert_eq!(prop_bool(ipv4, "never-default"), Some(true));
    assert_eq!(prop_bool(ipv4, "ignore-auto-dns"), Some(true));
    assert_eq!(prop_bool(ipv4, "ignore-auto-routes"), Some(true));
    assert_eq!(prop_bool(ipv4, "may-fail"), Some(false));
    assert_eq!(
        i64::try_from(ipv4.get("route-metric").unwrap().clone()).unwrap(),
        NM_WIFI_DIRECT_ROUTE_METRIC
    );

    let ipv6 = settings.get("ipv6").expect("ipv6 section");
    assert_eq!(prop_str(ipv6, "method").as_deref(), Some("disabled"));

    // Verify both settings (`a{sa{sv}}`) and options (`a{sv}`) serialize cleanly on D-Bus wire.
    let options = build_add_and_activate_options();
    assert_eq!(prop_str(&options, "persist").as_deref(), Some("volatile"));
    assert_eq!(
        prop_str(&options, "bind-activation").as_deref(),
        Some("dbus-client")
    );
    assert_eq!(options.len(), 2);

    let ctxt = Context::new(LE, 0);
    let wire_settings = to_bytes(ctxt, &settings).expect("serialize settings a{sa{sv}}");
    assert!(!wire_settings.is_empty());
    let wire_options = to_bytes(ctxt, &options).expect("serialize options a{sv}");
    assert!(!wire_options.is_empty());
}

#[test]
fn volatile_open_and_validation_edge_cases() {
    let open = build_volatile_connection_settings(
        "wlp2s0",
        "Brother VC-500W 1234",
        None,
        WifiSecurityKind::Open,
        None,
        "lp-agent-wd-wlp2s0-a1b2c3d4",
        "12345678-1234-4123-8123-123456789abc",
    )
    .expect("open SoftAP settings");
    assert!(!open.contains_key("802-11-wireless-security"));
    assert!(!open["802-11-wireless"].contains_key("bssid"));
    assert_eq!(prop_bool(&open["ipv4"], "never-default"), Some(true));
    assert_eq!(prop_bool(&open["ipv4"], "ignore-auto-dns"), Some(true));

    // Unknown security with passphrase enables wpa-psk; without passphrase omits security section.
    let pw = SecretPassphrase::new("synthetic-test-psk-02");
    let unknown_with_pw = build_volatile_connection_settings(
        "wlan1",
        "CustomPrinterAP",
        None,
        WifiSecurityKind::Unknown,
        Some(&pw),
        "lp-agent-wd-wlan1-0001",
        "12345678-1234-4123-8123-123456789abc",
    )
    .unwrap();
    assert!(unknown_with_pw.contains_key("802-11-wireless-security"));

    let unknown_no_pw = build_volatile_connection_settings(
        "wlan1",
        "CustomPrinterAP",
        None,
        WifiSecurityKind::Unknown,
        None,
        "lp-agent-wd-wlan1-0002",
        "12345678-1234-4123-8123-123456789abc",
    )
    .unwrap();
    assert!(!unknown_no_pw.contains_key("802-11-wireless-security"));

    // WPA2-PSK without passphrase fails locally before touching D-Bus.
    assert_eq!(
        build_volatile_connection_settings(
            "wlan1",
            "DIRECT-12345_QL-810W",
            None,
            WifiSecurityKind::Wpa2Psk,
            None,
            "lp-agent-wd-wlan1-0003",
            "12345678-1234-4123-8123-123456789abc",
        ),
        Err(WifiError::CredentialRequired)
    );
    let empty_pw = SecretPassphrase::new("");
    assert_eq!(
        build_volatile_connection_settings(
            "wlan1",
            "DIRECT-12345_QL-810W",
            None,
            WifiSecurityKind::Wpa2Psk,
            Some(&empty_pw),
            "lp-agent-wd-wlan1-0004",
            "12345678-1234-4123-8123-123456789abc",
        ),
        Err(WifiError::CredentialRequired)
    );

    // Invalid SSID (>32 bytes or empty) and empty NIC are rejected locally.
    assert!(matches!(
        build_volatile_connection_settings(
            "wlan1",
            "",
            None,
            WifiSecurityKind::Open,
            None,
            "lp-agent-wd-wlan1-0005",
            "uuid",
        ),
        Err(WifiError::Io(_))
    ));
    let long_ssid = "A".repeat(33);
    assert!(matches!(
        build_volatile_connection_settings(
            "wlan1",
            &long_ssid,
            None,
            WifiSecurityKind::Open,
            None,
            "lp-agent-wd-wlan1-0006",
            "uuid",
        ),
        Err(WifiError::Io(_))
    ));
    assert!(matches!(
        build_volatile_connection_settings(
            "  ",
            "Brother VC-500W 1234",
            None,
            WifiSecurityKind::Open,
            None,
            "lp-agent-wd-0007",
            "uuid",
        ),
        Err(WifiError::NicNotFound(_))
    ));
}

#[test]
fn leftover_profile_guard_only_matches_in_memory_agent_profiles() {
    assert!(is_agent_leftover_settings_profile(
        &format!("{NM_CONNECTION_ID_PREFIX}wlan1-abcdef12"),
        true,
        NM_SETTINGS_CONNECTION_FLAG_UNSAVED | NM_SETTINGS_CONNECTION_FLAG_VOLATILE,
        "",
    ));
    assert!(is_agent_leftover_settings_profile(
        &format!("{NM_CONNECTION_ID_PREFIX}wlan1-abcdef12"),
        false,
        NM_SETTINGS_CONNECTION_FLAG_VOLATILE,
        "",
    ));
    // Disk-backed profiles must NEVER be deleted even if they share the prefix.
    assert!(!is_agent_leftover_settings_profile(
        &format!("{NM_CONNECTION_ID_PREFIX}manual"),
        true,
        NM_SETTINGS_CONNECTION_FLAG_UNSAVED,
        "/etc/NetworkManager/system-connections/custom.nmconnection",
    ));
    // User profiles without the agent prefix must NEVER be touched.
    assert!(!is_agent_leftover_settings_profile(
        "OfficeWiFi",
        true,
        NM_SETTINGS_CONNECTION_FLAG_VOLATILE,
        "",
    ));
    assert!(!is_valid_object_path(None));
    assert!(!is_valid_object_path(Some("")));
    assert!(!is_valid_object_path(Some("/")));
    assert!(is_valid_object_path(Some(
        "/org/freedesktop/NetworkManager/ActiveConnection/3"
    )));
}

#[test]
fn device_state_and_primary_uplink_protection_rules() {
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_DISCONNECTED, true, true),
        (WifiLinkState::Disconnected, true)
    );
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_ACTIVATED, true, true),
        (WifiLinkState::Connected, true)
    );
    for connecting in [
        NM_DEVICE_STATE_PREPARE,
        NM_DEVICE_STATE_CONFIG,
        NM_DEVICE_STATE_NEED_AUTH,
        NM_DEVICE_STATE_IP_CONFIG,
        NM_DEVICE_STATE_IP_CHECK,
    ] {
        assert_eq!(
            map_device_state(connecting, true, true),
            (WifiLinkState::Connecting, true)
        );
    }
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_DEACTIVATING, true, true),
        (WifiLinkState::Disconnected, true)
    );
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_FAILED, true, true),
        (WifiLinkState::Disconnected, true)
    );
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_UNMANAGED, true, true),
        (WifiLinkState::Unavailable, false)
    );
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_UNAVAILABLE, true, true),
        (WifiLinkState::Unavailable, false)
    );
    // Unmanaged flag or global radio killswitch forces Unavailable / not powered.
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_DISCONNECTED, false, true),
        (WifiLinkState::Unavailable, false)
    );
    assert_eq!(
        map_device_state(NM_DEVICE_STATE_DISCONNECTED, true, false),
        (WifiLinkState::Unavailable, false)
    );

    let mut protected_paths = HashSet::new();
    protected_paths.insert("/org/freedesktop/NetworkManager/Devices/2".to_owned());
    let hint = UplinkHint {
        platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
        protected_nic_ids: vec!["eth0".into()],
        protected_if_indices: vec![7],
        uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
        ..Default::default()
    };

    // Protected by NM PrimaryConnection/Default device path.
    assert!(device_is_primary_uplink(
        "/org/freedesktop/NetworkManager/Devices/2",
        "wlan0",
        Some(4),
        &[],
        false,
        &protected_paths,
        None,
    ));
    // Protected by if_index hint.
    assert!(device_is_primary_uplink(
        "/org/freedesktop/NetworkManager/Devices/3",
        "wlan1",
        Some(7),
        &[],
        false,
        &protected_paths,
        Some(&hint),
    ));
    // Protected by matching platform local IPv4 when not agent-active.
    assert!(device_is_primary_uplink(
        "/org/freedesktop/NetworkManager/Devices/3",
        "wlan1",
        Some(8),
        &[Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
        false,
        &protected_paths,
        Some(&hint),
    ));
    // Clean secondary NIC is NOT marked primary uplink.
    assert!(!device_is_primary_uplink(
        "/org/freedesktop/NetworkManager/Devices/4",
        "wlan2",
        Some(9),
        &[Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 20), 24)],
        false,
        &protected_paths,
        Some(&hint),
    ));
}

#[test]
fn ap_parsing_security_classification_and_dedup() {
    assert_eq!(map_ap_security(0, 0, 0), WifiSecurityKind::Open);
    assert_eq!(
        map_ap_security(NM_802_11_AP_FLAGS_PRIVACY, 0, NM_802_11_AP_SEC_KEY_MGMT_PSK),
        WifiSecurityKind::Wpa2Psk
    );
    assert_eq!(
        map_ap_security(NM_802_11_AP_FLAGS_PRIVACY, NM_802_11_AP_SEC_KEY_MGMT_PSK, 0),
        WifiSecurityKind::Wpa2Psk
    );
    assert_eq!(
        map_ap_security(NM_802_11_AP_FLAGS_PRIVACY, 0, 0),
        WifiSecurityKind::Unknown
    );
    assert_eq!(
        normalize_mac_str("02-00-00-aa-bb-cc").as_deref(),
        Some("02:00:00:AA:BB:CC")
    );
    let all_zero_mac = ["00"; 6].join(":");
    assert_eq!(parse_mac_bytes(&all_zero_mac), None);
    assert_eq!(parse_mac_bytes("not-a-mac"), None);

    let mut open_props = HashMap::new();
    open_props.insert(
        "Ssid".into(),
        ov(Variant::from(b"Brother VC-500W 1234".to_vec())),
    );
    open_props.insert(
        "HwAddress".into(),
        ov(Variant::from("02:00:00:01:02:03".to_owned())),
    );
    open_props.insert("Strength".into(), OwnedVariant::from(120u8));
    open_props.insert("Flags".into(), OwnedVariant::from(0u32));
    open_props.insert("WpaFlags".into(), OwnedVariant::from(0u32));
    open_props.insert("RsnFlags".into(), OwnedVariant::from(0u32));
    let ap = parse_scanned_ap(&open_props).expect("parsed open AP");
    assert_eq!(ap.ssid, "Brother VC-500W 1234");
    assert_eq!(ap.bssid.as_deref(), Some("02:00:00:01:02:03"));
    assert_eq!(ap.signal_percent, Some(100));
    assert_eq!(ap.security, WifiSecurityKind::Open);

    // Hidden / empty SSID and Ad-hoc / mesh beacons are skipped.
    let mut hidden_props = open_props.clone();
    hidden_props.insert("Ssid".into(), ov(Variant::from(vec![0u8, 0u8])));
    assert!(parse_scanned_ap(&hidden_props).is_none());

    let mut adhoc_props = open_props.clone();
    adhoc_props.insert("Mode".into(), OwnedVariant::from(NM_802_11_MODE_ADHOC));
    assert!(parse_scanned_ap(&adhoc_props).is_none());

    let mut mesh_props = open_props;
    mesh_props.insert("Mode".into(), OwnedVariant::from(NM_802_11_MODE_MESH));
    assert!(parse_scanned_ap(&mesh_props).is_none());

    let deduped = deduplicate_and_sort_aps(vec![
        ScannedWifiAp {
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: Some("02:00:00:00:00:02".into()),
            signal_percent: Some(55),
            security: WifiSecurityKind::Unknown,
        },
        ScannedWifiAp {
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: Some("02:00:00:00:00:02".into()),
            signal_percent: Some(82),
            security: WifiSecurityKind::Wpa2Psk,
        },
        ScannedWifiAp {
            ssid: "Brother VC-500W 1234".into(),
            bssid: Some("02:00:00:00:00:01".into()),
            signal_percent: Some(90),
            security: WifiSecurityKind::Open,
        },
    ]);
    assert_eq!(deduped.len(), 2);
    assert_eq!(deduped[0].ssid, "Brother VC-500W 1234");
    assert_eq!(deduped[1].signal_percent, Some(82));
    assert_eq!(deduped[1].security, WifiSecurityKind::Wpa2Psk);
}

#[test]
fn ip4_config_and_dhcp4_options_extract_lease_and_printer_ip() {
    let mut entry1: HashMap<String, OwnedVariant> = HashMap::new();
    entry1.insert(
        "address".into(),
        ov(Variant::from("198.51.100.42".to_owned())),
    );
    entry1.insert("prefix".into(), OwnedVariant::from(24u32));

    let mut entry_zero: HashMap<String, OwnedVariant> = HashMap::new();
    entry_zero.insert("address".into(), ov(Variant::from("0.0.0.0".to_owned())));
    entry_zero.insert("prefix".into(), OwnedVariant::from(24u32));

    let mut ip4_props = HashMap::new();
    ip4_props.insert(
        "AddressData".into(),
        ov(Variant::from(vec![entry_zero, entry1])),
    );
    ip4_props.insert("Gateway".into(), ov(Variant::from(String::new())));

    let (addrs, gateway) = parse_ip4_config(&ip4_props);
    assert_eq!(
        addrs,
        vec![Ipv4Cidr::new(Ipv4Addr::new(198, 51, 100, 42), 24)]
    );
    assert_eq!(gateway, None);

    let mut dhcp_opts = HashMap::new();
    dhcp_opts.insert(
        "dhcp_server_identifier".into(),
        ov(Variant::from("198.51.100.1".to_owned())),
    );
    dhcp_opts.insert(
        "routers".into(),
        ov(Variant::from("198.51.100.1 198.51.100.2".to_owned())),
    );
    let (dhcp_server, router) = parse_dhcp4_options(&dhcp_opts);
    assert_eq!(dhcp_server, Some(Ipv4Addr::new(198, 51, 100, 1)));
    assert_eq!(router, Some(Ipv4Addr::new(198, 51, 100, 1)));
}

#[test]
fn device_reason_active_reason_and_dbus_error_mappings() {
    for reason in [
        NM_DEVICE_STATE_REASON_NO_SECRETS,
        NM_DEVICE_STATE_REASON_SUPPLICANT_DISCONNECT,
        NM_DEVICE_STATE_REASON_SUPPLICANT_TIMEOUT,
    ] {
        assert!(matches!(
            map_device_state_reason(reason, "DIRECT-12345_QL-810W"),
            WifiError::AuthFailed(_)
        ));
    }
    assert_eq!(
        map_device_state_reason(
            NM_DEVICE_STATE_REASON_SSID_NOT_FOUND,
            "DIRECT-12345_QL-810W"
        ),
        WifiError::SsidNotFound("DIRECT-12345_QL-810W".into())
    );
    assert!(matches!(
        map_device_state_reason(NM_DEVICE_STATE_REASON_DHCP_FAILED, "ap"),
        WifiError::DhcpFailed(_)
    ));
    assert!(matches!(
        map_device_state_reason(NM_DEVICE_STATE_REASON_IP_CONFIG_UNAVAILABLE, "ap"),
        WifiError::DhcpFailed(_)
    ));
    assert!(matches!(
        map_device_state_reason(NM_DEVICE_STATE_REASON_IP_ADDRESS_DUPLICATE, "ap"),
        WifiError::SubnetConflict(_)
    ));
    assert!(matches!(
        map_device_state_reason(NM_DEVICE_STATE_REASON_REMOVED, "ap"),
        WifiError::Disconnected(_)
    ));

    assert!(matches!(
        map_active_connection_reason(NM_ACTIVE_CONNECTION_STATE_REASON_NO_SECRETS, "ap"),
        WifiError::AuthFailed(_)
    ));
    assert!(matches!(
        map_active_connection_reason(NM_ACTIVE_CONNECTION_STATE_REASON_LOGIN_FAILED, "ap"),
        WifiError::AuthFailed(_)
    ));
    assert!(matches!(
        map_active_connection_reason(NM_ACTIVE_CONNECTION_STATE_REASON_IP_CONFIG_INVALID, "ap"),
        WifiError::DhcpFailed(_)
    ));
    assert!(matches!(
        map_active_connection_reason(NM_ACTIVE_CONNECTION_STATE_REASON_CONNECT_TIMEOUT, "ap"),
        WifiError::Timeout(_)
    ));
    assert!(matches!(
        map_active_connection_reason(NM_ACTIVE_CONNECTION_STATE_REASON_DEVICE_DISCONNECTED, "ap"),
        WifiError::Disconnected(_)
    ));

    // Missing NetworkManager or system bus maps cleanly to `NmUnavailable` (unsupported host state).
    for msg in [
        "org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.NetworkManager was not provided by any .service files",
        "org.freedesktop.DBus.Error.NameHasNoOwner: Could not get owner of name",
        "I/O error: No such file or directory (os error 2)",
        "Connection refused",
    ] {
        let err = map_nm_dbus_error(msg, None);
        assert!(matches!(err, WifiError::NmUnavailable(_)), "msg={msg}");
        assert_eq!(
            err.to_host_status(),
            Some(WifiDirectHostStatus::NmUnavailable)
        );
        assert_eq!(err.to_error_code(), ErrorCode::UnsupportedOperation);
    }

    let perm = map_nm_dbus_error(
        "org.freedesktop.NetworkManager.PermissionDenied: Not authorized to control networking",
        None,
    );
    assert!(matches!(perm, WifiError::PermissionDenied(_)));
    assert_eq!(
        perm.to_host_status(),
        Some(WifiDirectHostStatus::PermissionDenied)
    );
    assert_eq!(perm.to_error_code(), ErrorCode::WifiPermissionDenied);

    assert!(matches!(
        map_nm_dbus_error(
            "org.freedesktop.NetworkManager.Settings.Connection.InvalidProperty: 802-11-wireless-security.psk: property is invalid",
            Some("DIRECT-12345_QL-810W"),
        ),
        WifiError::AuthFailed(_)
    ));
    assert_eq!(
        map_nm_dbus_error(
            "org.freedesktop.NetworkManager.Device.SpecificObjectNotFound",
            Some("DIRECT-12345_QL-810W"),
        ),
        WifiError::SsidNotFound("DIRECT-12345_QL-810W".into())
    );
    assert!(matches!(
        map_nm_dbus_error("org.freedesktop.NetworkManager.UnknownDevice", None),
        WifiError::NicNotFound(_)
    ));
    assert!(is_scan_rate_limited_error(
        "org.freedesktop.NetworkManager.Device.NotAllowed: Scanning not allowed immediately following previous scan"
    ));
    assert!(!is_scan_rate_limited_error(
        "org.freedesktop.NetworkManager.PermissionDenied"
    ));
    assert!(matches!(
        timeout_error_for_state(NM_DEVICE_STATE_IP_CONFIG),
        WifiError::DhcpFailed(_)
    ));
    assert!(matches!(
        timeout_error_for_state(NM_DEVICE_STATE_CONFIG),
        WifiError::Timeout(_)
    ));
}

#[tokio::test]
async fn linux_backend_wiring_and_local_validation_do_not_touch_dbus() {
    assert!(wifi_direct_supported());
    let backend = default_wifi_backend();
    assert!(backend.is_supported());

    // Local pre-flight validation of volatile connection settings fails before any D-Bus I/O.
    assert_eq!(
        build_volatile_connection_settings(
            "wlan1",
            "DIRECT-12345_QL-810W",
            None,
            WifiSecurityKind::Wpa2Psk,
            None,
            "lp-agent-wd-wlan1-test",
            "00000000-0000-0000-0000-000000000001",
        )
        .err(),
        Some(WifiError::CredentialRequired)
    );
    assert!(matches!(
        build_volatile_connection_settings(
            "wlan1",
            "",
            None,
            WifiSecurityKind::Open,
            None,
            "lp-agent-wd-wlan1-test",
            "00000000-0000-0000-0000-000000000002",
        ),
        Err(WifiError::Io(_))
    ));
}
