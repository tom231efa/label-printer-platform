use super::*;

fn reported(
    transport: TransportKind,
    device_key: &str,
    adapter: &str,
    model: &str,
    serial: Option<&str>,
) -> ReportedDevice {
    ReportedDevice {
        device_key: device_key.into(),
        transport,
        online: true,
        vid: (transport == TransportKind::Usb).then_some(0x04F9),
        pid: (transport == TransportKind::Usb).then_some(0x209D),
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: serial.map(str::to_owned),
        port_path: None,
        adapter_id: None,
        location_warning: None,
        manufacturer: Some(if adapter == "brother_raster" {
            "Brother".into()
        } else {
            "Epson".into()
        }),
        model: Some(model.into()),
        adapter: Some(adapter.into()),
        protocol_family: None,
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    }
}

#[test]
fn extract_usb_serial_accepts_standard_sn_key_only() {
    assert_eq!(
        extract_usb_device_key_serial("04f9-209d-sn-000ABC123"),
        Some("000ABC123")
    );
    assert_eq!(extract_usb_device_key_serial("04b8-0705-path-1.2.3"), None);
    assert_eq!(extract_usb_device_key_serial("020000AABBCC"), None);
    assert_eq!(extract_usb_device_key_serial("04f9-209d-sn-"), None);
}

#[test]
fn dual_channel_match_requires_confirmed_same_model_opposite_transport_and_serial() {
    let usb = reported(
        TransportKind::Usb,
        "04f9-209d-sn-000SN42",
        "brother_raster",
        "PT-P710BT",
        Some("000SN42"),
    );
    let bt_same = reported(
        TransportKind::BtClassic,
        "020000000001",
        "brother_raster",
        "PT-P710BT",
        Some("sn42"),
    );
    assert!(devices_match_same_printer(&usb, &bt_same));
    assert!(devices_match_same_printer(&bt_same, &usb));

    let bt_no_sn = reported(
        TransportKind::BtClassic,
        "020000000002",
        "brother_raster",
        "PT-P710BT",
        None,
    );
    assert!(!devices_match_same_printer(&usb, &bt_no_sn));

    let bt_diff_sn = reported(
        TransportKind::BtClassic,
        "020000000003",
        "brother_raster",
        "PT-P710BT",
        Some("SN99"),
    );
    assert!(!devices_match_same_printer(&usb, &bt_diff_sn));

    let usb2 = reported(
        TransportKind::Usb,
        "04f9-209d-sn-SN42",
        "brother_raster",
        "PT-P710BT",
        Some("SN42"),
    );
    assert!(!devices_match_same_printer(&usb, &usb2));

    let bt_other_model = reported(
        TransportKind::BtClassic,
        "020000000004",
        "brother_raster",
        "PT-P910BT",
        Some("SN42"),
    );
    assert!(!devices_match_same_printer(&usb, &bt_other_model));

    let mut bt_cand = bt_same;
    bt_cand.identification_confidence = IdentificationConfidence::Candidate;
    assert!(!devices_match_same_printer(&usb, &bt_cand));
}

