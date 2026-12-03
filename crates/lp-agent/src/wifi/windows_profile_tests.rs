use super::*;

#[test]
fn builds_wpa2_temporary_profile_xml_with_xml_escaping_and_redacted_debug() {
    let secret = SecretPassphrase::new("p&w<1>\"'test");
    let profile =
        build_temporary_profile_xml("DIRECT-123&<A>", WifiSecurityKind::Wpa2Psk, Some(&secret))
            .unwrap();

    let xml = profile.as_str();
    assert!(xml.contains(&format!("xmlns=\"{WLAN_PROFILE_V1_NS}\"")));
    assert!(xml.contains("<hex>4449524543542D313233263C413E</hex>"));
    assert!(xml.contains("<name>DIRECT-123&amp;&lt;A&gt;</name>"));
    assert!(xml.contains("<nonBroadcast>true</nonBroadcast>"));
    assert!(xml.contains("<connectionType>ESS</connectionType>"));
    assert!(xml.contains("<connectionMode>manual</connectionMode>"));
    assert!(xml.contains("<autoSwitch>false</autoSwitch>"));
    assert!(xml.contains("<authentication>WPA2PSK</authentication>"));
    assert!(xml.contains("<encryption>AES</encryption>"));
    assert!(xml.contains("<useOneX>false</useOneX>"));
    assert!(xml.contains("<keyType>passPhrase</keyType>"));
    assert!(xml.contains("<protected>false</protected>"));
    assert!(xml.contains("<keyMaterial>p&amp;w&lt;1&gt;&quot;&apos;test</keyMaterial>"));

    let dbg = format!("{profile:?}");
    assert!(dbg.contains("[REDACTED]"));
    assert!(!dbg.contains("p&amp;w"));
    assert!(!dbg.contains("p&w"));
}

#[test]
fn builds_open_temporary_profile_xml_without_shared_key() {
    let profile =
        build_temporary_profile_xml("Brother VC-500W 1234", WifiSecurityKind::Open, None).unwrap();
    let xml = profile.as_str();
    assert!(xml.contains("<authentication>open</authentication>"));
    assert!(xml.contains("<encryption>none</encryption>"));
    assert!(!xml.contains("<sharedKey>"));
    assert!(!xml.contains("<keyMaterial>"));
    assert!(xml.contains("<connectionMode>manual</connectionMode>"));
    assert!(xml.contains("<autoSwitch>false</autoSwitch>"));
}

#[test]
fn builds_network_key_for_64_hex_wpa2_psk_and_rejects_invalid_inputs() {
    let hex_key = SecretPassphrase::new("0123456789abcdef".repeat(4));
    let profile = build_temporary_profile_xml(
        "DIRECT-12345_QL-810W",
        WifiSecurityKind::Wpa2Psk,
        Some(&hex_key),
    )
    .unwrap();
    assert!(profile.as_str().contains("<keyType>networkKey</keyType>"));

    // Missing password on WPA2 returns CredentialRequired.
    assert_eq!(
        build_temporary_profile_xml("DIRECT-12345_QL-810W", WifiSecurityKind::Wpa2Psk, None)
            .unwrap_err(),
        WifiError::CredentialRequired
    );

    // Short WPA2 passphrase (<8 chars) is rejected as AuthFailed.
    let short_pw = SecretPassphrase::new("1234567");
    assert!(matches!(
        build_temporary_profile_xml(
            "DIRECT-12345_QL-810W",
            WifiSecurityKind::Wpa2Psk,
            Some(&short_pw),
        ),
        Err(WifiError::AuthFailed(_))
    ));

    // Empty or >32-byte SSID rejected.
    assert!(build_temporary_profile_xml("", WifiSecurityKind::Open, None).is_err());
    assert!(build_temporary_profile_xml(&"A".repeat(33), WifiSecurityKind::Open, None).is_err());
}

