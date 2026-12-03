//! Contract tests for `PrintProfile::label_shape` serialization, legacy JSON compatibility,
//! and Brother QL / QL2 round & center-hole reference examples.

use label_printer_platform::{
    model::{Printer, PrinterInput},
    print_profiles::{
        self, CenterHole, FoldLine, FoldLineStyle, FolderTabSpec, KeepoutEnforcement, KeepoutZone,
        KeepoutZoneKind, LabelShape, LabelShapeKind, LabelTails, LaminateZone, ManualCutLineShape,
        ManualCutLinesSpec, MultiColumnLayout, PrintProfile, ShapeAxis, ShapeCircle, ShapeEdge,
        ShapeRect,
    },
    print_settings::PrintSettings,
};
use serde_json::{Value, json};

fn fixture_printer(
    adapter: &str,
    model: &str,
    media_width_mm: Option<u8>,
    capabilities: Value,
) -> Printer {
    Printer {
        id: format!("shape-fixture-{adapter}-{model}"),
        config: PrinterInput {
            name: format!("Fixture {model}"),
            manufacturer: "Fixture".into(),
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
fn unset_label_shape_is_omitted_and_legacy_profile_json_deserializes() {
    let printers = [
        fixture_printer("brother_raster", "PT-P950NW", Some(24), json!({})),
        fixture_printer("epson_labelworks", "LW-Z5000", Some(24), json!({})),
        fixture_printer("brother_ql", "QL-820NWB", Some(62), json!({})),
        fixture_printer("brother_ql2", "QL-2150NWB", Some(62), json!({})),
        fixture_printer("brother_tdrj", "TD-4550DNWB", None, json!({})),
        fixture_printer("brother_fbpl", "TD-4520TN", None, json!({})),
    ];

    for printer in &printers {
        let settings = print_profiles::defaults(printer).unwrap();
        let profile = print_profiles::profile(printer, &settings).unwrap();
        assert_eq!(
            profile.label_shape, None,
            "{}/{} should leave label_shape unset by default",
            printer.config.adapter, printer.config.model
        );
        let serialized = serde_json::to_value(&profile).unwrap();
        assert!(
            serialized.get("label_shape").is_none(),
            "label_shape key must be omitted when None for {}",
            printer.config.adapter
        );
        let roundtrip: PrintProfile = serde_json::from_value(serialized).unwrap();
        assert_eq!(roundtrip.label_shape, None);
    }

    // Non-round die-cut labels remain unchanged in B0 (numeric values filled by later groups).
    let ql = fixture_printer("brother_ql", "QL-820NWB", Some(29), json!({}));
    let rect_ql = print_profiles::profile(
        &ql,
        &PrintSettings {
            media_code: Some("29x90".into()),
            margin_mm: None,
            ..print_profiles::defaults(&ql).unwrap()
        },
    )
    .unwrap();
    assert_eq!(rect_ql.media_shape.as_deref(), Some("rectangular"));
    assert_eq!(rect_ql.label_shape, None);
    assert!(
        serde_json::to_value(&rect_ql)
            .unwrap()
            .get("label_shape")
            .is_none()
    );

    let ql2 = fixture_printer("brother_ql2", "QL-2150NWB", Some(25), json!({}));
    let wb_ql2 = print_profiles::profile(
        &ql2,
        &PrintSettings {
            media_code: Some("25x254wristband".into()),
            margin_mm: None,
            ..print_profiles::defaults(&ql2).unwrap()
        },
    )
    .unwrap();
    assert_eq!(wb_ql2.media_shape.as_deref(), Some("wristband"));
    assert_eq!(
        wb_ql2.label_shape,
        Some(LabelShape {
            tails: Some(LabelTails {
                leading_mm: Some(80.01),
                trailing_mm: Some(35.98),
                ..Default::default()
            }),
            ..LabelShape::new(LabelShapeKind::Wristband)
        })
    );
}

#[test]
fn brother_ql_round_and_cd_center_hole_populate_both_legacy_and_contract_fields() {
    for model in ["QL-820NWB", "QL-1110NWB"] {
        let ql = fixture_printer("brother_ql", model, Some(62), json!({}));
        let base = print_profiles::defaults(&ql).unwrap();

        for code in ["12dia", "24dia"] {
            let prof = print_profiles::profile(
                &ql,
                &PrintSettings {
                    media_code: Some(code.into()),
                    margin_mm: None,
                    ..base.clone()
                },
            )
            .unwrap();
            assert_eq!(prof.media_shape.as_deref(), Some("round"));
            assert_eq!(prof.center_hole_no_print_mm, None);
            assert_eq!(prof.label_shape, Some(LabelShape::round()));

            let val = serde_json::to_value(&prof).unwrap();
            assert_eq!(val["media_shape"], json!("round"));
            assert!(val.get("center_hole_no_print_mm").is_none());
            assert_eq!(val["label_shape"], json!({ "kind": "round" }));
        }

        let cd = print_profiles::profile(
            &ql,
            &PrintSettings {
                media_code: Some("58dia".into()),
                margin_mm: None,
                ..base
            },
        )
        .unwrap();
        assert_eq!(cd.media_shape.as_deref(), Some("round"));
        assert_eq!(cd.center_hole_no_print_mm, Some(22.0));
        assert_eq!(
            cd.label_shape,
            Some(LabelShape::round_with_center_hole(22.0))
        );

        let val = serde_json::to_value(&cd).unwrap();
        assert_eq!(val["media_shape"], json!("round"));
        assert_eq!(val["center_hole_no_print_mm"], json!(22.0));
        assert_eq!(
            val["label_shape"],
            json!({
                "kind": "round",
                "center_hole": { "diameter_mm": 22.0 }
            })
        );
    }

    // Capabilities endpoint propagates the same contract on active loaded round/CD media.
    let ql_loaded_cd = fixture_printer(
        "brother_ql",
        "QL-820NWB",
        Some(58),
        json!({ "loaded_media": { "matched_code": "58dia" } }),
    );
    let caps = print_profiles::capabilities(&ql_loaded_cd).unwrap();
    let mode0 = &caps["modes"][0];
    assert_eq!(mode0["media_shape"], json!("round"));
    assert_eq!(mode0["center_hole_no_print_mm"], json!(22.0));
    assert_eq!(
        mode0["label_shape"],
        json!({
            "kind": "round",
            "center_hole": { "diameter_mm": 22.0 }
        })
    );
}

#[test]
fn brother_ql2_round_populates_both_legacy_and_contract_fields() {
    let ql2 = fixture_printer("brother_ql2", "QL-2150NWB", Some(62), json!({}));
    let base = print_profiles::defaults(&ql2).unwrap();

    for code in ["12dia", "24dia"] {
        let prof = print_profiles::profile(
            &ql2,
            &PrintSettings {
                media_code: Some(code.into()),
                margin_mm: None,
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(prof.media_shape.as_deref(), Some("round"));
        assert_eq!(prof.center_hole_no_print_mm, None);
        assert_eq!(prof.label_shape, Some(LabelShape::round()));

        let val = serde_json::to_value(&prof).unwrap();
        assert_eq!(val["label_shape"], json!({ "kind": "round" }));
    }

    let ql2_loaded = fixture_printer(
        "brother_ql2",
        "QL-2150NWB",
        Some(24),
        json!({ "loaded_media": { "matched_code": "24dia" } }),
    );
    let caps = print_profiles::capabilities(&ql2_loaded).unwrap();
    let mode0 = &caps["modes"][0];
    assert_eq!(mode0["media_shape"], json!("round"));
    assert_eq!(mode0["label_shape"], json!({ "kind": "round" }));
}

#[test]
fn brother_vc500w_populates_manual_cut_lines_label_shape() {
    let vc = fixture_printer("brother_vc500w", "VC-500W", Some(50), json!({}));
    let expected = LabelShape {
        manual_cut_lines: Some(ManualCutLinesSpec {
            supported: true,
            shapes: vec![
                ManualCutLineShape::Rectangle,
                ManualCutLineShape::RoundedRectangle,
                ManualCutLineShape::Circle,
                ManualCutLineShape::Triangle,
                ManualCutLineShape::Hexagon,
                ManualCutLineShape::Star,
                ManualCutLineShape::Line,
            ],
            min_edge_inset_mm: Some(1.0),
        }),
        ..LabelShape::new(LabelShapeKind::Continuous)
    };

    let settings = print_profiles::defaults(&vc).unwrap();
    let prof = print_profiles::profile(&vc, &settings).unwrap();
    assert_eq!(prof.media_shape.as_deref(), Some("continuous"));
    assert_eq!(prof.label_shape, Some(expected.clone()));

    let val = serde_json::to_value(&prof).unwrap();
    assert_eq!(
        val["label_shape"],
        json!({
            "kind": "continuous",
            "manual_cut_lines": {
                "supported": true,
                "shapes": [
                    "rectangle",
                    "rounded_rectangle",
                    "circle",
                    "triangle",
                    "hexagon",
                    "star",
                    "line"
                ],
                "min_edge_inset_mm": 1.0
            }
        })
    );

    let caps = print_profiles::capabilities(&vc).unwrap();
    let modes = caps["modes"].as_array().expect("vc500w modes array");
    assert!(!modes.is_empty());
    for mode in modes {
        let roundtrip: LabelShape = serde_json::from_value(mode["label_shape"].clone()).unwrap();
        assert_eq!(roundtrip, expected);
    }
}

#[test]
fn contract_covers_every_special_shape_pattern_and_roundtrips_json() {
    let patterns: Vec<(&str, LabelShape, Value)> = vec![
        (
            "rounded_rectangle",
            LabelShape {
                corner_radius_mm: Some(2.0),
                ..LabelShape::new(LabelShapeKind::RoundedRectangle)
            },
            json!({ "kind": "rounded_rectangle", "corner_radius_mm": 2.0 }),
        ),
        (
            "oval",
            LabelShape::new(LabelShapeKind::Oval),
            json!({ "kind": "oval" }),
        ),
        (
            "wristband",
            LabelShape {
                tails: Some(LabelTails {
                    leading_mm: Some(80.01),
                    trailing_mm: Some(35.98),
                    ..Default::default()
                }),
                ..LabelShape::new(LabelShapeKind::Wristband)
            },
            json!({
                "kind": "wristband",
                "tails": { "leading_mm": 80.01, "trailing_mm": 35.98 }
            }),
        ),
        (
            "price_tag",
            LabelShape {
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Feed,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                }],
                ..LabelShape::new(LabelShapeKind::PriceTag)
            },
            json!({
                "kind": "price_tag",
                "folds": [{
                    "position_axis": "feed",
                    "position_ratio": 0.5,
                    "style": "fold",
                    "invert_back_panel": true
                }]
            }),
        ),
        (
            "glasses",
            LabelShape {
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Feed,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: None,
                    invert_back_panel: Some(true),
                }],
                keepout_zones: vec![KeepoutZone {
                    kind: KeepoutZoneKind::Cutout,
                    enforcement: Some(KeepoutEnforcement::Mask),
                    rect: Some(ShapeRect {
                        feed_start_mm: Some(5.0),
                        feed_end_mm: Some(7.0),
                        cross_start_mm: None,
                        cross_end_mm: Some(8.0),
                    }),
                    circle: None,
                    corner_radius_mm: None,
                }],
                ..LabelShape::new(LabelShapeKind::Glasses)
            },
            json!({
                "kind": "glasses",
                "folds": [{ "position_axis": "feed", "position_ratio": 0.5, "invert_back_panel": true }],
                "keepout_zones": [{
                    "kind": "cutout",
                    "enforcement": "mask",
                    "rect": { "feed_start_mm": 5.0, "feed_end_mm": 7.0, "cross_end_mm": 8.0 }
                }]
            }),
        ),
        (
            "self_expiring",
            LabelShape {
                keepout_zones: vec![KeepoutZone {
                    kind: KeepoutZoneKind::ExpiringOverlay,
                    enforcement: Some(KeepoutEnforcement::Warn),
                    rect: Some(ShapeRect {
                        feed_start_mm: None,
                        feed_end_mm: Some(15.0),
                        cross_start_mm: None,
                        cross_end_mm: None,
                    }),
                    circle: None,
                    corner_radius_mm: None,
                }],
                ..LabelShape::new(LabelShapeKind::SelfExpiring)
            },
            json!({
                "kind": "self_expiring",
                "keepout_zones": [{
                    "kind": "expiring_overlay",
                    "enforcement": "warn",
                    "rect": { "feed_end_mm": 15.0 }
                }]
            }),
        ),
        (
            "flag",
            LabelShape {
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Cross,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                }],
                tails: Some(LabelTails {
                    trailing_mm: Some(40.0),
                    trailing_width_mm: Some(7.0),
                    ..Default::default()
                }),
                ..LabelShape::new(LabelShapeKind::Flag)
            },
            json!({
                "kind": "flag",
                "tails": { "trailing_mm": 40.0, "trailing_width_mm": 7.0 },
                "folds": [{
                    "position_axis": "cross",
                    "position_ratio": 0.5,
                    "style": "fold",
                    "invert_back_panel": true
                }]
            }),
        ),
        (
            "folder",
            LabelShape {
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Cross,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                }],
                tab: Some(FolderTabSpec {
                    edge: ShapeEdge::CrossStart,
                    span_mm: None,
                    depth_mm: Some(6.0),
                    offset_mm: None,
                    corner_radius_mm: Some(1.5),
                }),
                ..LabelShape::new(LabelShapeKind::Folder)
            },
            json!({
                "kind": "folder",
                "folds": [{
                    "position_axis": "cross",
                    "position_ratio": 0.5,
                    "style": "fold",
                    "invert_back_panel": true
                }],
                "tab": { "edge": "cross_start", "depth_mm": 6.0, "corner_radius_mm": 1.5 }
            }),
        ),
        (
            "self_laminating_continuous",
            LabelShape {
                laminate_zone: Some(LaminateZone {
                    region: ShapeRect {
                        cross_start_mm: Some(10.0),
                        ..Default::default()
                    },
                    outside_printable: false,
                }),
                ..LabelShape::new(LabelShapeKind::SelfLaminating)
            },
            json!({
                "kind": "self_laminating",
                "laminate_zone": { "region": { "cross_start_mm": 10.0 } }
            }),
        ),
        (
            "self_laminating_die_cut_external",
            LabelShape {
                laminate_zone: Some(LaminateZone {
                    region: ShapeRect {
                        feed_start_mm: Some(19.1),
                        feed_end_mm: Some(38.1),
                        ..Default::default()
                    },
                    outside_printable: true,
                }),
                ..LabelShape::new(LabelShapeKind::SelfLaminating)
            },
            json!({
                "kind": "self_laminating",
                "laminate_zone": {
                    "region": { "feed_start_mm": 19.1, "feed_end_mm": 38.1 },
                    "outside_printable": true
                }
            }),
        ),
        (
            "hang_tag_and_notched",
            LabelShape {
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Feed,
                    position_mm: Some(50.0),
                    position_ratio: None,
                    style: Some(FoldLineStyle::Perforation),
                    invert_back_panel: None,
                }],
                keepout_zones: vec![KeepoutZone {
                    kind: KeepoutZoneKind::Cutout,
                    enforcement: Some(KeepoutEnforcement::Mask),
                    rect: None,
                    circle: Some(ShapeCircle {
                        feed_mm: Some(8.0),
                        cross_mm: None,
                        diameter_mm: 5.0,
                    }),
                    corner_radius_mm: None,
                }],
                ..LabelShape::new(LabelShapeKind::HangTag)
            },
            json!({
                "kind": "hang_tag",
                "folds": [{ "position_axis": "feed", "position_mm": 50.0, "style": "perforation" }],
                "keepout_zones": [{
                    "kind": "cutout",
                    "enforcement": "mask",
                    "circle": { "feed_mm": 8.0, "diameter_mm": 5.0 }
                }]
            }),
        ),
        (
            "rfid_and_multi_column",
            LabelShape {
                corner_radius_mm: Some(2.0),
                keepout_zones: vec![KeepoutZone {
                    kind: KeepoutZoneKind::RfidInlay,
                    enforcement: Some(KeepoutEnforcement::Warn),
                    rect: Some(ShapeRect {
                        feed_start_mm: Some(10.0),
                        feed_end_mm: Some(40.0),
                        cross_start_mm: Some(15.0),
                        cross_end_mm: Some(35.0),
                    }),
                    circle: None,
                    corner_radius_mm: None,
                }],
                multi_column: Some(MultiColumnLayout {
                    columns: 2,
                    cross_gap_mm: 3.0,
                }),
                ..LabelShape::new(LabelShapeKind::RoundedRectangle)
            },
            json!({
                "kind": "rounded_rectangle",
                "corner_radius_mm": 2.0,
                "keepout_zones": [{
                    "kind": "rfid_inlay",
                    "enforcement": "warn",
                    "rect": {
                        "feed_start_mm": 10.0,
                        "feed_end_mm": 40.0,
                        "cross_start_mm": 15.0,
                        "cross_end_mm": 35.0
                    }
                }],
                "multi_column": { "columns": 2, "cross_gap_mm": 3.0 }
            }),
        ),
        (
            "manual_cut_lines",
            LabelShape {
                manual_cut_lines: Some(ManualCutLinesSpec {
                    supported: true,
                    shapes: vec![
                        ManualCutLineShape::Rectangle,
                        ManualCutLineShape::RoundedRectangle,
                        ManualCutLineShape::Circle,
                        ManualCutLineShape::Triangle,
                        ManualCutLineShape::Hexagon,
                        ManualCutLineShape::Star,
                        ManualCutLineShape::Line,
                    ],
                    min_edge_inset_mm: Some(1.0),
                }),
                ..LabelShape::new(LabelShapeKind::Continuous)
            },
            json!({
                "kind": "continuous",
                "manual_cut_lines": {
                    "supported": true,
                    "shapes": [
                        "rectangle",
                        "rounded_rectangle",
                        "circle",
                        "triangle",
                        "hexagon",
                        "star",
                        "line"
                    ],
                    "min_edge_inset_mm": 1.0
                }
            }),
        ),
        (
            "tube_and_notched_center_hole_offset",
            LabelShape {
                center_hole: Some(CenterHole {
                    diameter_mm: 6.0,
                    feed_offset_mm: Some(-4.0),
                    cross_offset_mm: Some(0.0),
                }),
                ..LabelShape::new(LabelShapeKind::Notched)
            },
            json!({
                "kind": "notched",
                "center_hole": {
                    "diameter_mm": 6.0,
                    "feed_offset_mm": -4.0,
                    "cross_offset_mm": 0.0
                }
            }),
        ),
    ];

    for (name, shape, expected) in patterns {
        let actual = serde_json::to_value(&shape).unwrap();
        assert_eq!(actual, expected, "serialization mismatch for {name}");
        let roundtrip: LabelShape = serde_json::from_value(actual).unwrap();
        assert_eq!(roundtrip, shape, "deserialization mismatch for {name}");
    }
}
