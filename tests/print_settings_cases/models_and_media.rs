use super::{brother_printer, epson_printer, printer};
use label_printer_platform::{
    model::Printer,
    print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
};
use serde_json::json;

#[test]
fn frozen_media_signatures_track_material_and_options_not_transient_job_status() {
    let mut b = brother_printer(1, 12);
    let signature = print_profiles::media_signature(&b).unwrap().unwrap();
    let (resolved, _) = print_profiles::resolve(&b, PrintSettings::default()).unwrap();
    assert_eq!(resolved.expected_media_type, Some(1));
    b.capabilities["state_type"] = json!(1);
    b.capabilities["phase_number"] = json!(1);
    assert_eq!(
        print_profiles::media_signature(&b).unwrap(),
        Some(signature.clone())
    );
    for key in [
        "media_type",
        "media_width_code",
        "media_length_mm",
        "tape_color",
        "text_color",
    ] {
        let mut changed = brother_printer(1, 12);
        changed.capabilities[key] = json!(77);
        assert_ne!(
            print_profiles::media_signature(&changed).unwrap(),
            Some(signature.clone()),
            "{key}"
        );
    }
    let mut e = epson_printer(0, 0);
    let signature = print_profiles::media_signature(&e).unwrap().unwrap();
    e.capabilities["completed_pages"] = json!(5);
    e.capabilities["job_id"] = json!(7);
    assert_eq!(
        print_profiles::media_signature(&e).unwrap(),
        Some(signature.clone())
    );
    for key in ["T8O", "TS", "TO", "T8S", "T8T", "T8B"] {
        let mut changed = epson_printer(0, 0);
        changed.capabilities["raw_fields"][key] = json!(1);
        assert_ne!(
            print_profiles::media_signature(&changed).unwrap(),
            Some(signature.clone()),
            "{key}"
        );
    }
    let web = printer(
        "brother_raster",
        12,
        json!({"source":"brother_web","model_name":"PT-P950NW",
        "device_status":"READY","command_mode":"P-touch Template","width_mm":12.0}),
    );
    assert!(print_profiles::media_signature(&web).unwrap().is_none());
    assert!(
        print_profiles::resolve(&web, PrintSettings::default())
            .unwrap()
            .0
            .expected_media_type
            .is_none()
    );
}

#[test]
fn options_of_the_other_vendor_are_rejected_on_direct_resolve_and_cleared_on_adaptation() {
    let carried = PrintSettings {
        density: Some(3),
        half_cut: true,
        half_cut_continuous: true,
        half_cut_error_detection: true,
        drop_stop: true,
        chain_print: true,
        ..Default::default()
    };
    let brother_p = brother_printer(1, 12);
    let epson_p = epson_printer(0, 0);
    // Direct `resolve` rejects foreign options instead of silently clearing them.
    assert!(print_profiles::resolve(&brother_p, carried.clone()).is_err());
    assert!(print_profiles::brother_options(&carried, &brother_p).is_err());
    let mut foreign_for_epson = carried.clone();
    foreign_for_epson.drop_stop = false;
    foreign_for_epson.special_tape_no_cut = true;
    assert!(print_profiles::resolve(&epson_p, foreign_for_epson.clone()).is_err());
    assert!(print_profiles::epson_options("LW-Z5000", &carried).is_err());

    // Internal adaptation (`drop_foreign_options` / `adapt_for_printer`) still clears foreign options.
    let mut adapted_brother = carried.clone();
    print_profiles::drop_foreign_options("brother_raster", &mut adapted_brother);
    let (brother, _) = print_profiles::resolve(&brother_p, adapted_brother).unwrap();
    assert_eq!(brother.density, None);
    assert!(
        !brother.half_cut_continuous && !brother.half_cut_error_detection && !brother.drop_stop
    );
    assert!(brother.chain_print && brother.half_cut);
    print_profiles::brother_options(&brother, &brother_p).unwrap();

    let mut adapted_epson = foreign_for_epson;
    print_profiles::drop_foreign_options("epson_labelworks", &mut adapted_epson);
    let (epson, _) = print_profiles::resolve(&epson_p, adapted_epson).unwrap();
    assert!(!epson.chain_print && !epson.special_tape_no_cut);
    assert_eq!(epson.density, Some(3));
    assert!(epson.half_cut_continuous && epson.half_cut_error_detection);
    print_profiles::epson_options("LW-Z5000", &epson).unwrap();

    // Drop stop capability reacts to winder (TWS=1) and full-cut prohibition (T8O=0x20).
    let mut with_winder = epson_printer(0, 0);
    with_winder.capabilities["raw_fields"]["TWS"] = json!(1);
    let cap = print_profiles::capabilities(&with_winder).unwrap();
    assert_eq!(cap["fields"]["drop_stop"]["supported"], false);
    assert!(
        cap["fields"]["drop_stop"]["reason"]
            .as_str()
            .unwrap()
            .contains("复卷机")
    );
    let no_cut = print_profiles::capabilities(&epson_printer(0, 0x20)).unwrap();
    assert_eq!(no_cut["fields"]["drop_stop"]["supported"], false);
}

