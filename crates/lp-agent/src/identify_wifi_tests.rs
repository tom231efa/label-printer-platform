use super::*;
use crate::catalog::load_embedded_catalog;

fn scanned(ssid: &str, bssid: Option<&str>, security: WifiSecurityKind) -> ScannedWifiAp {
    ScannedWifiAp {
        ssid: ssid.to_owned(),
        bssid: bssid.map(str::to_owned),
        signal_percent: Some(80),
        security,
    }
}

#[test]
fn embedded_catalog_exposes_all_45_wifi_direct_models_and_disambiguates_ssids() {
    let catalog = load_embedded_catalog();
    let models = catalog_wifi_direct_models(&catalog);
    assert_eq!(models.len(), 45);

    // Brother standard `DIRECT-xxxxx_<Model>` unique models.
    for (ssid, expected_model, expected_adapter) in [
        ("DIRECT-12345_PT-P950NW", "PT-P950NW", "brother_raster"),
        ("DIRECT-brPT-P750W1234", "PT-P750W", "brother_raster"),
        ("DIRECT-brPT-E550W9876", "PT-E550W", "brother_raster"),
        ("DIRECT-12345_P900W", "PT-P900W", "brother_raster"),
        ("DIRECT-12345_QL-810W", "QL-810W", "brother_ql"),
        ("DIRECT-abcde_QL-810Wc", "QL-810W", "brother_ql"),
        ("DIRECT-12345_QL-820NWB", "QL-820NWB", "brother_ql"),
        ("DIRECT-12345_QL-1115NWB", "QL-1115NWB", "brother_ql"),
        ("DIRECT-12345_QL-2140NW", "QL-2140NW", "brother_ql2"),
        ("DIRECT-12345_QL-4150NWB", "QL-4150NWB", "brother_ql2"),
        ("DIRECT-12345_TD-2125NWB", "TD-2125NWB", "brother_tdrj"),
        ("DIRECT-12345_TD-4550DNWB", "TD-4550DNWB", "brother_tdrj"),
        // Longer token disambiguation (`RJ-3050Ai` > `RJ-3050`, `TD-4555DNWBF` > `TD-4555DNWB`).
        ("DIRECT-12345_RJ-3050", "RJ-3050", "brother_tdrj"),
        ("DIRECT-12345_RJ-3050Ai", "RJ-3050Ai", "brother_tdrj"),
        ("DIRECT-12345_RJ-3150Ai", "RJ-3150Ai", "brother_tdrj"),
        ("DIRECT-12345_TD-4555DNWB", "TD-4555DNWB", "brother_tdrj"),
        ("DIRECT-12345_TD-4555DNWBF", "TD-4555DNWBF", "brother_tdrj"),
        ("DIRECT-12345_RJ-4255WB", "RJ-4255WB", "brother_tdrj"),
        // VC-500W open AP (with and without `DIRECT-` prefix).
        ("Brother VC-500W 1234", "VC-500W", "brother_vc500w"),
        ("DIRECT-Brother VC-500W 5678", "VC-500W", "brother_vc500w"),
        // Epson Simple AP models.
        ("DIRECT-LW-Z500012345678", "LW-Z5000", "epson_labelworks"),
        ("DIRECT-Z5000ABCD", "LW-Z5000", "epson_labelworks"),
        ("DIRECT-LW-Z50101234", "LW-Z5010", "epson_labelworks"),
        ("DIRECT-LW-1000P12345678", "LW-1000P", "epson_labelworks"),
        ("DIRECT-OK1000P12345678", "OK1000P", "epson_labelworks"),
        ("DIRECT-LW-PX80012345678", "LW-PX800", "epson_labelworks"),
    ] {
        let ap = scanned(ssid, Some("02:00:00:00:11:22"), WifiSecurityKind::Wpa2Psk);
        let id = diagnose_wifi_ap(&catalog, &ap)
            .unwrap_or_else(|err| panic!("expected {ssid} to match {expected_model}: {err}"));
        assert_eq!(id.device_key, "020000001122");
        assert_eq!(id.adapter, expected_adapter, "ssid={ssid}");
        assert_eq!(
            id.catalog_model.as_ref().map(|m| m.model.as_str()),
            Some(expected_model),
            "ssid={ssid}"
        );
        assert_eq!(id.confidence, IdentificationConfidence::Candidate);
        assert!(!id.custom_ssid);
    }
}

