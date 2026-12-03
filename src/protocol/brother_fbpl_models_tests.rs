//! Catalog integrity and per-model capability tests for all 23 Brother Series 0x43 FBPL printers.

use super::models::*;
use std::collections::HashSet;

#[test]
fn catalog_has_25_unique_series43_models() {
    assert_eq!(MODELS.len(), 25);
    let mut names = HashSet::new();
    let mut catalog_names = HashSet::new();
    let mut model_codes = HashSet::new();
    let mut usb_pids = HashSet::new();
    for spec in MODELS {
        assert!(names.insert(spec.name), "duplicate name {}", spec.name);
        assert!(
            catalog_names.insert(spec.catalog_name),
            "duplicate catalog name {}",
            spec.catalog_name
        );
        assert_eq!(spec.identifiers.series_code, FBPL_SERIES_CODE);
        assert!(
            model_codes.insert(spec.identifiers.model_code),
            "duplicate model code 0x{:02X}",
            spec.identifiers.model_code
        );
        assert_eq!(spec.identifiers.usb.vid, BROTHER_USB_VID);
        let pid = spec
            .identifiers
            .usb
            .pid
            .unwrap_or_else(|| panic!("missing USB PID for {}", spec.name));
        assert!(usb_pids.insert(pid), "duplicate FBPL USB PID 0x{pid:04X}");
        assert_eq!(spec.identifiers.identify_command, "~!T");
        assert_eq!(spec.density_range, (0, 15));
        assert_eq!(spec.default_density, 8);
        assert!(spec.supports_speed(spec.default_speed));
        assert!(spec.confirmed_width_ceiling_001mm > 0);
        if let Some(max_w) = spec.max_print_width_001mm {
            assert_eq!(spec.confirmed_width_ceiling_001mm, max_w);
        }
    }
}

#[test]
fn resolutions_and_dot_pitches_match_official_spec() {
    let mut count_203 = 0;
    let mut count_300 = 0;
    let mut count_600 = 0;
    for spec in MODELS {
        match spec.resolution_dpi {
            203 => {
                assert_eq!(spec.dots_per_mm, 8, "{}", spec.name);
                count_203 += 1;
            }
            300 => {
                assert_eq!(spec.dots_per_mm, 12, "{}", spec.name);
                count_300 += 1;
            }
            600 => {
                assert_eq!(spec.dots_per_mm, 24, "{}", spec.name);
                count_600 += 1;
            }
            other => panic!("unexpected dpi {other} for {}", spec.name),
        }
    }
    assert_eq!((count_203, count_300, count_600), (15, 9, 1));
    assert_eq!(find_model("TJ-4620TN").unwrap().resolution_dpi, 600);
    assert_eq!(find_model("TJ-6421TN").unwrap().resolution_dpi, 203);
    assert_eq!(find_model("TJ-6521TN").unwrap().resolution_dpi, 300);
}

#[test]
fn confirmed_and_unconfirmed_max_widths_match_specification() {
    let confirmed: Vec<&str> = MODELS
        .iter()
        .filter(|m| m.max_print_width_001mm.is_some())
        .map(|m| m.name)
        .collect();
    let unconfirmed: Vec<&str> = MODELS
        .iter()
        .filter(|m| m.max_print_width_001mm.is_none())
        .map(|m| m.name)
        .collect();
    assert_eq!(confirmed.len(), 15);
    assert_eq!(unconfirmed.len(), 10);
    assert_eq!(
        find_model("TD-4420TN").unwrap().max_print_width_001mm,
        Some(10800)
    );
    assert_eq!(
        find_model("TD-4520TN").unwrap().max_print_width_001mm,
        Some(10570)
    );
    assert_eq!(
        find_model("TJ-4020TN").unwrap().max_print_width_001mm,
        Some(10700)
    );
    assert_eq!(
        find_model("TJ-4420TN").unwrap().max_print_width_001mm,
        Some(10400)
    );
    for name in [
        "RJ-2035B",
        "RJ-2055WB",
        "RJ-3035B",
        "RJ-3055WB",
        "TJ-4021TN",
        "TJ-4021TNR",
        "TJ-4121TNR",
        "TJ-4520TN",
        "TJ-4522TN",
        "TJ-4620TN",
    ] {
        assert_eq!(
            find_model(name).unwrap().max_print_width_001mm,
            None,
            "{name}"
        );
    }
}