/// A PT-P750W with a laminated tape loaded: model "h" (68h), status bytes 6 and 7 reserved.
fn p750w(width: u8) -> Printer {
    let mut p = brother_printer(1, width);
    p.config.model = "PT-P750W".into();
    p.capabilities["model_code"] = json!(0x68);
    p.capabilities["battery_level"] = json!(0);
    p
}

#[test]
fn settings_offered_for_a_printer_follow_its_model() {
    let modes = |cap: &serde_json::Value| -> Vec<(String, u64, u64)> {
        cap["modes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["id"].as_str().unwrap().to_owned(),
                    m["feed_dpi"].as_u64().unwrap(),
                    m["head_dpi"].as_u64().unwrap(),
                )
            })
            .collect()
    };
    let media = |cap: &serde_json::Value| -> Vec<serde_json::Value> {
        cap["fields"]["expected_media_type"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["value"].clone())
            .collect()
    };
    // The series verified on a device: four modes, fabric and satin, the driver's defaults.
    let wide = print_profiles::capabilities(&brother_printer(1, 12)).unwrap();
    assert_eq!(
        modes(&wide),
        [
            ("standard".to_owned(), 360, 360),
            ("high_resolution".to_owned(), 720, 360),
            ("fast".to_owned(), 180, 360),
            ("high_quality".to_owned(), 360, 360)
        ]
    );
    assert_eq!(wide["fields"]["cut_every_n"]["max"], 99);
    assert_eq!(wide["copies"]["max"], 1000);
    assert_eq!(
        media(&wide),
        [
            json!(null),
            json!(1),
            json!(3),
            json!(20),
            json!(4),
            json!(21),
            json!(17),
            json!(23),
            json!(19),
            json!(22)
        ]
    );
    assert!(
        wide["configuration_sources"]
            .as_array()
            .unwrap()
            .contains(&json!("driver_default"))
    );
    // The 128-pin series: no draft or quality mode, 99 pages between cuts, plain tapes only.
    let narrow = print_profiles::capabilities(&p750w(12)).unwrap();
    assert_eq!(
        modes(&narrow),
        [
            ("standard".to_owned(), 180, 180),
            ("high_resolution".to_owned(), 360, 180)
        ]
    );
    assert_eq!(narrow["modes"][0]["printable_height_points"], 70);
    assert_eq!(narrow["fields"]["cut_every_n"]["max"], 99);
    // The official editor sends at most 200 copies to this series.
    assert_eq!(narrow["copies"]["max"], 200);
    assert_eq!(print_profiles::copies_max(&epson_printer(2, 24)), 1000);
    assert_eq!(
        media(&narrow),
        [
            json!(null),
            json!(1),
            json!(3),
            json!(20),
            json!(4),
            json!(21),
            json!(17),
            json!(23)
        ]
    );
    assert_eq!(
        narrow["configuration_sources"],
        json!(["device", "last_used", "current"])
    );
    // The smallest margin is 14 dots in both series: 1 mm at 360 dpi, 2 mm at 180 dpi.
    let minimum = |cap: &serde_json::Value| cap["fields"]["margin_mm"]["min"].as_f64().unwrap();
    assert!((minimum(&wide) - 14.0 * 25.4 / 360.0).abs() < 1e-9);
    assert!((minimum(&narrow) - 14.0 * 25.4 / 180.0).abs() < 1e-9);
    // What the model lacks is refused by the server as well, never replaced by something else.
    for mode in [PrintMode::Fast, PrintMode::HighQuality] {
        let settings = PrintSettings {
            mode,
            ..Default::default()
        };
        assert!(print_profiles::profile(&p750w(12), &settings).is_err());
        assert!(print_profiles::profile(&brother_printer(1, 12), &settings).is_ok());
    }
    let every_100 = PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(100),
        ..Default::default()
    };
    assert!(print_profiles::brother_options(&every_100, &p750w(12)).is_err());
    assert!(print_profiles::brother_options(&every_100, &brother_printer(1, 12)).is_err());
    // PT-D800W / E800W vs PT-E850TKW / E800T / E800TK: all share wide 560-pin head without
    // print-quality priority; only the E800T/E800TK/E850TKW trio exposes PVC tube (0x12).
    for (model, code, has_pvc) in [
        ("PT-D800W", 0x6E, false),
        ("PT-E800W", 0x74, false),
        ("PT-E850TKW", 0x6D, true),
        ("PT-E800T", 0x6B, true),
        ("PT-E800TK", 0x6C, true),
    ] {
        let mut printer = brother_printer(1, 36);
        printer.config.model = model.into();
        printer.capabilities["model_code"] = json!(code);
        let cap = print_profiles::capabilities(&printer).unwrap();
        assert_eq!(
            modes(&cap),
            [
                ("standard".to_owned(), 360, 360),
                ("high_resolution".to_owned(), 720, 360),
                ("fast".to_owned(), 180, 360)
            ],
            "{model}"
        );
        assert_eq!(cap["modes"][0]["printable_height_points"], 454, "{model}");
        let mut expected_media = vec![
            json!(null),
            json!(1),
            json!(3),
            json!(20),
            json!(4),
            json!(21),
            json!(17),
            json!(23),
            json!(19),
            json!(22),
        ];
        if has_pvc {
            expected_media.push(json!(18));
        }
        assert_eq!(media(&cap), expected_media, "{model}");
        assert_eq!(cap["copies"]["max"], 1000, "{model}");
        assert_eq!(
            cap["configuration_sources"],
            json!(["device", "last_used", "current"]),
            "{model}"
        );
        let quality = PrintSettings {
            mode: PrintMode::HighQuality,
            ..Default::default()
        };
        assert!(
            print_profiles::profile(&printer, &quality).is_err(),
            "{model}"
        );
    }
    // 36 mm tape is a width of the wide series only; a model outside the table has no profile.
    assert!(print_profiles::capabilities(&p750w(36)).is_err());
    let mut unlisted = brother_printer(1, 12);
    unlisted.config.model = "PT-0000".into();
    assert!(print_profiles::capabilities(&unlisted).is_err());
}