#[test]
fn td2350_dpi_ties_stay_candidate_until_status_refinement() {
    let catalog = load_embedded_catalog();
    let ap = scanned(
        "DIRECT-12345_TD-2350DFSA",
        Some("02:00:00:00:33:44"),
        WifiSecurityKind::Wpa2Psk,
    );
    let id = diagnose_wifi_ap(&catalog, &ap).unwrap();
    assert_eq!(id.adapter, "brother_tdrj");
    assert!(id.catalog_model.is_none());
    assert_eq!(id.candidate_models.len(), 2);
    assert!(
        id.candidate_models
            .iter()
            .all(|m| m.model.starts_with("TD-2350DFSA"))
    );

    // Live 32-byte status `(series_code=0x35, model_code=105)` uniquely confirms 300 dpi variant.
    let confirmed_model = refine_wifi_brother_by_status(&catalog, 53, 105).unwrap();
    assert_eq!(confirmed_model.model, "TD-2350DFSA (300 dpi)");
    let confirmed = id.with_confirmed_model(confirmed_model, Some("SIM000999".into()));
    assert_eq!(confirmed.confidence, IdentificationConfidence::Confirmed);
    assert_eq!(confirmed.serial.as_deref(), Some("SIM000999"));
    assert_eq!(
        confirmed.catalog_model.as_ref().unwrap().model,
        "TD-2350DFSA (300 dpi)"
    );
}

#[test]
fn direct_ssid_identification_works_without_scan_and_rejects_unrelated_networks() {
    let catalog = load_embedded_catalog();

    let known = identify_wifi_by_ssid(
        &catalog,
        "DIRECT-54321_QL-810W",
        None,
        WifiSecurityKind::Wpa2Psk,
    )
    .unwrap();
    let expected_key =
        lp_agent_proto::build_wifi_direct_device_key(None, "DIRECT-54321_QL-810W").unwrap();
    assert_eq!(known.device_key, expected_key);
    assert!(known.device_key.starts_with("wd-DIRECT-54321_QL-810W-"));
    assert_eq!(known.catalog_model.as_ref().unwrap().model, "QL-810W");

    let reported = known.to_reported_device(
        true,
        false,
        Some("wifi:wlan1".into()),
        WifiCredentialState::FactoryDefaultAvailable,
    );
    assert_eq!(reported.transport, TransportKind::WifiDirect);
    assert_eq!(reported.adapter_id.as_deref(), Some("wifi:wlan1"));
    let meta = reported.wifi_direct.unwrap();
    assert_eq!(meta.ssid, "DIRECT-54321_QL-810W");
    assert!(!meta.connected);
    assert!(!meta.custom_ssid);
    assert_eq!(
        meta.credential_state,
        WifiCredentialState::FactoryDefaultAvailable
    );

    // Unrelated routers and non-SoftAP models (QL-710W, FBPL) must be rejected.
    for rejected in [
        "",
        "   ",
        "OfficeMainWiFi",
        "DIRECT-12345_QL-710W",
        "DIRECT-12345_TD-4650TNWB",
        "MyHome5G",
    ] {
        assert!(
            identify_wifi_by_ssid(&catalog, rejected, None, WifiSecurityKind::Wpa2Psk).is_err(),
            "expected rejection for {rejected:?}"
        );
    }
}

#[test]
fn custom_ssid_and_protocol_refinement_helpers_work_for_all_families() {
    let catalog = load_embedded_catalog();
    let custom_ap = scanned(
        "Warehouse-Printer-01",
        Some("02:00:00:00:55:66"),
        WifiSecurityKind::Wpa2Psk,
    );
    let custom =
        build_custom_wifi_device(&catalog, &custom_ap, Some("brother_ql"), Some("QL-820NWB"))
            .unwrap();
    assert!(custom.custom_ssid);
    assert_eq!(custom.device_key, "020000005566");
    assert_eq!(custom.catalog_model.as_ref().unwrap().model, "QL-820NWB");

    let vc = refine_wifi_vc500w_by_model_name(&catalog, "Brother VC-500W").unwrap();
    assert_eq!(vc.model, "VC-500W");
    assert!(refine_wifi_vc500w_by_model_name(&catalog, "OtherPrinter").is_none());

    assert_eq!(
        refine_wifi_epson_by_model_str(&catalog, "EPSON LW-Z5000")
            .unwrap()
            .model,
        "LW-Z5000"
    );
    assert_eq!(
        refine_wifi_epson_by_model_str(&catalog, "EPSON LW-Z5000PX")
            .unwrap()
            .model,
        "LW-Z5000"
    );
    assert_eq!(
        refine_wifi_epson_by_model_str(&catalog, "LW-Z5010PX")
            .unwrap()
            .model,
        "LW-Z5010"
    );
    assert!(refine_wifi_epson_by_model_str(&catalog, "EPSON LW-C610").is_none());
}

