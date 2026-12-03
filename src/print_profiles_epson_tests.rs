use super::*;
use crate::{
    model::PrinterInput,
    print_profiles::{FoldLineStyle, LabelShapeKind, ShapeAxis},
};
use serde_json::{Value, json};

fn epson_printer(model: &str, width: u8, capabilities: Value) -> Printer {
    Printer {
        id: format!("test-{model}"),
        config: PrinterInput {
            name: model.into(),
            manufacturer: "Epson".into(),
            model: model.into(),
            location: "Test".into(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(width),
            enabled: true,
        },
        capabilities,
        status: "ready".into(),
        last_seen: Some(1),
        last_error: None,
        created_at: 1,
    }
}

#[test]
fn epson_special_media_profiles_populate_label_shape_fixed_dims_and_cut_rules() {
    // 0) Default ordinary continuous tape leaves label_shape = None (backward compatibility).
    let base_z5 = epson_printer("LW-Z5000", 24, json!({}));
    let def_p = profile(&base_z5, &defaults(&base_z5).unwrap()).unwrap();
    assert_eq!(def_p.label_shape, None);
    assert_eq!(def_p.media_shape, None);

    // 1) LW-Z900 36 mm die-cut TR=96 (Round), TR=97 (Oval), TR=98 (Rectangular).
    for (tr, kind, shape_str, fixed_len, len_mm) in [
        (96u8, LabelShapeKind::Round, "round", 354u32, 25.4f64),
        (97, LabelShapeKind::Oval, "oval", 538, 38.1),
        (98, LabelShapeKind::Rectangular, "rectangular", 538, 38.1),
    ] {
        let mut st_raw = [0u8; 20];
        st_raw[0] = 20;
        st_raw[3] = 6;
        st_raw[4] = tr;
        let st = epson::parse_status_20_78("LW-Z900", &st_raw).unwrap();
        let p = epson_printer("LW-Z900", 36, serde_json::to_value(&st).unwrap());
        let prof = profile(&p, &defaults(&p).unwrap()).unwrap();
        let shape = prof.label_shape.as_ref().expect("label_shape required");
        assert_eq!(shape.kind, kind);
        assert_eq!(shape.corner_radius_mm, None);
        assert_eq!(prof.media_shape.as_deref(), Some(shape_str));
        assert_eq!(prof.printable_height_points, 354);
        assert_eq!(prof.min_length_dots, fixed_len);
        assert_eq!(prof.max_length_dots, fixed_len);
        assert_eq!(prof.label_width_mm, Some(25.4));
        assert_eq!(prof.label_length_mm, Some(len_mm));
        // Printable dimensions must stay strictly within nominal die-cut label dimensions.
        let print_h_mm = f64::from(prof.printable_height_points) * 25.4 / 360.0;
        let print_l_mm = f64::from(prof.max_length_dots) * 25.4 / 360.0;
        assert!(print_h_mm <= 25.4 && print_l_mm <= len_mm);
        assert!((print_h_mm + 2.0 * prof.cross_min_margin_mm - 25.4).abs() < 1e-6);
        assert!((print_l_mm + 2.0 * prof.length_offset_mm.unwrap() - len_mm).abs() < 1e-6);
    }

    // 2) Pro100 pre-cut (PRO_OPT & 0x80), die-cut TR=84, and 50 mm shrink tube TR=82.
    let st_pre =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x80, 5, 0, 0]).unwrap();
    let p_pre = epson_printer("Pro100", 100, serde_json::to_value(&st_pre).unwrap());
    let prof_pre = profile(&p_pre, &defaults(&p_pre).unwrap()).unwrap();
    assert_eq!(
        prof_pre.label_shape.as_ref().map(|s| s.kind),
        Some(LabelShapeKind::Rectangular)
    );
    assert_eq!(prof_pre.printable_height_points, 968);
    assert_eq!(
        (prof_pre.min_length_dots, prof_pre.max_length_dots),
        (413, 413)
    );
    assert_eq!(
        (prof_pre.label_width_mm, prof_pre.label_length_mm),
        (Some(90.0), Some(45.0))
    );

    let st_dc1 =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 84, 0, 0, 0, 0, 5, 0, 0]).unwrap();
    let p_dc1 = epson_printer("Pro100", 100, serde_json::to_value(&st_dc1).unwrap());
    let prof_dc1 = profile(&p_dc1, &defaults(&p_dc1).unwrap()).unwrap();
    assert_eq!(prof_dc1.printable_height_points, 1038);
    assert_eq!(prof_dc1.max_length_dots, 1654);
    assert_eq!(prof_dc1.media_shape.as_deref(), Some("rectangular"));

    let st_t50 =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x21, 82, 0, 0, 0, 0, 5, 0, 0]).unwrap();
    let p_t50 = epson_printer("Pro100", 50, serde_json::to_value(&st_t50).unwrap());
    let prof_t50 = profile(&p_t50, &defaults(&p_t50).unwrap()).unwrap();
    assert_eq!(prof_t50.printable_height_points, 472);
    assert_eq!(prof_t50.media_shape.as_deref(), Some("tube"));
    assert_eq!(
        prof_t50.label_shape.as_ref().map(|s| s.kind),
        Some(LabelShapeKind::Tube)
    );

    // 3) TR=16 self-laminating 24 mm -> laminate_zone inside printable; TR=17 folder -> cross center fold.
    let mut z5 = [0u8; 78];
    z5[0] = 78;
    z5[3] = 5;
    z5[4] = 16;
    let st_sl = epson::parse_status_20_78("LW-Z5000", &z5).unwrap();
    let p_sl = epson_printer("LW-Z5000", 24, serde_json::to_value(&st_sl).unwrap());
    let prof_sl = profile(&p_sl, &defaults(&p_sl).unwrap()).unwrap();
    let shape_sl = prof_sl.label_shape.as_ref().unwrap();
    assert_eq!(shape_sl.kind, LabelShapeKind::SelfLaminating);
    let lam = shape_sl.laminate_zone.as_ref().unwrap();
    assert!(!lam.outside_printable);
    assert_eq!(lam.region.cross_start_mm, Some(5.1));

    z5[4] = 17;
    let st_fld = epson::parse_status_20_78("LW-Z5000", &z5).unwrap();
    let p_fld = epson_printer("LW-Z5000", 24, serde_json::to_value(&st_fld).unwrap());
    let prof_fld = profile(&p_fld, &defaults(&p_fld).unwrap()).unwrap();
    let shape_fld = prof_fld.label_shape.as_ref().unwrap();
    assert_eq!(shape_fld.kind, LabelShapeKind::Folder);
    assert_eq!(shape_fld.folds.len(), 1);
    assert_eq!(shape_fld.folds[0].position_axis, ShapeAxis::Cross);
    assert_eq!(shape_fld.folds[0].position_ratio, Some(0.5));
    assert_eq!(shape_fld.folds[0].style, Some(FoldLineStyle::Fold));
    assert_eq!(shape_fld.folds[0].invert_back_panel, Some(true));
    assert!(shape_fld.tab.is_none());

    // 4) LW-Z5000 TR=151 BTK=100 (self-lam, no EachLabel) and BTK=104 (tube).
    let mut br = [0u8; 78];
    br[0] = 78;
    br[3] = 0x57;
    br[4] = 151;
    br[20] = 0x10;
    br[33] = 1;
    br[59..61].copy_from_slice(&100u16.to_be_bytes());
    br[61] = 2;
    let st_b100 = epson::parse_status_20_78("LW-Z5000", &br).unwrap();
    let p_b100 = epson_printer("LW-Z5000", 50, serde_json::to_value(&st_b100).unwrap());
    let def_b100 = defaults(&p_b100).unwrap();
    assert_eq!(def_b100.cut_mode, CutMode::AfterJob);
    let prof_b100 = profile(&p_b100, &def_b100).unwrap();
    assert_eq!(prof_b100.printable_height_points, 52);
    assert_eq!(
        (prof_b100.min_length_dots, prof_b100.max_length_dots),
        (128, 128)
    );
    let lam100 = prof_b100
        .label_shape
        .as_ref()
        .unwrap()
        .laminate_zone
        .as_ref()
        .unwrap();
    assert!(lam100.outside_printable);
    assert_eq!(lam100.region.cross_start_mm, Some(4.3));
    assert_eq!(lam100.region.cross_end_mm, Some(19.0));
    let cap_b100 = capabilities(&p_b100).unwrap();
    assert_eq!(
        cap_b100["fields"]["cut_mode"]["values"],
        json!(["after_job", "none"])
    );
    assert_eq!(cap_b100["fields"]["cut_every_n"]["supported"], false);
    assert_eq!(cap_b100["fields"]["drop_stop"]["supported"], false);

    br[59..61].copy_from_slice(&104u16.to_be_bytes());
    let st_b104 = epson::parse_status_20_78("LW-Z5000", &br).unwrap();
    let p_b104 = epson_printer("LW-Z5000", 50, serde_json::to_value(&st_b104).unwrap());
    let prof_b104 = profile(&p_b104, &defaults(&p_b104).unwrap()).unwrap();
    assert_eq!(prof_b104.printable_height_points, 288);
    assert_eq!(prof_b104.max_length_dots, 59);
    assert_eq!(
        prof_b104.label_shape.as_ref().map(|s| s.kind),
        Some(LabelShapeKind::Tube)
    );
}