#[test]
fn heat_shrink_3_to_1_and_fle_flag_have_dedicated_defaults_capabilities_and_validation() {
    // HS 3:1 across all five sizes (status width codes 5/9/11/21/31; Raster Reference p.21 pins).
    for (width, pins) in [(5, 40), (9, 88), (11, 100), (21, 240), (31, 360)] {
        let p = brother_printer(0x17, width);
        let defaults = print_profiles::defaults(&p).unwrap();
        assert_eq!(defaults.expected_media_type, Some(0x17));
        assert_eq!(defaults.mode, PrintMode::Standard);
        assert_eq!(defaults.cut_mode, CutMode::None);
        assert!(defaults.special_tape_no_cut);
        let (resolved, profile) = print_profiles::resolve(&p, defaults).unwrap();
        assert_eq!(profile.printable_height_points, pins);
        assert_eq!(profile.margin_dots, 28);
        assert_eq!(
            (profile.min_length_dots, profile.max_length_dots),
            (60, 7_087 - 56)
        );
        print_profiles::validate_media(&p, &resolved).unwrap();
        let cap = print_profiles::capabilities(&p).unwrap();
        assert_eq!(cap["fields"]["mode"]["values"], json!(["standard"]));
        assert_eq!(cap["fields"]["cut_mode"]["values"], json!(["none"]));
        assert_eq!(cap["fields"]["half_cut"]["supported"], false);
        assert_eq!(cap["fields"]["chain_print"]["supported"], false);
        assert!(
            (cap["fields"]["margin_mm"]["min"].as_f64().unwrap() - 28.0 * 25.4 / 360.0).abs()
                < 1e-9
        );
    }
    assert!(print_profiles::defaults(&brother_printer(0x17, 12)).is_err());

    // FLe 21 × 45 mm: fixed 254 × 496 dots, fixed 70-dot margin, auto-cut each label only.
    let mut fle = brother_printer(0x13, 21);
    fle.capabilities["media_length_mm"] = json!(45);
    let defaults = print_profiles::defaults(&fle).unwrap();
    assert_eq!(defaults.expected_media_type, Some(0x13));
    assert_eq!(defaults.mode, PrintMode::Standard);
    assert_eq!(defaults.cut_mode, CutMode::EachLabel);
    assert!(
        !defaults.half_cut
            && !defaults.chain_print
            && !defaults.special_tape_no_cut
            && !defaults.mirror
    );
    let (resolved, profile) = print_profiles::resolve(&fle, defaults.clone()).unwrap();
    assert_eq!(profile.printable_height_points, 254);
    assert_eq!(
        (profile.min_length_dots, profile.max_length_dots),
        (496, 496)
    );
    assert_eq!(profile.margin_dots, 70);
    print_profiles::validate_media(&fle, &resolved).unwrap();
    let cap = print_profiles::capabilities(&fle).unwrap();
    assert_eq!(cap["fields"]["mode"]["values"], json!(["standard"]));
    assert_eq!(cap["fields"]["cut_mode"]["values"], json!(["each_label"]));
    for field in [
        "cut_every_n",
        "half_cut",
        "chain_print",
        "special_tape_no_cut",
        "mirror",
        "margin_mm",
    ] {
        assert_eq!(cap["fields"][field]["supported"], false, "{field}");
    }
    assert!(
        (cap["fields"]["margin_mm"]["fixed"].as_f64().unwrap() - 70.0 * 25.4 / 360.0).abs() < 1e-9
    );
    let reject = |mutate: fn(&mut PrintSettings)| {
        let mut s = defaults.clone();
        mutate(&mut s);
        assert!(print_profiles::validate_media(&fle, &s).is_err());
    };
    reject(|s| s.cut_mode = CutMode::AfterJob);
    reject(|s| {
        s.cut_mode = CutMode::None;
        s.special_tape_no_cut = true;
    });
    reject(|s| {
        s.cut_mode = CutMode::EveryN;
        s.cut_every_n = Some(2);
    });
    reject(|s| s.half_cut = true);
    reject(|s| s.chain_print = true);
    reject(|s| s.mirror = true);
    reject(|s| s.mode = PrintMode::Fast);
    reject(|s| s.margin_mm = Some(1.0));
    assert!(print_profiles::defaults(&brother_printer(0x13, 12)).is_err());
    let mut wrong_len = fle.clone();
    wrong_len.capabilities["media_length_mm"] = json!(44);
    assert!(print_profiles::validate_media(&wrong_len, &resolved).is_err());

    // Freshly registered PT-P950NW on special-only widths keeps capabilities readable before sync.
    for width in [5, 11, 21, 31] {
        let cap =
            print_profiles::capabilities(&printer("brother_raster", width, json!({}))).unwrap();
        assert_eq!(cap["native"], true);
    }
    // Plain laminated tape still rejects special-only width 21.
    let tape_settings = PrintSettings {
        mode: PrintMode::Standard,
        expected_media_type: Some(1),
        ..Default::default()
    };
    assert!(print_profiles::validate_media(&brother_printer(1, 21), &tape_settings).is_err());
}

