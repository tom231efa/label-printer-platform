//! Integration tests for Brother QL & QL2 special-shape labels (B2 group):
//! S-10 (QL-580N/QL-700 12dia margin consistency), S-18 (QL 62x60/62x75 & QL-1115NWB DT),
//! S-25 (57x26pricetag naming), S-07 (QL2 shape geometry, unknown BSON chip fallback, supplies
//! kind), and S-08 (QL/QL2 round & 58dia center-hole raster masks).

use label_printer_platform::{
    model::{Printer, PrinterInput},
    print_profiles::{
        self, FoldLine, FoldLineStyle, KeepoutEnforcement, KeepoutZoneKind, LabelShape,
        LabelShapeKind, LabelTails, ShapeAxis,
    },
    print_settings::{PrintMode, PrintSettings},
    protocol::{
        brother_ql::{
            self, QL_600, QL_700, QL_800, QL_810W, QL_820NWB, QL_1100, QL_1110NWB, QL_1115NWB,
            QlPrintOptions, QlStatus,
        },
        brother_ql2::{self, QL_2150NWB, QL_4150NWB, Ql2MediaChipV1},
    },
    supplies,
};
use serde_json::{Value, json};

fn fixture_printer(
    adapter: &str,
    model: &str,
    media_width_mm: Option<u8>,
    capabilities: Value,
) -> Printer {
    Printer {
        id: format!("b2-fixture-{adapter}-{model}"),
        config: PrinterInput {
            name: format!("Fixture {model}"),
            manufacturer: "Brother".into(),
            model: model.into(),
            location: "Test only".into(),
            adapter: adapter.into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm,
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
fn s10_legacy_ql_12dia_margin_fields_are_consistent_across_modes() {
    let expected_mm = 35.0 * 25.4 / 300.0;

    for model in ["QL-580N", "QL-700"] {
        let printer = fixture_printer(
            "brother_ql",
            model,
            Some(12),
            json!({ "loaded_media": { "matched_code": "12dia" } }),
        );
        let caps = print_profiles::capabilities(&printer).unwrap();
        let modes = caps["modes"].as_array().unwrap();
        assert_eq!(modes.len(), 3, "{model} should expose 3 modes");

        let std_mode = &modes[0];
        assert_eq!(std_mode["margin_dots"], 35);
        assert_eq!(std_mode["min_margin_dots"], 35);
        assert_eq!(std_mode["max_margin_dots"], 35);
        assert!(
            (std_mode["actual_margin_mm"].as_f64().unwrap() - expected_mm).abs() < 1e-6,
            "{model} standard actual_margin_mm"
        );
        assert!(
            std_mode["limitations"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str().is_some_and(|s| s.contains("3.0 mm"))),
            "{model} limitations should report fixed 3.0 mm margin"
        );

        let hr_mode = modes
            .iter()
            .find(|m| m["id"] == "high_resolution")
            .expect("high_resolution mode");
        assert_eq!(hr_mode["margin_dots"], 70);
        assert_eq!(hr_mode["min_margin_dots"], 70);
        assert_eq!(hr_mode["max_margin_dots"], 70);
        assert!(
            (hr_mode["actual_margin_mm"].as_f64().unwrap() - expected_mm).abs() < 1e-6,
            "{model} high-res actual_margin_mm"
        );

        let margin_field = &caps["fields"]["margin_mm"];
        assert_eq!(margin_field["supported"], false);
        assert_eq!(margin_field["adjustable"], false);
        assert!((margin_field["fixed"].as_f64().unwrap() - expected_mm).abs() < 1e-6);
        assert!((margin_field["min"].as_f64().unwrap() - expected_mm).abs() < 1e-6);
        assert!((margin_field["max"].as_f64().unwrap() - expected_mm).abs() < 1e-6);
        assert!(margin_field["reason"].as_str().unwrap().contains("3.0 mm"));
        assert_eq!(margin_field["reason"], margin_field["note"]);

        // Submitting explicit invalid margin reports the real fixed margin instead of 0.
        let mut bad = print_profiles::defaults(&printer).unwrap();
        bad.margin_mm = Some(5.0);
        let err = print_profiles::profile(&printer, &bad)
            .unwrap_err()
            .to_string();
        assert!(err.contains("3.0 mm"), "unexpected error: {err}");

        // Legacy 0.0 and exact fixed mm both resolve cleanly to 35 dots (70 at 600 dpi).
        for (mode, margin_in, want_dots) in [
            (PrintMode::Standard, Some(expected_mm), 35),
            (PrintMode::Standard, Some(0.0), 35),
            (PrintMode::HighResolution, Some(expected_mm), 70),
        ] {
            let mut s = print_profiles::defaults(&printer).unwrap();
            s.mode = mode;
            s.margin_mm = margin_in;
            let (resolved, prof) = print_profiles::resolve(&printer, s).unwrap();
            assert_eq!(prof.margin_dots, want_dots);
            assert_eq!(prof.min_margin_dots, want_dots);
            assert_eq!(prof.max_margin_dots, want_dots);
            assert!((resolved.margin_mm.unwrap() - expected_mm).abs() < 1e-6);
        }
    }

    // Modern QL models still fix 12dia margin at 0 mm.
    let modern = fixture_printer(
        "brother_ql",
        "QL-820NWB",
        Some(12),
        json!({ "loaded_media": { "matched_code": "12dia" } }),
    );
    let caps = print_profiles::capabilities(&modern).unwrap();
    assert_eq!(caps["modes"][0]["margin_dots"], 0);
    assert_eq!(caps["modes"][0]["min_margin_dots"], 0);
    assert_eq!(caps["modes"][0]["max_margin_dots"], 0);
    assert_eq!(caps["fields"]["margin_mm"]["fixed"], 0.0);
    assert_eq!(
        caps["fields"]["margin_mm"]["reason"],
        "模切标签边距固定为 0"
    );
}

fn ql_status_frame(model: &brother_ql::QlModel, media_type: u8, width: u8, length: u8) -> QlStatus {
    let mut raw = [0_u8; 32];
    raw[0] = 0x80;
    raw[1] = 0x20;
    raw[2] = 0x42;
    raw[3] = model.series_code;
    raw[4] = model.model_code;
    raw[5] = 0x30;
    raw[6] = model.protocol.status_byte6_reserved;
    raw[10] = width;
    raw[11] = media_type;
    raw[14] = model.protocol.status_byte14_sensor.unwrap_or(0x00);
    raw[17] = length;
    raw[18] = 0x00;
    brother_ql::parse_status(&raw).unwrap()
}

#[test]
fn s18_ql800_and_820nwb_support_62x60_and_62x75_exclusively() {
    for model in [&QL_800, &QL_820NWB] {
        let m60 = brother_ql::find_media(model, "62x60").unwrap();
        assert_eq!(m60.id, 388);
        assert_eq!(m60.wire_media_type(), 0x0B);
        assert_eq!(m60.wire_width_mm, 62);
        assert_eq!(m60.wire_length_for(model), 61);
        assert_eq!(
            (
                m60.left_margin_pins,
                m60.printable_pins,
                m60.right_margin_pins
            ),
            (12, 696, 12)
        );
        assert_eq!(m60.printable_length_dots_300, Some(645));
        assert_eq!(
            brother_ql::find_by_status(model, 0x0B, 62, 61).map(|m| m.code),
            Some("62x60")
        );
        let info60 = brother_ql::build_print_info(model, m60, 645, true, false);
        assert_eq!(&info60[4..7], &[0x0B, 62, 61]);

        let m75 = brother_ql::find_media(model, "62x75").unwrap();
        assert_eq!(m75.id, 389);
        assert_eq!(m75.wire_media_type(), 0x0B);
        assert_eq!(m75.wire_width_mm, 62);
        assert_eq!(m75.wire_length_for(model), 75);
        assert_eq!(
            (
                m75.left_margin_pins,
                m75.printable_pins,
                m75.right_margin_pins
            ),
            (12, 696, 12)
        );
        assert_eq!(m75.printable_length_dots_300, Some(820));
        assert_eq!(
            brother_ql::find_by_status(model, 0x0B, 62, 75).map(|m| m.code),
            Some("62x75")
        );
        let info75 = brother_ql::build_print_info(model, m75, 820, true, false);
        assert_eq!(&info75[4..7], &[0x0B, 62, 75]);
    }

    for model in [
        &QL_810W,
        &QL_600,
        &QL_700,
        &QL_1100,
        &QL_1110NWB,
        &QL_1115NWB,
    ] {
        assert!(
            brother_ql::find_media(model, "62x60").is_err(),
            "{} must not support 62x60",
            model.name
        );
        assert!(
            brother_ql::find_media(model, "62x75").is_err(),
            "{} must not support 62x75",
            model.name
        );
    }
}

#[test]
fn s18_ql1115nwb_dt_rolls_wire_encoding_status_and_validation() {
    let expected = [
        (
            "dt90",
            465_u16,
            0x8A_u8,
            90_u8,
            0_u8,
            (145, 1_026, 125),
            None,
            35_u16,
        ),
        ("dt102", 466, 0x8A, 102, 0, (76, 1_164, 56), None, 35),
        (
            "dt102x51",
            467,
            0x8B,
            102,
            51,
            (76, 1_164, 56),
            Some(526),
            36,
        ),
        (
            "dt102x152",
            468,
            0x8B,
            102,
            152,
            (76, 1_164, 56),
            Some(1_660),
            72,
        ),
    ];

    for (code, id, wire_type, w, l, pins, len_dots, expected_margin) in expected {
        let media = brother_ql::find_media(&QL_1115NWB, code).unwrap();
        assert_eq!(media.id, id);
        assert!(media.is_dt);
        assert_eq!(media.wire_media_type(), wire_type);
        assert_eq!(media.wire_width_mm, w);
        assert_eq!(media.wire_length_for(&QL_1115NWB), l);
        assert_eq!(
            (
                media.left_margin_pins,
                media.printable_pins,
                media.right_margin_pins
            ),
            pins
        );
        assert_eq!(media.printable_length_dots_300, len_dots);
        assert_eq!(
            QlPrintOptions::default()
                .resolved_margin_dots(&QL_1115NWB, media)
                .unwrap(),
            expected_margin
        );

        let info =
            brother_ql::build_print_info(&QL_1115NWB, media, len_dots.unwrap_or(500), true, false);
        assert_eq!(&info[4..7], &[wire_type, w, l]);

        // Status frame with 0x8A/0x8B resolves to the DT entry and is printable.
        let status = ql_status_frame(&QL_1115NWB, wire_type, w, l);
        let summary = brother_ql::summarize(&status);
        assert!(summary.can_print, "{code} status should be printable");
        assert_eq!(summary.loaded_media.matched_code.as_deref(), Some(code));

        // Other models reject DT media both in catalog lookup and in status matching.
        for other in [&QL_1100, &QL_1110NWB, &QL_820NWB] {
            assert!(brother_ql::find_media(other, code).is_err());
            assert!(brother_ql::find_by_status(other, wire_type, w, l).is_none());
        }
    }

    // DK 102 stays preferred for width-only continuous lookup; 90 mm resolves dt90 on QL-1115NWB.
    assert_eq!(
        brother_ql::find_continuous(&QL_1115NWB, 102).unwrap().code,
        "102"
    );
    assert_eq!(
        brother_ql::find_continuous(&QL_1115NWB, 90).unwrap().code,
        "dt90"
    );

    // validate_media distinguishes DK (0x0A/0x0B) from DT (0x8A/0x8B) and signatures differ.
    let mut cap_dk = serde_json::to_value(ql_status_frame(&QL_1115NWB, 0x0A, 102, 0)).unwrap();
    cap_dk["source"] = json!("brother_ql_status");
    let mut cap_dt = serde_json::to_value(ql_status_frame(&QL_1115NWB, 0x8A, 102, 0)).unwrap();
    cap_dt["source"] = json!("brother_ql_status");

    let p_dk = fixture_printer("brother_ql", "QL-1115NWB", Some(102), cap_dk);
    let p_dt = fixture_printer("brother_ql", "QL-1115NWB", Some(102), cap_dt);
    let sig_dk = print_profiles::media_signature(&p_dk).unwrap().unwrap();
    let sig_dt = print_profiles::media_signature(&p_dt).unwrap().unwrap();
    assert_ne!(sig_dk, sig_dt);

    let sel_dt = PrintSettings {
        media_code: Some("dt102".into()),
        margin_mm: None,
        ..print_profiles::defaults(&p_dt).unwrap()
    };
    assert!(print_profiles::validate_media(&p_dt, &sel_dt).is_ok());
    assert!(print_profiles::validate_media(&p_dk, &sel_dt).is_err());

    let sel_dk = PrintSettings {
        media_code: Some("102".into()),
        margin_mm: None,
        ..print_profiles::defaults(&p_dk).unwrap()
    };
    assert!(print_profiles::validate_media(&p_dk, &sel_dk).is_ok());
    assert!(print_profiles::validate_media(&p_dt, &sel_dk).is_err());

    // DT die-cut profile exposes its exact fixed margin (36 dots for dt102x51, 72 for dt102x152).
    let prof51 = print_profiles::profile(
        &p_dt,
        &PrintSettings {
            media_code: Some("dt102x51".into()),
            margin_mm: None,
            ..print_profiles::defaults(&p_dt).unwrap()
        },
    )
    .unwrap();
    assert_eq!(prof51.margin_dots, 36);
    assert_eq!(prof51.min_margin_dots, 36);
    assert_eq!(prof51.max_margin_dots, 36);
}

#[test]
fn s25_pricetag_display_name_clarifies_unfolded_and_folded_dimensions() {
    for model in [&QL_2150NWB, &QL_4150NWB] {
        let pt = brother_ql2::find_media(model, "57x26pricetag").unwrap();
        assert_eq!(pt.name, "57×26 mm 价签（对折 13 mm）");
        assert_eq!(pt.width_mm, 57.0);
        assert_eq!(pt.length_mm, Some(26.0));
    }
    let cat = supplies::catalogue();
    let ql2 = cat["manufacturers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["adapter"] == "brother_ql2")
        .unwrap();
    let pt = ql2["media"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["code"] == "57x26pricetag")
        .unwrap();
    assert_eq!(pt["name"], "57×26 mm 价签（对折 13 mm）");
}

#[test]
fn s07_ql2_specialty_shapes_populate_contract_label_shape_and_fine_grained_kinds() {
    for model in ["QL-2150NWB", "QL-4150NWB"] {
        let p = fixture_printer("brother_ql2", model, Some(62), json!({}));
        let base = print_profiles::defaults(&p).unwrap();

        let wb = print_profiles::profile(
            &p,
            &PrintSettings {
                media_code: Some("25x254wristband".into()),
                margin_mm: None,
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(wb.media_shape.as_deref(), Some("wristband"));
        assert_eq!(
            wb.label_shape,
            Some(LabelShape {
                tails: Some(LabelTails {
                    leading_mm: Some(80.01),
                    trailing_mm: Some(35.98),
                    ..Default::default()
                }),
                ..LabelShape::new(LabelShapeKind::Wristband)
            })
        );

        let pt = print_profiles::profile(
            &p,
            &PrintSettings {
                media_code: Some("57x26pricetag".into()),
                margin_mm: None,
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(pt.media_shape.as_deref(), Some("price_tag"));
        let pt_shape = pt.label_shape.expect("price_tag label_shape");
        assert_eq!(pt_shape.kind, LabelShapeKind::PriceTag);
        assert_eq!(pt_shape.corner_radius_mm, Some(2.2));
        assert_eq!(
            pt_shape.folds,
            vec![FoldLine {
                position_axis: ShapeAxis::Feed,
                position_mm: None,
                position_ratio: Some(0.5),
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            }]
        );
        assert_eq!(pt_shape.keepout_zones.len(), 2);
        for z in &pt_shape.keepout_zones {
            assert_eq!(z.kind, KeepoutZoneKind::Cutout);
            assert_eq!(z.enforcement, Some(KeepoutEnforcement::Warn));
            let r = z.rect.as_ref().unwrap();
            assert_eq!(r.feed_start_mm, Some(5.04));
            assert_eq!(r.feed_end_mm, Some(15.04));
        }
        let bridge_width = pt_shape.keepout_zones[1]
            .rect
            .as_ref()
            .unwrap()
            .cross_start_mm
            .unwrap()
            - pt_shape.keepout_zones[0]
                .rect
                .as_ref()
                .unwrap()
                .cross_end_mm
                .unwrap();
        assert!((bridge_width - 16.0).abs() < 0.05, "bridge={bridge_width}");

        for code in ["30x18glasses", "35x21glasses"] {
            let gl = print_profiles::profile(
                &p,
                &PrintSettings {
                    media_code: Some(code.into()),
                    margin_mm: None,
                    ..base.clone()
                },
            )
            .unwrap();
            assert_eq!(gl.media_shape.as_deref(), Some("glasses"));
            let gl_shape = gl.label_shape.expect("glasses label_shape");
            assert_eq!(gl_shape.kind, LabelShapeKind::Glasses);
            assert_eq!(gl_shape.corner_radius_mm, Some(1.2));
            assert_eq!(gl_shape.folds.len(), 1);
            assert_eq!(gl_shape.folds[0].position_axis, ShapeAxis::Feed);
            assert_eq!(gl_shape.folds[0].position_ratio, Some(0.5));
            assert_eq!(gl_shape.folds[0].invert_back_panel, Some(true));
        }

        let se = print_profiles::profile(
            &p,
            &PrintSettings {
                media_code: Some("47x71selfexpiring".into()),
                margin_mm: None,
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(se.media_shape.as_deref(), Some("self_expiring"));
        assert_eq!(
            se.label_shape,
            Some(LabelShape::new(LabelShapeKind::SelfExpiring))
        );

        let rect = print_profiles::profile(
            &p,
            &PrintSettings {
                media_code: Some("29x90".into()),
                margin_mm: None,
                ..base
            },
        )
        .unwrap();
        assert_eq!(rect.label_shape, None);
    }

    // Supplies catalogue and look preserve fine-grained specialty kinds.
    let cat = supplies::catalogue();
    let ql2 = cat["manufacturers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["adapter"] == "brother_ql2")
        .unwrap();
    let kinds: Vec<&str> = ql2["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["kind"].as_str().unwrap())
        .collect();
    for want in [
        "tape",
        "die_cut",
        "die_cut_round",
        "wristband",
        "price_tag",
        "glasses",
        "self_expiring",
    ] {
        assert!(kinds.contains(&want), "missing kind {want}");
    }
    let media = ql2["media"].as_array().unwrap();
    for (code, expected_kind) in [
        ("62", "tape"),
        ("29x90", "die_cut"),
        ("24dia", "die_cut_round"),
        ("25x254wristband", "wristband"),
        ("57x26pricetag", "price_tag"),
        ("30x18glasses", "glasses"),
        ("35x21glasses", "glasses"),
        ("47x71selfexpiring", "self_expiring"),
    ] {
        let item = media.iter().find(|m| m["code"] == code).expect(code);
        assert_eq!(item["kind"], expected_kind, "{code}");
    }

    for (shape, expected_kind) in [
        ("wristband", "wristband"),
        ("price_tag", "price_tag"),
        ("glasses", "glasses"),
        ("self_expiring", "self_expiring"),
    ] {
        let p = fixture_printer(
            "brother_ql2",
            "QL-2150NWB",
            Some(25),
            json!({
                "loaded_media": {
                    "kind": "die_cut",
                    "shape": shape,
                    "display_name": "测试异形",
                    "width_mm": 30.0,
                    "length_mm": 18.0
                }
            }),
        );
        let look = supplies::look(&p);
        assert_eq!(look["kind"], expected_kind, "{shape}");
    }
}

fn synthetic_unknown_chip(
    paper_size_id: u16,
    name: &str,
    shape_byte: u8,
    width_mm: u8,
    length_mm: u8,
    cross_dots: i16,
    feed_dots: u16,
) -> Ql2MediaChipV1 {
    Ql2MediaChipV1 {
        paper_size_id,
        product_name_mm: name.into(),
        product_name_inch: name.into(),
        tape_width_cent_inch: (f64::from(width_mm) * 100.0 / 25.4).round() as u16,
        tape_length_cent_inch: (f64::from(length_mm) * 100.0 / 25.4).round() as u16,
        media_total_length_mm: 15_000,
        media_constraints: 0,
        media_shape_type: shape_byte,
        effective_print_width_cent_mm: u16::from(width_mm.saturating_sub(3)) * 100,
        head_dot_count: 720,
        media_color_type: 0,
        text_color_1_rgb: [0, 0, 0],
        text_color_2_rgb: [0, 0, 0],
        background_color_rgb: [255, 255, 255],
        header_paper_begin_cent_mm: 0,
        header_printable_begin_cent_mm: 150,
        header_guarantee_begin_cent_mm: 150,
        header_guarantee_end_cent_mm: 3_850,
        header_printable_end_cent_mm: 3_850,
        header_paper_end_cent_mm: 4_000,
        header_paper_begin_dot: 0,
        header_printable_begin_dot: 20,
        header_guarantee_begin_dot: 20,
        header_guarantee_end_dot: 20 + cross_dots,
        header_printable_end_dot: 20 + cross_dots,
        header_paper_end_dot: 40 + cross_dots,
        feeder_paper_begin_cent_mm: 0,
        feeder_printable_begin_cent_mm: 300,
        feeder_guarantee_begin_cent_mm: 300,
        feeder_guarantee_end_cent_mm: 2_700,
        feeder_printable_end_cent_mm: 2_700,
        feeder_paper_end_cent_mm: 3_000,
        approximate_label_gap_cent_mm: 300,
        feeder_paper_begin_dot: 0,
        feeder_printable_begin_dot: 35,
        feeder_guarantee_begin_dot: 35,
        feeder_guarantee_end_dot: 35 + feed_dots,
        feeder_printable_end_dot: 35 + feed_dots,
        feeder_paper_end_dot: 70 + feed_dots,
        manufacturer_id: 1,
        tape_width_mm: width_mm,
        tape_length_mm: length_mm,
    }
}

#[test]
fn s07_ql2_unknown_bson_media_chip_falls_back_to_dynamic_geometry() {
    let chip_raw = synthetic_unknown_chip(999, "40×30 mm 新款价签", 5, 40, 30, 420, 300);
    let summary = chip_raw.summarize(Some(&QL_2150NWB));
    assert_eq!(summary.matched_catalog_code, None);

    let p = fixture_printer(
        "brother_ql2",
        "QL-2150NWB",
        None,
        json!({
            "loaded_media": {
                "kind": "die_cut",
                "matched_code": null,
                "display_name": "未支持模切标签 40×30 mm",
                "two_color_detected": false
            },
            "media_chip": summary
        }),
    );

    let defs = print_profiles::defaults(&p).unwrap();
    assert_eq!(defs.media_code, None);
    assert_eq!(defs.margin_mm, Some(0.0));

    let (resolved, prof) = print_profiles::resolve(&p, PrintSettings::default()).unwrap();
    assert_eq!(resolved.media_code, None);
    assert!(prof.dynamic_geometry);
    assert_eq!(prof.media_code, None);
    assert_eq!(prof.printable_height_points, 420);
    assert_eq!(prof.min_length_dots, 300);
    assert_eq!(prof.max_length_dots, 300);
    assert_eq!(prof.media_shape.as_deref(), Some("price_tag"));
    let shape = prof.label_shape.expect("dynamic price_tag label_shape");
    assert_eq!(shape.kind, LabelShapeKind::PriceTag);
    assert_eq!(shape.folds.len(), 1);
    assert_eq!(shape.folds[0].position_axis, ShapeAxis::Feed);
    assert_eq!(shape.folds[0].position_ratio, Some(0.5));

    let caps = print_profiles::capabilities(&p).unwrap();
    assert_eq!(caps["modes"][0]["dynamic_geometry"], true);
    assert_eq!(caps["modes"][0]["printable_height_points"], 420);
    assert_eq!(caps["fields"]["margin_mm"]["fixed"], 0.0);
    assert!(
        caps["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.contains("耗材芯片")))
    );

    // Valid unknown BSON chip resolves directly to a dynamic Ql2Media matching the profile 1:1.
    let (dyn_media, _opts) = print_profiles::ql2_options(&defs, &p).unwrap();
    assert!(dyn_media.is_dynamic_chip());
    assert_eq!(dyn_media.printable_pins, prof.printable_height_points);
    assert_eq!(
        dyn_media.printable_length_dots_300,
        Some(prof.min_length_dots)
    );
    assert_eq!(dyn_media.left_margin_pins, 20);
    assert_eq!(dyn_media.right_margin_pins, 720 - 20 - 420);
    assert_eq!(dyn_media.wire_width_mm, 40);
    assert_eq!(dyn_media.wire_length_mm, 30);

    // Explicit catalog media_code overrides dynamic fallback.
    let explicit = print_profiles::profile(
        &p,
        &PrintSettings {
            media_code: Some("62".into()),
            margin_mm: None,
            ..defs
        },
    )
    .unwrap();
    assert!(!explicit.dynamic_geometry);
    assert_eq!(explicit.media_code.as_deref(), Some("62"));

    // supplies::look reads shape & dimensions from media_chip when loaded_media is unmatched.
    let look = supplies::look(&p);
    assert_eq!(look["kind"], "price_tag");
    assert!((look["width_mm"].as_f64().unwrap() - 39.88).abs() < 0.2);
    assert!((look["length_mm"].as_f64().unwrap() - 29.97).abs() < 0.2);

    // Unknown continuous BSON chip produces adjustable continuous profile.
    let cont_chip = synthetic_unknown_chip(998, "45 mm 新款连续卷", 1, 45, 0, 490, 0)
        .summarize(Some(&QL_2150NWB));
    let p_cont = fixture_printer(
        "brother_ql2",
        "QL-2150NWB",
        None,
        json!({
            "loaded_media": {
                "kind": "continuous",
                "matched_code": null,
                "display_name": "未支持连续卷 45 mm"
            },
            "media_chip": cont_chip
        }),
    );
    let cont_caps = print_profiles::capabilities(&p_cont).unwrap();
    assert_eq!(cont_caps["modes"][0]["dynamic_geometry"], true);
    assert_eq!(cont_caps["modes"][0]["printable_height_points"], 490);
    assert_eq!(cont_caps["modes"][0]["media_shape"], "continuous");
    assert!(cont_caps["modes"][0].get("label_shape").is_none());
    assert_eq!(cont_caps["fields"]["margin_mm"]["adjustable"], true);
}