#[test]
fn big_roll_short_die_cut_blocks_each_label_and_every_n_across_caps_validation_and_automation() {
    for btk in [100u16, 101] {
        let mut raw = [0u8; 78];
        raw[0] = 78;
        raw[3] = 0x57;
        raw[4] = 151;
        raw[20] = 0x10;
        raw[33] = 1;
        raw[59..61].copy_from_slice(&btk.to_be_bytes());
        raw[61] = 2;
        let status = epson::parse_status_20_78("LW-Z5000", &raw).unwrap();
        let printer = epson_printer("LW-Z5000", 50, serde_json::to_value(&status).unwrap());
        let caps = capabilities(&printer).unwrap();
        assert_eq!(
            caps["fields"]["cut_mode"]["values"],
            json!(["after_job", "none"]),
            "BTK={btk}"
        );
        assert_eq!(caps["fields"]["cut_every_n"]["supported"], false);

        let base = defaults(&printer).unwrap();
        assert_eq!(base.cut_mode, CutMode::AfterJob);
        assert!(validate_media(&printer, &base).is_ok());

        let mut none_cut = base.clone();
        none_cut.cut_mode = CutMode::None;
        assert!(validate_media(&printer, &none_cut).is_ok());

        let mut each_cut = base.clone();
        each_cut.cut_mode = CutMode::EachLabel;
        assert!(validate_media(&printer, &each_cut).is_err(), "BTK={btk}");

        for n in [1u16, 2] {
            let mut every_n = base.clone();
            every_n.cut_mode = CutMode::EveryN;
            every_n.cut_every_n = Some(n);
            assert!(
                validate_media(&printer, &every_n).is_err(),
                "BTK={btk} N={n} must be rejected"
            );
            let proposal =
                crate::print_automation::configure(&printer, "current", Some(every_n), None)
                    .unwrap();
            assert_eq!(proposal["apply_allowed"], true, "BTK={btk} N={n}");
            assert_eq!(proposal["proposed_settings"]["cut_mode"], "after_job");
            assert!(proposal["proposed_settings"]["cut_every_n"].is_null());
        }
    }
    // Longer big-roll die-cut (BTK=102) still allows each_label and every_n.
    let mut raw = [0u8; 78];
    raw[0] = 78;
    raw[3] = 0x57;
    raw[4] = 151;
    raw[20] = 0x10;
    raw[33] = 1;
    raw[59..61].copy_from_slice(&102u16.to_be_bytes());
    raw[61] = 2;
    let status = epson::parse_status_20_78("LW-Z5000", &raw).unwrap();
    let printer = epson_printer("LW-Z5000", 50, serde_json::to_value(&status).unwrap());
    let caps = capabilities(&printer).unwrap();
    assert_eq!(
        caps["fields"]["cut_mode"]["values"],
        json!(["each_label", "after_job", "every_n", "none"])
    );
    assert_eq!(caps["fields"]["cut_every_n"]["supported"], true);
    let mut every_n = defaults(&printer).unwrap();
    every_n.cut_mode = CutMode::EveryN;
    every_n.cut_every_n = Some(2);
    assert!(validate_media(&printer, &every_n).is_ok());
}