#[test]
fn self_laminating_and_pvc_tube_profiles_follow_official_model_support_and_closure() {
    // PT-P950NW with SL 24 mm and SL 36 mm: standard mode, full/half cut / chain / mirror allowed.
    for (width, pins) in [(24u8, 320u32), (36, 454)] {
        let mut p = brother_printer(0x16, width);
        p.capabilities["tape_color"] = json!(0x80);
        let defaults = print_profiles::defaults(&p).unwrap();
        assert_eq!(defaults.expected_media_type, Some(0x16));
        assert_eq!(defaults.mode, PrintMode::Standard);
        assert_eq!(defaults.cut_mode, CutMode::EachLabel);
        let (resolved, profile) = print_profiles::resolve(&p, defaults.clone()).unwrap();
        assert_eq!(profile.printable_height_points, pins);
        print_profiles::validate_media(&p, &resolved).unwrap();
        // Half-cut is allowed on SL-capable machines with a half-cutter.
        let half = PrintSettings {
            half_cut: true,
            ..resolved
        };
        print_profiles::validate_media(&p, &half).unwrap();
        let cap = print_profiles::capabilities(&p).unwrap();
        assert_eq!(cap["fields"]["mode"]["values"], json!(["standard"]));
        assert_eq!(cap["fields"]["half_cut"]["supported"], true);
        assert_eq!(cap["fields"]["chain_print"]["supported"], true);
        assert_eq!(cap["fields"]["mirror"]["supported"], true);
    }

    // PT-E550W & PT-E720BT support SL 24 mm; PT-P750W & PT-P710BT reject it and hide it.
    for (model, code, half_cut_ok) in [("PT-E550W", 0x66u8, true), ("PT-E720BT", 0x81, false)] {
        let mut p = brother_printer(0x16, 24);
        p.config.model = model.into();
        p.capabilities["model_code"] = json!(code);
        p.capabilities["battery_level"] = json!(0);
        p.capabilities["tape_color"] = json!(0x80);
        let defaults = print_profiles::defaults(&p).unwrap();
        assert_eq!(defaults.expected_media_type, Some(0x16), "{model}");
        print_profiles::validate_media(&p, &defaults).unwrap();
        let cap = print_profiles::capabilities(&p).unwrap();
        assert_eq!(
            cap["fields"]["half_cut"]["supported"], half_cut_ok,
            "{model}"
        );
        assert!(
            cap["fields"]["expected_media_type"]["values"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["value"] == 0x16),
            "{model} should offer SL choice"
        );
    }
    for (model, code) in [("PT-P750W", 0x68u8), ("PT-P710BT", 0x76)] {
        let mut p = brother_printer(0x16, 24);
        p.config.model = model.into();
        p.capabilities["model_code"] = json!(code);
        p.capabilities["battery_level"] = json!(0);
        let cap = print_profiles::capabilities(&p).unwrap();
        assert!(
            !cap["fields"]["expected_media_type"]["values"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["value"] == 0x16),
            "{model} must hide SL choice"
        );
        let sl_req = PrintSettings {
            mode: PrintMode::Standard,
            expected_media_type: Some(0x16),
            ..Default::default()
        };
        assert!(
            print_profiles::brother_options(&sl_req, &p).is_err(),
            "{model}"
        );
    }
}