#[test]
fn speed_table_matches_fbpl_v14_page_13() {
    assert_eq!(FbplSpeed::from_tenths(15), Some(FbplSpeed::Ips1_5));
    assert_eq!(FbplSpeed::Ips1_5.tenths_ips(), 15);
    assert_eq!(FbplSpeed::Ips1_5.as_fbpl_str(), "1.5");
    assert_eq!(FbplSpeed::from_tenths(25), None);
    assert_eq!(FbplSpeed::from_tenths(35), None);

    let rj = find_model("RJ-2035B").unwrap();
    assert!(rj.supports_speed(FbplSpeed::Ips1));
    assert!(rj.supports_speed(FbplSpeed::Ips4));
    assert!(!rj.supports_speed(FbplSpeed::Ips5));

    let td4420 = find_model("TD-4420TN").unwrap();
    assert!(!td4420.supports_speed(FbplSpeed::Ips1));
    assert!(td4420.supports_speed(FbplSpeed::Ips1_5));
    assert!(td4420.supports_speed(FbplSpeed::Ips6));
    assert!(!td4420.supports_speed(FbplSpeed::Ips7));

    let td4650 = find_model("TD-4650TNWB").unwrap();
    assert!(td4650.supports_speed(FbplSpeed::Ips8));
    assert!(!td4650.supports_speed(FbplSpeed::Ips9));

    let tj4020 = find_model("TJ-4020TN").unwrap();
    assert!(tj4020.supports_speed(FbplSpeed::Ips1));
    assert!(tj4020.supports_speed(FbplSpeed::Ips10));
    assert!(!tj4020.supports_speed(FbplSpeed::Ips11));

    let tj4420 = find_model("TJ-4420TN").unwrap();
    assert!(!tj4420.supports_speed(FbplSpeed::Ips1_5));
    assert!(tj4420.supports_speed(FbplSpeed::Ips2));
    assert!(tj4420.supports_speed(FbplSpeed::Ips14));

    let tj4520 = find_model("TJ-4520TN").unwrap();
    assert!(tj4520.supports_speed(FbplSpeed::Ips12));
    assert!(!tj4520.supports_speed(FbplSpeed::Ips13));

    let tj4620 = find_model("TJ-4620TN").unwrap();
    assert!(tj4620.supports_speed(FbplSpeed::Ips1_5));
    assert!(tj4620.supports_speed(FbplSpeed::Ips6));
    assert!(!tj4620.supports_speed(FbplSpeed::Ips7));
}