#[test]
fn half_cut_error_detection_requires_both_model_and_media_half_cut_support() {
    let z5000_status = |width_code: u8, tr: u8, t8o: u8, is_big_roll: bool, btk: u16| {
        let mut raw = [0u8; 78];
        raw[0] = 78;
        raw[3] = width_code;
        raw[4] = tr;
        raw[20] = if is_big_roll { 0x10 } else { 0 };
        raw[22] = t8o;
        raw[33] = u8::from(is_big_roll);
        if is_big_roll {
            raw[59..61].copy_from_slice(&btk.to_be_bytes());
            raw[61] = 2;
        }
        epson::parse_status_20_78("LW-Z5000", &raw).unwrap()
    };

    // Regular 24 mm tape allows half-cut -> supported: true with NO contradictory reason.
    let ok_status = z5000_status(5, 0, 0, false, 0);
    let ok_printer = epson_printer("LW-Z5000", 24, serde_json::to_value(&ok_status).unwrap());
    let ok_caps = capabilities(&ok_printer).unwrap();
    assert_eq!(
        ok_caps["fields"]["half_cut_error_detection"]["supported"],
        true
    );
    assert!(
        ok_caps["fields"]["half_cut_error_detection"]
            .get("reason")
            .is_none(),
        "supported option must not carry unsupported reason: {}",
        ok_caps["fields"]["half_cut_error_detection"]
    );
    let mut with_det = defaults(&ok_printer).unwrap();
    with_det.half_cut_error_detection = true;
    assert!(validate_media(&ok_printer, &with_det).is_ok());

    // Media that forbids half-cut or full-cut must hide, reject, and auto-clear detection.
    let cases = [
        ("TR=146 ribbon", 3u8, 12u8, 146u8, 0u8, false, 0u16),
        ("TR=151 BTK=102 big-roll", 0x57, 50, 151, 0, true, 102),
        ("TR=16 self-lam", 5, 24, 16, 0, false, 0),
        ("TR=116 shrink tube", 3, 12, 116, 0, false, 0),
        ("T8O no-half-cut", 5, 24, 0, 0x10, false, 0),
        ("T8O no-full-cut", 5, 24, 0, 0x20, false, 0),
    ];
    for (label, width_code, width_mm, tr, t8o, is_big_roll, btk) in cases {
        let status = z5000_status(width_code, tr, t8o, is_big_roll, btk);
        let printer = epson_printer("LW-Z5000", width_mm, serde_json::to_value(&status).unwrap());
        let caps = capabilities(&printer).unwrap();
        let field = &caps["fields"]["half_cut_error_detection"];
        assert_eq!(field["supported"], false, "{label}");
        let reason = field["reason"].as_str().unwrap_or("");
        assert!(
            !reason.is_empty() && !reason.contains("该机型不支持"),
            "{label}: unexpected reason {reason:?}"
        );

        let mut det = defaults(&printer).unwrap();
        det.half_cut_error_detection = true;
        assert!(
            validate_media(&printer, &det).is_err(),
            "{label}: half_cut_error_detection=true must be rejected"
        );

        let proposal =
            crate::print_automation::configure(&printer, "current", Some(det), None).unwrap();
        assert_eq!(proposal["apply_allowed"], true, "{label}: {proposal}");
        assert_eq!(
            proposal["proposed_settings"]["half_cut_error_detection"], false,
            "{label}"
        );
    }
}