#[test]
fn fabric_18mm_and_pt_model_tube_flag_capabilities_match_official_specs() {
    let media_values = |cap: &serde_json::Value| -> Vec<serde_json::Value> {
        cap["fields"]["expected_media_type"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["value"].clone())
            .collect()
    };
    let label_of = |cap: &serde_json::Value, val: u64| -> String {
        cap["fields"]["expected_media_type"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["value"] == val)
            .unwrap()["label"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // Fabric choice shows "12/18 mm 布带" on 18+ mm series and "12 mm 布带" on 12 mm-max PT-P300BT.
    let p950_cap = print_profiles::capabilities(&brother_printer(1, 18)).unwrap();
    assert_eq!(label_of(&p950_cap, 4), "12/18 mm 布带");
    let mut p300 = brother_printer(1, 12);
    p300.config.model = "PT-P300BT".into();
    p300.capabilities["model_code"] = json!(0x72);
    p300.capabilities["battery_level"] = json!(0);
    let p300_cap = print_profiles::capabilities(&p300).unwrap();
    assert_eq!(label_of(&p300_cap, 4), "12 mm 布带");

    // PT-E800T enables fabric/satin/flexible, HS 2:1/3:1, and FLe 21x45 mm.
    let mut e800t = brother_printer(0x13, 21);
    e800t.config.model = "PT-E800T".into();
    e800t.capabilities["model_code"] = json!(0x6b);
    e800t.capabilities["media_length_mm"] = json!(45);
    let e800t_def = print_profiles::defaults(&e800t).unwrap();
    assert_eq!(e800t_def.expected_media_type, Some(0x13));
    print_profiles::validate_media(&e800t, &e800t_def).unwrap();
    let e800t_vals = media_values(&print_profiles::capabilities(&e800t).unwrap());
    for expected in [
        json!(4),
        json!(17),
        json!(19),
        json!(20),
        json!(21),
        json!(22),
        json!(23),
    ] {
        assert!(
            e800t_vals.contains(&expected),
            "PT-E800T missing {expected}"
        );
    }

    // PT-P710BT & PT-P715eBT support HS 2:1 (0x11) only; PT-E720BT hides & rejects both HS types.
    for (model, code) in [("PT-P710BT", 0x76u8), ("PT-P715eBT", 0x77)] {
        let mut p = brother_printer(0x11, 12);
        p.config.model = model.into();
        p.capabilities["model_code"] = json!(code);
        p.capabilities["battery_level"] = json!(0);
        let def = print_profiles::defaults(&p).unwrap();
        assert_eq!(def.expected_media_type, Some(0x11), "{model}");
        print_profiles::validate_media(&p, &def).unwrap();
        let vals = media_values(&print_profiles::capabilities(&p).unwrap());
        assert!(vals.contains(&json!(17)), "{model} should offer HS 2:1");
        assert!(!vals.contains(&json!(23)), "{model} must hide HS 3:1");
    }
    let mut e720 = brother_printer(0x11, 12);
    e720.config.model = "PT-E720BT".into();
    e720.capabilities["model_code"] = json!(0x81);
    e720.capabilities["battery_level"] = json!(0);
    let e720_vals = media_values(&print_profiles::capabilities(&e720).unwrap());
    assert!(!e720_vals.contains(&json!(17)) && !e720_vals.contains(&json!(23)));
    assert!(
        print_profiles::brother_options(
            &PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::None,
                special_tape_no_cut: true,
                expected_media_type: Some(0x11),
                ..Default::default()
            },
            &e720
        )
        .is_err()
    );

    // PT-P700 supports HS 2:1 & HS 3:1; PT-H500 supports HS 2:1 only and hides/rejects HS 3:1.
    let mut p700 = brother_printer(0x17, 11);
    p700.config.model = "PT-P700".into();
    p700.capabilities["model_code"] = json!(0x67);
    p700.capabilities["battery_level"] = json!(0);
    let p700_def = print_profiles::defaults(&p700).unwrap();
    assert_eq!(p700_def.expected_media_type, Some(0x17));
    print_profiles::validate_media(&p700, &p700_def).unwrap();
    let p700_vals = media_values(&print_profiles::capabilities(&p700).unwrap());
    assert!(p700_vals.contains(&json!(17)) && p700_vals.contains(&json!(23)));

    let mut h500 = brother_printer(0x17, 11);
    h500.config.model = "PT-H500".into();
    h500.capabilities["model_code"] = json!(0x64);
    h500.capabilities["battery_level"] = json!(0);
    h500.config.media_width_mm = Some(12);
    let h500_vals = media_values(&print_profiles::capabilities(&h500).unwrap());
    assert!(h500_vals.contains(&json!(17)) && !h500_vals.contains(&json!(23)));
    assert!(
        print_profiles::brother_options(
            &PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::None,
                special_tape_no_cut: true,
                expected_media_type: Some(0x17),
                ..Default::default()
            },
            &h500
        )
        .is_err()
    );
}