#[test]
fn channel_selection_prefers_usb_falls_back_to_bt_and_respects_active_pin() {
    let primary = AgentEndpoint::new("ag_1", TransportKind::Usb, "04f9-209d-sn-1").unwrap();
    let both_online = vec![
        PrinterChannelView {
            transport: TransportKind::Usb,
            device_key: "04f9-209d-sn-1".into(),
            online: true,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::BtClassic,
            device_key: "020000000001".into(),
            online: true,
            active: false,
        },
    ];
    assert_eq!(
        select_active_channel(&both_online, None, &primary),
        ChannelKey::new(TransportKind::Usb, "04f9-209d-sn-1")
    );

    let usb_offline = vec![
        PrinterChannelView {
            transport: TransportKind::Usb,
            device_key: "04f9-209d-sn-1".into(),
            online: false,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::BtClassic,
            device_key: "020000000001".into(),
            online: true,
            active: false,
        },
    ];
    assert_eq!(
        select_active_channel(&usb_offline, None, &primary),
        ChannelKey::new(TransportKind::BtClassic, "020000000001")
    );

    let pin_usb = ChannelKey::new(TransportKind::Usb, "04f9-209d-sn-1");
    assert_eq!(
        select_active_channel(&usb_offline, Some(&pin_usb), &primary),
        pin_usb
    );
    let pin_bt = ChannelKey::new(TransportKind::BtClassic, "020000000001");
    assert_eq!(
        select_active_channel(&both_online, Some(&pin_bt), &primary),
        pin_bt
    );

    // Three-way priority: USB > BtClassic > BLE, respecting active BLE pin mid-job.
    let all_three_ble_only_online = vec![
        PrinterChannelView {
            transport: TransportKind::Usb,
            device_key: "04b8-0705-sn-1".into(),
            online: false,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::BtClassic,
            device_key: "020000000001".into(),
            online: false,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::Ble,
            device_key: "020000000002".into(),
            online: true,
            active: false,
        },
    ];
    assert_eq!(
        select_active_channel(&all_three_ble_only_online, None, &primary),
        ChannelKey::new(TransportKind::Ble, "020000000002")
    );
    let all_three_online = vec![
        PrinterChannelView {
            transport: TransportKind::Usb,
            device_key: "04b8-0705-sn-1".into(),
            online: false,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::BtClassic,
            device_key: "020000000001".into(),
            online: true,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::Ble,
            device_key: "020000000002".into(),
            online: true,
            active: false,
        },
    ];
    assert_eq!(
        select_active_channel(&all_three_online, None, &primary),
        ChannelKey::new(TransportKind::BtClassic, "020000000001")
    );
    let pin_ble = ChannelKey::new(TransportKind::Ble, "020000000002");
    assert_eq!(
        select_active_channel(&all_three_online, Some(&pin_ble), &primary),
        pin_ble
    );

    // Four-way priority (D4): USB > BtClassic > WifiDirect > Ble, respecting active pin.
    let wd_and_ble = vec![
        PrinterChannelView {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-1".into(),
            online: false,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::BtClassic,
            device_key: "020000000001".into(),
            online: false,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::WifiDirect,
            device_key: "020000000003".into(),
            online: true,
            active: false,
        },
        PrinterChannelView {
            transport: TransportKind::Ble,
            device_key: "020000000002".into(),
            online: true,
            active: false,
        },
    ];
    assert_eq!(
        select_active_channel(&wd_and_ble, None, &primary),
        ChannelKey::new(TransportKind::WifiDirect, "020000000003")
    );
    let mut bt_and_wd = wd_and_ble.clone();
    bt_and_wd[1].online = true;
    assert_eq!(
        select_active_channel(&bt_and_wd, None, &primary),
        ChannelKey::new(TransportKind::BtClassic, "020000000001")
    );
    let pin_wd = ChannelKey::new(TransportKind::WifiDirect, "020000000003");
    assert_eq!(
        select_active_channel(&bt_and_wd, Some(&pin_wd), &primary),
        pin_wd
    );
}

#[test]
fn wifi_direct_auto_merge_requires_full_serial_and_supports_usb_or_bt_peers() {
    let usb_ql = reported(
        TransportKind::Usb,
        "04f9-209d-sn-000QL820SN",
        "brother_ql",
        "QL-820NWB",
        Some("000QL820SN"),
    );
    let wd_ql = reported(
        TransportKind::WifiDirect,
        "020000112233",
        "brother_ql",
        "QL-820NWB",
        Some("ql820sn"),
    );
    let bt_ql = reported(
        TransportKind::BtClassic,
        "020000112244",
        "brother_ql",
        "QL-820NWB",
        Some("QL820SN"),
    );
    assert!(devices_match_same_printer(&usb_ql, &wd_ql));
    assert!(devices_match_same_printer(&bt_ql, &wd_ql));

    // Epson Simple AP without full hardware serial must never auto-merge.
    let usb_epson = reported(
        TransportKind::Usb,
        "04b8-0705-sn-EPSZ5000",
        "epson_labelworks",
        "LW-Z5000",
        Some("EPSZ5000"),
    );
    let wd_epson_no_sn = reported(
        TransportKind::WifiDirect,
        "020000112255",
        "epson_labelworks",
        "LW-Z5000",
        None,
    );
    assert!(!devices_match_same_printer(&usb_epson, &wd_epson_no_sn));
}
