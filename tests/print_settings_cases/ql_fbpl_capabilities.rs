use super::printer;
use label_printer_platform::{
    model::Printer,
    print_profiles,
    print_settings::{PrintMode, PrintSettings},
};
use serde_json::{Value, json};

fn make_printer(adapter: &str, model: &str, width: u8, capabilities: Value) -> Printer {
    let mut p = printer(adapter, width, capabilities);
    p.config.model = model.into();
    p
}

fn find_media_choice<'a>(caps: &'a Value, code: &str) -> &'a Value {
    caps["fields"]["media_code"]["values"]
        .as_array()
        .expect("media_code.values array")
        .iter()
        .find(|entry| entry["code"].as_str() == Some(code))
        .unwrap_or_else(|| panic!("missing media choice `{code}`"))
}

#[test]
fn ql_media_choices_expose_per_media_fixed_margins_and_continuous_margin_range() {
    let expected_35_mm = 35.0 * 25.4 / 300.0;
    let expected_36_mm = 36.0 * 25.4 / 300.0;
    let expected_72_mm = 72.0 * 25.4 / 300.0;

    // 1. Legacy QL-580N / QL-700: 12dia has 35-dot fixed margin, normal die-cut has 0, continuous has null.
    for model in ["QL-580N", "QL-700"] {
        let cont_printer = make_printer(
            "brother_ql",
            model,
            62,
            json!({ "loaded_media": { "matched_code": "62", "kind": "continuous" } }),
        );
        let caps = print_profiles::capabilities(&cont_printer).unwrap();

        let m12 = find_media_choice(&caps, "12dia");
        assert_eq!(m12["fixed_margin_dots_300"], 35, "{model} 12dia dots");
        assert!(
            (m12["fixed_margin_mm"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6,
            "{model} 12dia mm"
        );

        let m29 = find_media_choice(&caps, "29x90");
        assert_eq!(m29["fixed_margin_dots_300"], 0, "{model} 29x90 dots");
        assert_eq!(m29["fixed_margin_mm"], 0.0, "{model} 29x90 mm");

        let m62 = find_media_choice(&caps, "62");
        assert!(m62["fixed_margin_dots_300"].is_null(), "{model} 62 dots");
        assert!(m62["fixed_margin_mm"].is_null(), "{model} 62 mm");

        // Continuous loaded still reports continuous_min / continuous_max matching TD/RJ naming.
        let margin = &caps["fields"]["margin_mm"];
        assert_eq!(margin["supported"], true);
        assert!((margin["continuous_min"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6);
        assert_eq!(margin["continuous_max"], 127.0);

        // Die-cut loaded reports fixed margin AND continuous_min / continuous_max for manual switch back.
        let die_printer = make_printer(
            "brother_ql",
            model,
            12,
            json!({ "loaded_media": { "matched_code": "12dia", "kind": "die_cut" } }),
        );
        let die_caps = print_profiles::capabilities(&die_printer).unwrap();
        let die_margin = &die_caps["fields"]["margin_mm"];
        assert_eq!(die_margin["supported"], false);
        assert_eq!(die_margin["adjustable"], false);
        assert!((die_margin["fixed"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6);
        assert!((die_margin["continuous_min"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6);
        assert_eq!(die_margin["continuous_max"], 127.0);
    }

    // 2. Modern QL-820NWB: 12dia and 58dia have 0 fixed margin; loaded die-cut still gives continuous range.
    let ql820_die = make_printer(
        "brother_ql",
        "QL-820NWB",
        58,
        json!({ "loaded_media": { "matched_code": "58dia", "kind": "die_cut" } }),
    );
    let caps820 = print_profiles::capabilities(&ql820_die).unwrap();
    assert_eq!(
        find_media_choice(&caps820, "12dia")["fixed_margin_dots_300"],
        0
    );
    assert_eq!(find_media_choice(&caps820, "12dia")["fixed_margin_mm"], 0.0);
    assert_eq!(
        find_media_choice(&caps820, "58dia")["fixed_margin_dots_300"],
        0
    );
    assert_eq!(find_media_choice(&caps820, "58dia")["fixed_margin_mm"], 0.0);
    assert!(find_media_choice(&caps820, "62")["fixed_margin_dots_300"].is_null());
    assert!(find_media_choice(&caps820, "62")["fixed_margin_mm"].is_null());
    let margin820 = &caps820["fields"]["margin_mm"];
    assert_eq!(margin820["supported"], false);
    assert_eq!(margin820["fixed"], 0.0);
    assert!((margin820["continuous_min"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6);
    assert_eq!(margin820["continuous_max"], 127.0);

    // 3. QL-1115NWB: thermal die-cut dt102x51 (36 dots) and dt102x152 (72 dots), normal die-cut (0), continuous (null).
    let ql1115 = make_printer("brother_ql", "QL-1115NWB", 102, json!({}));
    let caps1115 = print_profiles::capabilities(&ql1115).unwrap();
    let dt51 = find_media_choice(&caps1115, "dt102x51");
    assert_eq!(dt51["fixed_margin_dots_300"], 36);
    assert!((dt51["fixed_margin_mm"].as_f64().unwrap() - expected_36_mm).abs() < 1e-6);
    let dt152 = find_media_choice(&caps1115, "dt102x152");
    assert_eq!(dt152["fixed_margin_dots_300"], 72);
    assert!((dt152["fixed_margin_mm"].as_f64().unwrap() - expected_72_mm).abs() < 1e-6);
    let dk102x51 = find_media_choice(&caps1115, "102x51");
    assert_eq!(dk102x51["fixed_margin_dots_300"], 0);
    assert_eq!(dk102x51["fixed_margin_mm"], 0.0);
    assert!(find_media_choice(&caps1115, "dt102")["fixed_margin_dots_300"].is_null());
    assert!(find_media_choice(&caps1115, "dt102")["fixed_margin_mm"].is_null());
    assert!(find_media_choice(&caps1115, "dt90")["fixed_margin_dots_300"].is_null());

    // Verify per-media fixed_margin_dots_300 matches actual backend profile() for every supported media.
    for choice in caps1115["fields"]["media_code"]["values"]
        .as_array()
        .unwrap()
    {
        let code = choice["code"].as_str().unwrap();
        let prof = print_profiles::profile(
            &ql1115,
            &PrintSettings {
                mode: PrintMode::Standard,
                media_code: Some(code.into()),
                ..Default::default()
            },
        )
        .unwrap();
        if choice["kind"].as_str() == Some("die_cut") {
            assert_eq!(
                choice["fixed_margin_dots_300"].as_u64(),
                Some(u64::from(prof.margin_dots))
            );
            assert!(
                (choice["fixed_margin_mm"].as_f64().unwrap() - prof.actual_margin_mm).abs() < 1e-9
            );
        } else {
            assert!(choice["fixed_margin_dots_300"].is_null());
            assert!(choice["fixed_margin_mm"].is_null());
        }
    }
}

#[test]
fn ql2_media_choices_and_die_cut_margin_expose_fixed_margins_and_continuous_range() {
    let expected_35_mm = 35.0 * 25.4 / 300.0;
    let ql2_die = make_printer(
        "brother_ql2",
        "QL-2150NWB",
        29,
        json!({ "loaded_media": { "matched_code": "29x90", "kind": "die_cut" } }),
    );
    let caps = print_profiles::capabilities(&ql2_die).unwrap();

    let m29 = find_media_choice(&caps, "29x90");
    assert_eq!(m29["fixed_margin_dots_300"], 0);
    assert_eq!(m29["fixed_margin_mm"], 0.0);

    let m62 = find_media_choice(&caps, "62");
    assert!(m62["fixed_margin_dots_300"].is_null());
    assert!(m62["fixed_margin_mm"].is_null());

    let margin = &caps["fields"]["margin_mm"];
    assert_eq!(margin["supported"], false);
    assert_eq!(margin["fixed"], 0.0);
    assert!((margin["continuous_min"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6);
    assert_eq!(margin["continuous_max"], 127.0);

    let ql2_cont = make_printer("brother_ql2", "QL-4150NWB", 62, json!({}));
    let cont_caps = print_profiles::capabilities(&ql2_cont).unwrap();
    let cont_margin = &cont_caps["fields"]["margin_mm"];
    assert_eq!(cont_margin["supported"], true);
    assert!((cont_margin["continuous_min"].as_f64().unwrap() - expected_35_mm).abs() < 1e-6);
    assert_eq!(cont_margin["continuous_max"], 127.0);
}

#[test]
fn fbpl_rfid_capabilities_expose_keepout_label_shapes_matching_profile() {
    for model in ["TD-4650TNWBR", "TD-4750TNWBR", "TJ-4021TNR", "TJ-4121TNR"] {
        let printer = make_printer("brother_fbpl", model, 50, json!({}));
        let caps = print_profiles::capabilities(&printer).unwrap();
        let rfid = &caps["fields"]["rfid_media"];
        assert_eq!(rfid["supported"], true, "{model} rfid supported");
        let rules = rfid["label_shapes"]
            .as_array()
            .unwrap_or_else(|| panic!("{model} missing rfid_media.label_shapes"));
        assert_eq!(rules.len(), 2, "{model} rule count");

        let base_fbpl = print_profiles::defaults(&printer).unwrap();
        // Rule 0: label_length_mm > 25.4 -> feed_start_mm = 12.7
        assert_eq!(rules[0]["min_label_length_mm_exclusive"], 25.4);
        let long_prof = print_profiles::profile(
            &printer,
            &PrintSettings {
                label_width_mm: Some(50.0),
                label_length_mm: Some(40.0),
                media_sense: Some("gap".into()),
                gap_mm: Some(2.0),
                rfid_media: Some(true),
                post_print: Some("tear_on".into()),
                ..base_fbpl.clone()
            },
        )
        .unwrap();
        assert_eq!(
            rules[0]["label_shape"],
            serde_json::to_value(long_prof.label_shape.unwrap()).unwrap(),
            "{model} long label_shape must match profile()"
        );

        // Rule 1: fallback (<= 25.4) -> rect without feed_start_mm
        assert!(rules[1]["min_label_length_mm_exclusive"].is_null());
        let short_prof = print_profiles::profile(
            &printer,
            &PrintSettings {
                label_width_mm: Some(50.0),
                label_length_mm: Some(20.0),
                media_sense: Some("gap".into()),
                gap_mm: Some(2.0),
                rfid_media: Some(true),
                post_print: Some("tear_on".into()),
                ..base_fbpl.clone()
            },
        )
        .unwrap();
        assert_eq!(
            rules[1]["label_shape"],
            serde_json::to_value(short_prof.label_shape.unwrap()).unwrap(),
            "{model} short label_shape must match profile()"
        );

        // Boundary check: 25.4 mm itself uses fallback (exclusive > 25.4).
        let boundary_prof = print_profiles::profile(
            &printer,
            &PrintSettings {
                label_width_mm: Some(50.0),
                label_length_mm: Some(25.4),
                media_sense: Some("gap".into()),
                gap_mm: Some(2.0),
                rfid_media: Some(true),
                post_print: Some("tear_on".into()),
                ..base_fbpl
            },
        )
        .unwrap();
        assert_eq!(
            rules[1]["label_shape"],
            serde_json::to_value(boundary_prof.label_shape.unwrap()).unwrap(),
            "{model} 25.4 boundary must match fallback rule"
        );
    }

    for model in ["TD-4650TNWB", "TJ-4021TN", "TD-4520TN", "RJ-2055WB"] {
        let printer = make_printer("brother_fbpl", model, 50, json!({}));
        let caps = print_profiles::capabilities(&printer).unwrap();
        let rfid = &caps["fields"]["rfid_media"];
        assert_eq!(rfid["supported"], false, "{model} rfid unsupported");
        assert!(
            rfid.get("label_shapes").is_none(),
            "{model} non-RFID model must not emit label_shapes"
        );
    }
}