#[test]
fn brother_pt_profiles_populate_media_shape_and_label_shape_contract() {
    // 1. FLe 21 x 45 mm pre-cut die-cut flag: flag + horizontal cross fold + 7 x 40 mm wrap tail.
    let mut fle = brother_printer(0x13, 21);
    fle.capabilities["media_length_mm"] = json!(45);
    let fle_def = print_profiles::defaults(&fle).unwrap();
    let fle_prof = print_profiles::profile(&fle, &fle_def).unwrap();
    assert_eq!(fle_prof.media_shape.as_deref(), Some("flag"));
    assert_eq!(fle_prof.label_width_mm, Some(21.0));
    assert_eq!(fle_prof.label_length_mm, Some(45.0));
    assert!((fle_prof.length_offset_mm.unwrap() - 70.0 * 25.4 / 360.0).abs() < 1e-12);
    let fle_shape = fle_prof.label_shape.as_ref().expect("FLe label_shape");
    assert_eq!(
        fle_prof.media_shape.as_deref(),
        Some(fle_shape.kind.as_media_shape_str())
    );
    let expected_fle = json!({
        "kind": "flag",
        "tails": { "trailing_mm": 40.0, "trailing_width_mm": 7.0 },
        "folds": [{
            "position_axis": "cross",
            "position_ratio": 0.5,
            "style": "fold",
            "invert_back_panel": true
        }]
    });
    assert_eq!(serde_json::to_value(fle_shape).unwrap(), expected_fle);
    let fle_cap = print_profiles::capabilities(&fle).unwrap();
    assert_eq!(fle_cap["modes"][0]["media_shape"], json!("flag"));
    assert_eq!(fle_cap["modes"][0]["label_shape"], expected_fle);

    // 2. Self-laminating 0x16: canonical cross_start_mm derived from physical opaque strip minus cross_min_margin.
    for (model, model_code, width, expected_cross_start) in [
        ("PT-P950NW", 0x70u8, 24u8, 9.29_f64),
        ("PT-E550W", 0x66, 24, 7.03_f64),
        ("PT-P950NW", 0x70, 36, 13.02_f64),
    ] {
        let mut sl = brother_printer(0x16, width);
        sl.config.model = model.into();
        sl.capabilities["model_code"] = json!(model_code);
        sl.capabilities["tape_color"] = json!(0x80);
        if model == "PT-E550W" {
            sl.capabilities["battery_level"] = json!(0);
        }
        let sl_def = print_profiles::defaults(&sl).unwrap();
        let sl_prof = print_profiles::profile(&sl, &sl_def).unwrap();
        assert_eq!(sl_prof.media_shape.as_deref(), Some("self_laminating"));
        assert_eq!(sl_prof.label_width_mm, None);
        assert_eq!(sl_prof.label_length_mm, None);
        let sl_shape = sl_prof.label_shape.as_ref().expect("SL label_shape");
        assert_eq!(
            sl_prof.media_shape.as_deref(),
            Some(sl_shape.kind.as_media_shape_str())
        );
        let expected_sl = json!({
            "kind": "self_laminating",
            "laminate_zone": {
                "region": { "cross_start_mm": expected_cross_start }
            }
        });
        assert_eq!(
            serde_json::to_value(sl_shape).unwrap(),
            expected_sl,
            "{model} {width}mm"
        );
        let sl_cap = print_profiles::capabilities(&sl).unwrap();
        assert_eq!(sl_cap["modes"][0]["label_shape"], expected_sl);
    }

    // 3. Heat-shrink tubes 2:1 (0x11) and 3:1 (0x17): media_shape="tube", label_shape={kind:"tube"}.
    for (kind, width) in [(0x11u8, 12u8), (0x17, 11)] {
        let tube = brother_printer(kind, width);
        let tube_def = print_profiles::defaults(&tube).unwrap();
        let tube_prof = print_profiles::profile(&tube, &tube_def).unwrap();
        assert_eq!(tube_prof.media_shape.as_deref(), Some("tube"));
        let tube_shape = tube_prof.label_shape.as_ref().expect("tube label_shape");
        assert_eq!(
            tube_prof.media_shape.as_deref(),
            Some(tube_shape.kind.as_media_shape_str())
        );
        assert_eq!(
            serde_json::to_value(tube_shape).unwrap(),
            json!({"kind": "tube"})
        );
    }

    // 4. Plain continuous tapes keep media_shape="continuous" and omit label_shape (legacy compat).
    for (kind, width) in [
        (0x01u8, 12u8),
        (0x03, 12),
        (0x04, 18),
        (0x14, 12),
        (0x15, 24),
    ] {
        let tape = brother_printer(kind, width);
        let tape_def = print_profiles::defaults(&tape).unwrap();
        let tape_prof = print_profiles::profile(&tape, &tape_def).unwrap();
        assert_eq!(
            tape_prof.media_shape.as_deref(),
            Some("continuous"),
            "0x{kind:02x}"
        );
        assert_eq!(tape_prof.label_shape, None, "0x{kind:02x}");
        assert!(
            serde_json::to_value(&tape_prof)
                .unwrap()
                .get("label_shape")
                .is_none()
        );
    }
}
