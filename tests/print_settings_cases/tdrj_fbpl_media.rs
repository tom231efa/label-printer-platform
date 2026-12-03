use super::printer;
use label_printer_platform::{
    print_profiles,
    print_settings::{PrintMode, PrintSettings},
};
use serde_json::json;

#[test]
fn brother_tdrj_tiling_capabilities_and_media_restrictions() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use label_printer_platform::protocol::brother_tdrj;

    let mut td4550 = printer("brother_tdrj", 102, json!({}));
    td4550.config.model = "TD-4550DNWB".into();
    let cap_cont = print_profiles::capabilities(&td4550).unwrap();
    assert_eq!(cap_cont["fields"]["tiling"]["supported"], true);

    let cont_defaults = print_profiles::defaults(&td4550).unwrap();
    assert!(print_profiles::tiling_support(&td4550, &cont_defaults).supported);

    let custom_cont = PrintSettings {
        mode: PrintMode::Standard,
        media_code: Some("custom".into()),
        media_sense: Some("continuous".into()),
        label_width_mm: Some(60.0),
        ..Default::default()
    };
    assert!(print_profiles::tiling_support(&td4550, &custom_cont).supported);

    // Die-cut standard paper reflected in capabilities["loaded_media"]["matched_paper_id"].
    let mut td4550_die = td4550.clone();
    td4550_die.capabilities = json!({
        "loaded_media": {
            "kind": "die_cut",
            "matched_paper_id": 420
        }
    });
    let cap_die = print_profiles::capabilities(&td4550_die).unwrap();
    assert_eq!(cap_die["fields"]["tiling"]["supported"], false);
    assert!(
        cap_die["fields"]["tiling"]["reason"]
            .as_str()
            .unwrap_or("")
            .contains("模切标签")
    );

    // Standard die-cut, custom gap/black_mark (full & partial), and raw die-cut are denied.
    for s in [
        PrintSettings {
            mode: PrintMode::Standard,
            media_code: Some("420".into()),
            ..Default::default()
        },
        PrintSettings {
            mode: PrintMode::Default,
            media_code: Some("420".into()),
            ..Default::default()
        },
        PrintSettings {
            mode: PrintMode::Standard,
            media_code: Some("custom".into()),
            media_sense: Some("gap".into()),
            label_width_mm: Some(50.0),
            label_length_mm: Some(30.0),
            ..Default::default()
        },
        PrintSettings {
            mode: PrintMode::Standard,
            media_code: Some("custom".into()),
            media_sense: Some("black_mark".into()),
            label_width_mm: Some(50.0),
            label_length_mm: Some(30.0),
            ..Default::default()
        },
        PrintSettings {
            mode: PrintMode::Standard,
            media_code: Some("custom".into()),
            media_sense: Some("gap".into()),
            ..Default::default()
        },
        PrintSettings {
            mode: PrintMode::Default,
            media_sense: Some("black_mark".into()),
            ..Default::default()
        },
    ] {
        assert!(
            !print_profiles::tiling_support(&td4550, &s).supported,
            "TD/RJ fixed-length settings must disallow tiling: {s:?}"
        );
        assert!(print_profiles::validate_tiling(&td4550, &s).is_err());
    }

    // Raw 127B blocks: die-cut denied (even with Default mode), continuous allowed.
    let spec = brother_tdrj::find_model("TD-4550DNWB").unwrap();
    let die_raw = brother_tdrj::encode_media_block(
        &brother_tdrj::build_media_block_from_standard_paper(
            spec,
            brother_tdrj::find_paper(spec, 420).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let raw_die_settings = PrintSettings {
        mode: PrintMode::Default,
        media_code: Some("raw".into()),
        media_block_base64: Some(STANDARD.encode(die_raw)),
        ..Default::default()
    };
    assert!(!print_profiles::tiling_support(&td4550, &raw_die_settings).supported);

    let cont_paper = brother_tdrj::papers_for_model(spec)
        .iter()
        .find(|p| p.sensor_mode == brother_tdrj::MediaSensorMode::Continuous)
        .unwrap();
    let cont_raw = brother_tdrj::encode_media_block(
        &brother_tdrj::build_media_block_from_standard_paper(spec, cont_paper).unwrap(),
    )
    .unwrap();
    let raw_cont_settings = PrintSettings {
        mode: PrintMode::Standard,
        media_code: Some("raw".into()),
        media_block_base64: Some(STANDARD.encode(cont_raw)),
        ..Default::default()
    };
    assert!(print_profiles::tiling_support(&td4550, &raw_cont_settings).supported);

    // Unmatched device-reported die-cut roll when caller has not overridden media settings.
    let mut td4550_unmatched = td4550.clone();
    td4550_unmatched.capabilities = json!({
        "loaded_media": {
            "kind": "die_cut",
            "matched_paper_id": null
        }
    });
    let unset = PrintSettings {
        mode: PrintMode::Standard,
        media_code: None,
        ..Default::default()
    };
    assert!(!print_profiles::tiling_support(&td4550_unmatched, &unset).supported);
    assert!(print_profiles::validate_tiling(&td4550_unmatched, &unset).is_err());
}

#[test]
fn brother_fbpl_media_shape_and_uhf_rfid_constraints_and_shape_contract() {
    use label_printer_platform::print_profiles::{
        KeepoutEnforcement, KeepoutZone, KeepoutZoneKind, LabelShape, LabelShapeKind, ShapeRect,
    };

    let fbpl = |model: &str| {
        let mut p = printer("brother_fbpl", 60, json!({}));
        p.config.model = model.into();
        p
    };

    // Continuous media_sense reports media_shape="continuous" (not hardcoded "rectangular").
    let td4520 = fbpl("TD-4520TN");
    let base = print_profiles::defaults(&td4520).unwrap();
    let cont_prof = print_profiles::profile(
        &td4520,
        &PrintSettings {
            media_sense: Some("continuous".into()),
            gap_mm: None,
            gap_offset_mm: None,
            ..base.clone()
        },
    )
    .unwrap();
    assert_eq!(cont_prof.media_shape.as_deref(), Some("continuous"));
    assert_eq!(cont_prof.label_shape, None);

    for sense in ["gap", "black_mark"] {
        let fixed_prof = print_profiles::profile(
            &td4520,
            &PrintSettings {
                media_sense: Some(sense.into()),
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(fixed_prof.media_shape.as_deref(), Some("rectangular"));
        assert_eq!(fixed_prof.label_shape, None);
    }

    // Mobile RJ-2055WB (continuous default) surfaces media_shape="continuous" in capabilities.
    let rj2055 = fbpl("RJ-2055WB");
    let cap_rj = print_profiles::capabilities(&rj2055).unwrap();
    assert_eq!(cap_rj["modes"][0]["media_shape"], "continuous");

    // All four official UHF RFID models enforce continuous/pitch constraints and populate label_shape.
    for model in ["TD-4650TNWBR", "TD-4750TNWBR", "TJ-4021TNR", "TJ-4121TNR"] {
        let p = fbpl(model);
        let cap = print_profiles::capabilities(&p).unwrap();
        assert_eq!(cap["fields"]["rfid_media"]["supported"], true, "{model}");
        assert_eq!(
            cap["fields"]["rfid_media"]["min_pitch_mm"], 15.875,
            "{model}"
        );
        assert_eq!(
            cap["fields"]["rfid_media"]["disallowed_media_sense"],
            json!(["continuous"]),
            "{model}"
        );
        assert_eq!(
            cap["fields"]["rfid_media"]["encoding_supported"], false,
            "{model}"
        );

        let def = print_profiles::defaults(&p).unwrap();
        let err_cont = print_profiles::profile(
            &p,
            &PrintSettings {
                rfid_media: Some(true),
                media_sense: Some("continuous".into()),
                gap_mm: None,
                gap_offset_mm: None,
                ..def.clone()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(err_cont.contains("连续纸"), "{model}: {err_cont}");

        let err_pitch = print_profiles::profile(
            &p,
            &PrintSettings {
                rfid_media: Some(true),
                media_sense: Some("gap".into()),
                label_length_mm: Some(12.0),
                gap_mm: Some(3.0),
                ..def.clone()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(err_pitch.contains("节距"), "{model}: {err_pitch}");

        // > 25.4 mm label: advisory RfidInlay zone starts at 12.7 mm setback from leading edge.
        let prof_long = print_profiles::profile(
            &p,
            &PrintSettings {
                rfid_media: Some(true),
                media_sense: Some("gap".into()),
                label_length_mm: Some(40.0),
                gap_mm: Some(3.0),
                ..def.clone()
            },
        )
        .unwrap();
        assert_eq!(prof_long.media_shape.as_deref(), Some("rectangular"));
        assert_eq!(
            prof_long.label_shape,
            Some(LabelShape {
                keepout_zones: vec![KeepoutZone {
                    kind: KeepoutZoneKind::RfidInlay,
                    enforcement: Some(KeepoutEnforcement::Warn),
                    rect: Some(ShapeRect {
                        feed_start_mm: Some(12.7),
                        ..Default::default()
                    }),
                    circle: None,
                    corner_radius_mm: None,
                }],
                ..LabelShape::new(LabelShapeKind::Rectangular)
            })
        );

        // <= 25.4 mm label with pitch >= 15.875 mm: advisory RfidInlay zone omits feed_start_mm.
        let prof_short = print_profiles::profile(
            &p,
            &PrintSettings {
                rfid_media: Some(true),
                media_sense: Some("black_mark".into()),
                label_length_mm: Some(20.0),
                gap_mm: Some(3.0),
                ..def
            },
        )
        .unwrap();
        assert_eq!(
            prof_short.label_shape,
            Some(LabelShape {
                keepout_zones: vec![KeepoutZone {
                    kind: KeepoutZoneKind::RfidInlay,
                    enforcement: Some(KeepoutEnforcement::Warn),
                    rect: Some(ShapeRect::default()),
                    circle: None,
                    corner_radius_mm: None,
                }],
                ..LabelShape::new(LabelShapeKind::Rectangular)
            })
        );
    }

    // Non-RFID sibling models still report rfid_media.supported=false and reject rfid_media=true.
    for model in ["TD-4650TNWB", "TJ-4021TN"] {
        let p = fbpl(model);
        let cap = print_profiles::capabilities(&p).unwrap();
        assert_eq!(cap["fields"]["rfid_media"]["supported"], false, "{model}");
        let def = print_profiles::defaults(&p).unwrap();
        assert!(
            print_profiles::profile(
                &p,
                &PrintSettings {
                    rfid_media: Some(true),
                    ..def
                },
            )
            .is_err()
        );
    }
}