#[test]
fn observed_width_drives_profile_and_warns_when_registered_width_differs() {
    // LW-Z5000 registered 24 mm, probed with 12 mm normal tape (width_code = 3).
    let mut raw = [0u8; 78];
    raw[0] = 78;
    raw[3] = 3; // 12 mm
    raw[4] = 0; // Normal
    let st = epson::parse_status_20_78("LW-Z5000", &raw).unwrap();
    assert_eq!(st.media_width_mm, Some(12));
    let p = epson_printer("LW-Z5000", 24, serde_json::to_value(&st).unwrap());

    let def = defaults(&p).unwrap();
    let prof = profile(&p, &def).unwrap();
    assert_eq!(prof.tape_width_mm, 12.0);
    assert_eq!(prof.printable_height_points, 120);

    let caps = capabilities(&p).unwrap();
    let modes = caps["modes"].as_array().unwrap();
    assert!(!modes.is_empty());
    for m in modes {
        assert_eq!(m["tape_width_mm"], json!(12.0));
        assert_eq!(m["printable_height_points"], json!(120));
    }
    let warnings: Vec<&str> = caps["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        warnings.contains(&"装载与登记带宽不符"),
        "expected registered mismatch warning, got {warnings:?}"
    );
    // Live print validation must STILL reject until registered width matches loaded tape.
    assert!(validate_media(&p, &def).is_err());

    // Unprobed printer falls back to registered 24 mm with no mismatch warning.
    let unprobed = epson_printer("LW-Z5000", 24, json!({}));
    let prof_unprobed = profile(&unprobed, &defaults(&unprobed).unwrap()).unwrap();
    assert_eq!(prof_unprobed.tape_width_mm, 24.0);
    assert_eq!(prof_unprobed.printable_height_points, 240);
    assert!(
        !capabilities(&unprobed).unwrap()["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "装载与登记带宽不符")
    );
}