#[test]
fn maps_wlan_reason_codes_to_expected_wifi_errors() {
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_KEY_MISMATCH, "TEST", None),
        WifiError::AuthFailed(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_MSMSEC_PSK_MISMATCH_SUSPECTED, "TEST", None),
        WifiError::AuthFailed(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_MSMSEC_KEY_START_TIMEOUT, "TEST", None),
        WifiError::AuthFailed(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_SECURITY_FAILURE, "TEST", None),
        WifiError::AuthFailed(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_NOT_VISIBLE, "TEST-AP", None),
        WifiError::SsidNotFound(ref msg) if msg.contains("TEST-AP")
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_NETWORK_NOT_AVAILABLE, "TEST-AP", None),
        WifiError::SsidNotFound(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_ASSOCIATION_TIMEOUT, "TEST-AP", None),
        WifiError::Timeout(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_GP_DENIED, "TEST-AP", Some("Group Policy")),
        WifiError::PermissionDenied(ref msg) if msg.contains("Group Policy")
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_USER_CANCELLED, "TEST-AP", None),
        WifiError::Disconnected(_)
    ));
    assert!(matches!(
        map_wlan_reason_code(WLAN_REASON_MSMSEC_CANCELLED, "TEST-AP", None),
        WifiError::Disconnected(_)
    ));
}

#[test]
fn maps_win32_wlan_errors_distinguishing_scan_location_denial() {
    assert!(matches!(
        map_win32_wlan_error(WIN32_ERROR_ACCESS_DENIED, WlanErrorOp::Scan, "nic"),
        WifiError::LocationPermissionDenied(_)
    ));
    assert!(matches!(
        map_win32_wlan_error(
            WIN32_ERROR_ACCESS_DENIED,
            WlanErrorOp::GetAvailableNetworks,
            "nic"
        ),
        WifiError::LocationPermissionDenied(_)
    ));
    assert!(matches!(
        map_win32_wlan_error(WIN32_ERROR_ACCESS_DENIED, WlanErrorOp::GetBssList, "nic"),
        WifiError::LocationPermissionDenied(_)
    ));
    assert!(matches!(
        map_win32_wlan_error(WIN32_ERROR_ACCESS_DENIED, WlanErrorOp::Connect, "nic"),
        WifiError::PermissionDenied(_)
    ));
    assert!(matches!(
        map_win32_wlan_error(WIN32_ERROR_NOT_FOUND, WlanErrorOp::Connect, "nic"),
        WifiError::NicNotFound(_)
    ));
}

#[test]
fn parses_and_formats_guids_and_bssids_canonically() {
    let parsed = parse_guid("wifi:a1b2c3d4-e5f6-1122-3344-5566778899aa").unwrap();
    assert_eq!(
        format_guid(parsed),
        "{A1B2C3D4-E5F6-1122-3344-5566778899AA}"
    );
    assert_eq!(
        parse_guid("{A1B2C3D4-E5F6-1122-3344-5566778899AA}"),
        Some(parsed)
    );
    assert!(parse_guid("not-a-guid").is_none());

    let mac = parse_bssid("02-00-00-aa-bb-cc").unwrap();
    assert_eq!(format_bssid(mac), "02:00:00:AA:BB:CC");
    assert_eq!(parse_bssid("020000AABBCC"), Some(mac));
    assert!(parse_bssid("invalid").is_none());
}

#[test]
fn translates_dot11_security_and_interface_states() {
    assert_eq!(
        map_dot11_security(false, DOT11_AUTH_RSNA_PSK),
        WifiSecurityKind::Open
    );
    assert_eq!(
        map_dot11_security(true, DOT11_AUTH_OPEN),
        WifiSecurityKind::Open
    );
    assert_eq!(
        map_dot11_security(true, DOT11_AUTH_RSNA_PSK),
        WifiSecurityKind::Wpa2Psk
    );
    assert_eq!(map_dot11_security(true, 99), WifiSecurityKind::Unknown);

    assert_eq!(
        map_wlan_interface_state(WLAN_STATE_CONNECTED),
        WifiLinkState::Connected
    );
    assert_eq!(
        map_wlan_interface_state(WLAN_STATE_AUTHENTICATING),
        WifiLinkState::Connecting
    );
    assert_eq!(
        map_wlan_interface_state(WLAN_STATE_DISCONNECTED),
        WifiLinkState::Disconnected
    );
    assert_eq!(
        map_wlan_interface_state(WLAN_STATE_NOT_READY),
        WifiLinkState::Unavailable
    );
}