#[test]
fn scan_debounce_waits_for_two_consecutive_missed_scans_before_offline() {
    let mut debounce = WifiScanDebounce::new(2);
    let set = |keys: &[&str]| -> HashSet<String> { keys.iter().map(|s| (*s).to_owned()).collect() };

    assert!(debounce.record_scan(&set(&["dev-a", "dev-b"])).is_empty());
    // dev-b misses once -> still retained, miss_count == 1.
    assert!(debounce.record_scan(&set(&["dev-a"])).is_empty());
    assert_eq!(debounce.miss_count("dev-b"), Some(1));

    // dev-b reappears -> miss count resets to 0.
    assert!(debounce.record_scan(&set(&["dev-a", "dev-b"])).is_empty());
    assert_eq!(debounce.miss_count("dev-b"), Some(0));

    // dev-b misses twice consecutively -> evicted as offline on the 2nd miss.
    assert!(debounce.record_scan(&set(&["dev-a"])).is_empty());
    assert_eq!(debounce.record_scan(&set(&["dev-a"])), vec!["dev-b"]);
    assert_eq!(debounce.miss_count("dev-b"), None);
}

#[test]
fn r3c_must7_raw_ssid_leading_trailing_spaces_yield_three_distinct_keys() {
    let catalog = load_embedded_catalog();
    let variants = [
        "DIRECT-12345_QL-810W",
        " DIRECT-12345_QL-810W",
        "DIRECT-12345_QL-810W ",
    ];

    let mut seen_diag_keys = HashSet::new();
    let mut seen_custom_keys = HashSet::new();
    for &raw in &variants {
        let ap = ScannedWifiAp {
            ssid: raw.to_owned(),
            bssid: None,
            signal_percent: Some(80),
            security: WifiSecurityKind::Wpa2Psk,
        };
        let diag = diagnose_wifi_ap(&catalog, &ap)
            .unwrap_or_else(|e| panic!("diagnose_wifi_ap failed for {raw:?}: {e}"));
        assert_eq!(diag.ssid, raw, "diagnose_wifi_ap must preserve raw SSID");
        assert_eq!(
            diag.catalog_model.as_ref().map(|m| m.model.as_str()),
            Some("QL-810W")
        );
        assert!(
            seen_diag_keys.insert(diag.device_key.clone()),
            "duplicate device_key {} for {raw:?}",
            diag.device_key
        );

        let by_ssid = identify_wifi_by_ssid(&catalog, raw, None, WifiSecurityKind::Wpa2Psk)
            .expect("identify_wifi_by_ssid must succeed");
        assert_eq!(by_ssid.ssid, raw);
        assert_eq!(by_ssid.device_key, diag.device_key);

        let custom = build_custom_wifi_device(&catalog, &ap, Some("brother_ql"), Some("QL-810W"))
            .expect("build_custom_wifi_device must succeed");
        assert_eq!(custom.ssid, raw);
        assert_eq!(custom.device_key, diag.device_key);
        seen_custom_keys.insert(custom.device_key);
    }
    assert_eq!(seen_diag_keys.len(), 3);
    assert_eq!(seen_custom_keys.len(), 3);

    // Whitespace-only or >32-byte raw SSIDs (counting outer spaces!) must be rejected.
    let blank_ap = ScannedWifiAp {
        ssid: "   ".into(),
        bssid: None,
        signal_percent: None,
        security: WifiSecurityKind::Open,
    };
    assert_eq!(
        diagnose_wifi_ap(&catalog, &blank_ap),
        Err(WifiIdentifyReject::EmptySsid)
    );
    assert!(
        build_custom_wifi_device(&catalog, &blank_ap, Some("brother_ql"), Some("QL-810W"))
            .is_none()
    );

    let too_long = format!(" {} ", "A".repeat(31));
    assert_eq!(too_long.len(), 33);
    let long_ap = ScannedWifiAp {
        ssid: too_long,
        bssid: None,
        signal_percent: None,
        security: WifiSecurityKind::Open,
    };
    assert_eq!(
        diagnose_wifi_ap(&catalog, &long_ap),
        Err(WifiIdentifyReject::InvalidDeviceKey)
    );
    assert!(
        build_custom_wifi_device(&catalog, &long_ap, Some("brother_ql"), Some("QL-810W")).is_none()
    );
}