#[test]
fn hardware_options_connections_and_appendix_a_matrix_match_official_docs() {
    let direct_only: Vec<&str> = MODELS
        .iter()
        .filter(|m| !m.hardware.thermal_transfer)
        .map(|m| m.name)
        .collect();
    assert_eq!(
        direct_only,
        vec![
            "RJ-2035B",
            "RJ-2055WB",
            "RJ-3035B",
            "RJ-3055WB",
            "TJ-4005DN"
        ]
    );

    let rfid_models: Vec<&str> = MODELS
        .iter()
        .filter(|m| m.hardware.rfid)
        .map(|m| m.name)
        .collect();
    assert_eq!(
        rfid_models,
        vec!["TD-4650TNWBR", "TD-4750TNWBR", "TJ-4021TNR", "TJ-4121TNR"]
    );

    let ble_models: Vec<&str> = MODELS
        .iter()
        .filter(|m| m.identifiers.ble.is_some())
        .map(|m| m.name)
        .collect();
    assert_eq!(ble_models.len(), 15);

    // RJ-2035B / RJ-3035B use unquoted BT MODE BT4.0 and 15s wait; Wi-Fi+BT models use quoted BT4.0 and 30s wait.
    let rj2035 = find_model("RJ-2035B").unwrap();
    assert!(!rj2035.supports_network_transport());
    assert!(!rj2035.hardware.standard_gap_sensor);
    assert_eq!(rj2035.hardware.gap_sensor_range, (0, 7));
    assert_eq!(rj2035.hardware.black_mark_sensor_range, (0, 7));
    assert_eq!(
        rj2035.identifiers.ble.unwrap().switch_to_ble_commands,
        BLE_SWITCH_RJ_BT_ONLY
    );
    assert_eq!(rj2035.identifiers.ble.unwrap().restart_wait_secs, 15);
    assert_eq!(rj2035.commands.supports("SET CUTTER"), Some(false));
    assert_eq!(rj2035.commands.supports("SET PEEL"), Some(false));
    assert_eq!(rj2035.commands.supports("SET RESPONSE"), Some(false));
    assert_eq!(rj2035.commands.supports("SET PRINTQUALITY"), Some(true));
    assert_eq!(rj2035.commands.supports("SET BTLINKBACK"), Some(true));

    let rj2055 = find_model("RJ-2055WB").unwrap();
    assert!(rj2055.supports_network_transport());
    assert_eq!(rj2055.identifiers.snmp_status_oid, None);
    assert_eq!(
        rj2055.identifiers.ble.unwrap().switch_to_ble_commands,
        BLE_SWITCH_WIFI_BT
    );
    assert_eq!(rj2055.commands.supports("SET BTLINKBACK"), Some(false));

    let td4650r = find_model("TD-4650TNWBR").unwrap();
    assert_eq!(td4650r.hardware.gap_sensor_range, (0, 15));
    assert_eq!(td4650r.hardware.black_mark_sensor_range, (0, 3));
    assert_eq!(td4650r.commands.supports("SET PARTIAL_CUTTER"), Some(true));
    assert_eq!(td4650r.commands.supports("RFID READ"), Some(true));
    assert_eq!(td4650r.commands.supports("SET GPO"), Some(false));
    assert_eq!(
        td4650r.identifiers.snmp_status_oid,
        Some(SNMP_FBPL_STATUS_OID)
    );

    let tj4005 = find_model("TJ-4005DN").unwrap();
    assert_eq!(tj4005.commands.supports("SET RIBBON"), Some(false));
    assert_eq!(tj4005.commands.supports("SET CUTTER"), Some(true));
    assert_eq!(tj4005.commands.supports("SET PARTIAL_CUTTER"), Some(false));
    assert_eq!(tj4005.commands.supports("SET GPO"), Some(true));

    let tj4620 = find_model("TJ-4620TN").unwrap();
    assert_eq!(tj4620.hardware.black_mark_sensor_range, (0, 15));
    assert!(tj4620.connection_extras.lan_wifi_bt_mutually_exclusive);
    assert_eq!(tj4620.commands.supports("NET THROUGH"), Some(true));
    assert_eq!(tj4620.commands.supports("WLAN THROUGH"), Some(true));
    assert_eq!(tj4620.commands.supports("SET RIBBONEND"), Some(true));
    assert_eq!(tj4620.commands.supports("SET PARTIAL_CUTTER"), Some(false));
}

#[test]
fn identify_model_handles_prefixes_and_longest_token_match() {
    assert_eq!(identify_model("TD-4420TN").unwrap().name, "TD-4420TN");
    assert_eq!(
        identify_model("Brother TD-4650TNWBR").unwrap().name,
        "TD-4650TNWBR"
    );
    assert_eq!(
        identify_model("Brother TD-4650TNWB").unwrap().name,
        "TD-4650TNWB"
    );
    assert_eq!(
        identify_model("MFG:Brother;MDL:TJ-4021TNR (203 dpi);")
            .unwrap()
            .name,
        "TJ-4021TNR"
    );
    assert!(identify_model("Brother PT-P950NW").is_none());
    assert!(identify_model("Unknown Printer").is_none());
}
