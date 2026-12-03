//! Repeatable generator and drift-check test for `crates/lp-agent/data/catalog.json`.
//!
//! Run with `LP_AGENT_UPDATE_CATALOG=1 cargo test -p lp-agent --test catalog_sync` to regenerate
//! the embedded whitelist catalog from the platform's own exporter, so the two cannot drift.

use label_printer_platform::{agent::catalog::build_catalog, models};
use lp_agent_proto::{WifiDirectDefaultPasswordPolicy, WifiDirectNetProtocol};
use std::path::PathBuf;

#[test]
fn embedded_catalog_matches_platform_model_table() {
    let generated = build_catalog();
    generated.verify_integrity().unwrap();

    let json = format!("{}\n", serde_json::to_string_pretty(&generated).unwrap());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join("catalog.json");

    if std::env::var("LP_AGENT_UPDATE_CATALOG").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &json).unwrap();
    }

    let current = std::fs::read_to_string(&path).expect("catalog.json must exist");
    assert_eq!(
        current, json,
        "embedded catalog.json drifted from platform models::all(); run with LP_AGENT_UPDATE_CATALOG=1"
    );

    // Sanity-check expected counts from the current platform model table:
    // - 32 Brother PT (28 USB, 11 Classic BT, 2 BLE-only)
    // - 30 Epson (28 USB, 6 Classic BT)
    // - 12 Brother QL (`ql-g`, 12 USB, 3 Classic BT)
    // - 6 Brother QL2 (`ql2-bson`, 6 USB, 2 Classic BT)
    // - 61 Brother TD / RJ (`td-g-2000`, `td-g-4000`, `td-g-modern`, `rj-g`, 61 USB, 33 Classic BT)
    // - 25 Brother FBPL (`fbpl-series43`, 25 USB, 8 Classic BT)
    // - 1 Brother VC-500W (`vc-zink`, 1 USB)
    let agent_driven = models::all()
        .iter()
        .filter(|m| {
            m.brother().is_some()
                || m.epson().is_some()
                || m.brother_ql().is_some()
                || m.brother_ql2().is_some()
                || m.brother_tdrj().is_some()
                || m.brother_fbpl().is_some()
                || m.brother_vc500w().is_some()
        })
        .count();
    assert_eq!(generated.models.len(), agent_driven);
    let usb_count = generated.models.iter().filter(|m| m.usb.is_some()).count();
    assert_eq!(usb_count, 161);
    let bt_count = generated
        .models
        .iter()
        .filter(|m| m.bluetooth_classic.is_some())
        .count();
    assert_eq!(bt_count, 63);
    let ble_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.ble.is_some())
        .collect();
    assert_eq!(ble_models.len(), 5);
    let ble_names: Vec<&str> = ble_models.iter().map(|m| m.model.as_str()).collect();
    for expected in ["PT-P320BT", "PT-N25BT", "LW-C630", "LW-Z730", "LW-C650"] {
        assert!(
            ble_names.contains(&expected),
            "missing BLE catalog rule for {expected}"
        );
    }

    // Brother QL (`ql-g`): 12 USB models (3 with Classic BT), all with confirmed PIDs and series_code 0x34.
    let ql_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.adapter == "brother_ql")
        .collect();
    assert_eq!(ql_models.len(), 12);
    let ql_bt_count = ql_models
        .iter()
        .filter(|m| m.bluetooth_classic.is_some())
        .count();
    assert_eq!(ql_bt_count, 3);
    for model in ql_models {
        let usb = model.usb.as_ref().unwrap();
        assert_eq!(usb.pids.len(), 1);
        assert_eq!(usb.series_code, Some(0x34));
        assert!(usb.model_code.is_some());
        assert_eq!(usb.status_length, Some(32));
        if let Some(bt) = &model.bluetooth_classic {
            assert_eq!(bt.series_code, Some(0x34));
            assert_eq!(bt.model_code, usb.model_code);
        }
    }

    // Brother QL2 (`ql2-bson`): 6 USB models (2 with Classic BT), unique PIDs 0x2227..=0x222C, series_code 0x44.
    let ql2_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.adapter == "brother_ql2")
        .collect();
    assert_eq!(ql2_models.len(), 6);
    let ql2_bt_count = ql2_models
        .iter()
        .filter(|m| m.bluetooth_classic.is_some())
        .count();
    assert_eq!(ql2_bt_count, 2);
    for model in ql2_models {
        let usb = model.usb.as_ref().unwrap();
        assert_eq!(usb.vid, 0x04F9);
        assert_eq!(usb.pids.len(), 1);
        assert!((0x2227..=0x222C).contains(&usb.pids[0]));
        assert!(!usb.requires_disambiguation);
        assert_eq!(usb.series_code, Some(0x44));
        assert!(usb.model_code.is_some_and(|c| (0x32..=0x37).contains(&c)));
        assert_eq!(usb.status_length, Some(32));
        assert_eq!(usb.invalidate_bytes, Some(661));
        assert_eq!(model.protocol_family.as_deref(), Some("ql2-bson"));
        let expected_bt = matches!(model.model.as_str(), "QL-2150NWB" | "QL-4150NWB");
        assert_eq!(model.bluetooth_classic.is_some(), expected_bt);
        if let Some(bt) = &model.bluetooth_classic {
            assert_eq!(bt.series_code, Some(0x44));
            assert_eq!(bt.model_code, usb.model_code);
        }
        let expected_local_only = matches!(model.model.as_str(), "QL-2010" | "QL-2110" | "QL-4110");
        assert_eq!(model.requires_local_agent, expected_local_only);
    }

    // Brother TD / RJ: all 61 USB models have verified PIDs (33 with Classic BT).
    let tdrj_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.adapter == "brother_tdrj")
        .collect();
    assert_eq!(tdrj_models.len(), 61);
    let tdrj_with_pid = tdrj_models
        .iter()
        .filter(|m| !m.usb.as_ref().unwrap().pids.is_empty())
        .count();
    assert_eq!(tdrj_with_pid, 61);
    let tdrj_bt_count = tdrj_models
        .iter()
        .filter(|m| m.bluetooth_classic.is_some())
        .count();
    assert_eq!(tdrj_bt_count, 33);
    for model in tdrj_models {
        let usb = model.usb.as_ref().unwrap();
        assert_eq!(usb.pids.len(), 1, "{}", model.model);
        assert!(matches!(usb.series_code, Some(0x35 | 0x37)));
        assert!(usb.model_code.is_some());
        assert_eq!(usb.status_length, Some(32));
        if model.model == "RJ-2131" {
            assert!(usb.requires_disambiguation);
        } else {
            assert!(!usb.requires_disambiguation, "{}", model.model);
        }
        if let Some(bt) = &model.bluetooth_classic {
            assert_eq!(bt.series_code, usb.series_code);
            assert_eq!(bt.model_code, usb.model_code);
        }
    }

    // Brother FBPL (`fbpl-series43`): all 25 USB models have verified unique PIDs (8 with Classic BT),
    // 8-byte status, and no 32B status codes.
    let fbpl_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.adapter == "brother_fbpl")
        .collect();
    assert_eq!(fbpl_models.len(), 25);
    let fbpl_bt_count = fbpl_models
        .iter()
        .filter(|m| m.bluetooth_classic.is_some())
        .count();
    assert_eq!(fbpl_bt_count, 8);
    for model in fbpl_models {
        let usb = model.usb.as_ref().unwrap();
        assert_eq!(usb.pids.len(), 1, "{}", model.model);
        assert!(!usb.requires_disambiguation, "{}", model.model);
        assert_eq!(usb.series_code, None);
        assert_eq!(usb.model_code, None);
        assert_eq!(usb.status_length, Some(8));
        if let Some(bt) = &model.bluetooth_classic {
            assert_eq!(bt.series_code, None);
            assert_eq!(bt.model_code, None);
            assert!(!bt.name_filters.is_empty(), "{}", model.model);
        }
    }

    // Brother PT-9800PCN (`pt-G-9800`): LAN + USB PID 0x202E, 200B invalidate, 32B status (0x30/0x61).
    let pt9800 = generated
        .models
        .iter()
        .find(|m| m.model == "PT-9800PCN")
        .expect("missing PT-9800PCN catalog entry");
    assert_eq!(pt9800.adapter, "brother_raster");
    assert_eq!(pt9800.protocol_family.as_deref(), Some("pt-G-9800"));
    assert!(!pt9800.requires_local_agent);
    let pt9800_usb = pt9800.usb.as_ref().expect("PT-9800PCN USB rule");
    assert_eq!(pt9800_usb.vid, 0x04F9);
    assert_eq!(pt9800_usb.pids, vec![0x202E]);
    assert!(!pt9800_usb.requires_disambiguation);
    assert_eq!(pt9800_usb.series_code, Some(0x30));
    assert_eq!(pt9800_usb.model_code, Some(0x61));
    assert_eq!(pt9800_usb.status_length, Some(32));
    assert_eq!(pt9800_usb.invalidate_bytes, Some(200));
    assert!(pt9800.bluetooth_classic.is_none());
    assert!(pt9800.ble.is_none());

    // Brother VC-500W (`vc-zink`): USB PID 0x20B0, no Bluetooth.
    let vc_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.adapter == "brother_vc500w")
        .collect();
    assert_eq!(vc_models.len(), 1);
    let vc_usb = vc_models[0].usb.as_ref().unwrap();
    assert_eq!(vc_models[0].model, "VC-500W");
    assert_eq!(vc_models[0].protocol_family.as_deref(), Some("vc-zink"));
    assert_eq!(vc_usb.vid, 0x04F9);
    assert_eq!(vc_usb.pids, vec![0x20B0]);
    assert!(!vc_usb.requires_disambiguation);
    assert_eq!(vc_usb.series_code, None);
    assert_eq!(vc_usb.model_code, None);
    assert!(vc_models[0].bluetooth_classic.is_none());

    // Verified Brother Editor Lite Mass Storage PIDs.
    for (name, expected_el_pid) in [
        ("PT-P700", 0x2064u16),
        ("PT-P750W", 0x2065),
        ("QL-700", 0x2049),
        ("QL-800", 0x209E),
        ("QL-810W", 0x209F),
        ("QL-1100", 0x20A9),
    ] {
        let entry = generated
            .models
            .iter()
            .find(|m| m.model == name)
            .unwrap_or_else(|| panic!("missing model {name}"));
        assert_eq!(
            entry.usb.as_ref().unwrap().editor_lite_pids,
            vec![expected_el_pid],
            "{name} editor_lite_pids"
        );
    }

    // Every Epson-branded USB model must carry both shared USB PIDs (0x0705 and 0x0704).
    let epson_usb_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.manufacturer == "Epson" && m.usb.is_some())
        .collect();
    assert!(!epson_usb_models.is_empty());
    for model in epson_usb_models {
        let usb = model.usb.as_ref().unwrap();
        assert_eq!(
            usb.pids,
            vec![0x0705, 0x0704],
            "Epson model {} should include all platform USB PIDs",
            model.model
        );
        assert!(usb.requires_disambiguation);
    }

    // Confirmed Wi-Fi Direct / SoftAP rules: exactly 45 models across 6 adapters
    // (5 Epson, 7 Brother PT, 4 Brother QL, 3 Brother QL2, 25 Brother TD/RJ, 1 Brother VC-500W;
    // 0 Brother FBPL, and unconfirmed PT-P750Wc / excluded QL-710W, QL-720NW, RJ-4040 omitted).
    let wd_models: Vec<_> = generated
        .models
        .iter()
        .filter(|m| m.wifi_direct.is_some())
        .collect();
    assert_eq!(wd_models.len(), 45);

    let count_adapter = |adapter: &str| wd_models.iter().filter(|m| m.adapter == adapter).count();
    assert_eq!(count_adapter("epson_labelworks"), 5);
    assert_eq!(count_adapter("brother_raster"), 7);
    assert_eq!(count_adapter("brother_ql"), 4);
    assert_eq!(count_adapter("brother_ql2"), 3);
    assert_eq!(count_adapter("brother_tdrj"), 25);
    assert_eq!(count_adapter("brother_vc500w"), 1);
    assert_eq!(count_adapter("brother_fbpl"), 0);

    let count_policy = |policy: WifiDirectDefaultPasswordPolicy| {
        wd_models
            .iter()
            .filter(|m| m.wifi_direct.as_ref().unwrap().default_password_policy == policy)
            .count()
    };
    assert_eq!(count_policy(WifiDirectDefaultPasswordPolicy::Open), 1);
    assert_eq!(count_policy(WifiDirectDefaultPasswordPolicy::FixedOnce), 16);
    assert_eq!(
        count_policy(WifiDirectDefaultPasswordPolicy::BrotherPrefixSerial5Once),
        14
    );
    assert_eq!(
        count_policy(WifiDirectDefaultPasswordPolicy::UserRequired),
        14
    );

    // Excluded / unconfirmed Wi-Fi models must NOT expose `wifi_direct`.
    for excluded in [
        "PT-P750Wc",
        "QL-710W",
        "QL-720NW",
        "RJ-4040",
        "TD-2120N",
        "TD-2130N",
        "RJ-2055WB",
        "RJ-3055WB",
        "TD-4650TNWB",
        "TD-4750TNWB",
    ] {
        let entry = generated
            .models
            .iter()
            .find(|m| m.model == excluded)
            .unwrap_or_else(|| panic!("missing model {excluded}"));
        assert!(
            entry.wifi_direct.is_none(),
            "{excluded} must not have wifi_direct rule"
        );
    }

    // Spot-check protocol, capabilities, SSID match, and default passphrase derivation.
    let find_wd = |name: &str| {
        generated
            .models
            .iter()
            .find(|m| m.model == name)
            .unwrap_or_else(|| panic!("missing model {name}"))
            .wifi_direct
            .as_ref()
            .unwrap_or_else(|| panic!("missing wifi_direct for {name}"))
    };
    let z5000 = find_wd("LW-Z5000");
    assert_eq!(z5000.protocol, WifiDirectNetProtocol::EpsonTprtTcp9100);
    assert!(z5000.supports_tape_feed);
    assert!(z5000.supports_device_settings);
    assert!(!z5000.supports_cancel);
    assert_eq!(z5000.status_length, Some(78));
    assert!(z5000.matches_ssid("DIRECT-Z5000123456"));
    assert_eq!(
        z5000
            .documented_default_passphrase("DIRECT-Z5000123456")
            .as_deref(),
        Some("12345678")
    );

    let ql1115 = find_wd("QL-1115NWB");
    assert_eq!(ql1115.protocol, WifiDirectNetProtocol::BrotherSnmpTcp9100);
    assert_eq!(ql1115.series_code, Some(0x34));
    assert_eq!(ql1115.model_code, Some(0x45));
    assert_eq!(
        ql1115
            .documented_default_passphrase("DIRECT-54321_QL-1115NWB")
            .as_deref(),
        Some("11154321")
    );

    let ql2_2150 = find_wd("QL-2150NWB");
    assert_eq!(
        ql2_2150.protocol,
        WifiDirectNetProtocol::BrotherQl2SnmpTcp9100
    );
    assert_eq!(ql2_2150.series_code, Some(0x44));
    assert_eq!(ql2_2150.invalidate_bytes, Some(661));
    assert!(ql2_2150.supports_cancel);

    let td2350 = find_wd("TD-2350D (300 dpi)");
    assert_eq!(
        td2350.default_password_policy,
        WifiDirectDefaultPasswordPolicy::UserRequired
    );
    assert_eq!(
        td2350.documented_default_passphrase("DIRECT-12345_TD-2350D"),
        None
    );

    let vc = find_wd("VC-500W");
    assert_eq!(vc.protocol, WifiDirectNetProtocol::BrotherVc500wTcp9100);
    assert_eq!(
        vc.default_password_policy,
        WifiDirectDefaultPasswordPolicy::Open
    );
    assert!(!vc.requires_passphrase());
    assert_eq!(vc.fallback_ip, Some([192, 168, 0, 1]));
    assert!(vc.matches_ssid("Brother VC-500W 1234"));
}
