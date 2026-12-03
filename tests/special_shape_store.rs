//! Integration tests for S-13 document store label_shape, cut_lines, and guide_regions.no_print
//! validation and SQLite persistence across v1 (mono) and v3 (unified) documents.
#[allow(dead_code)]
mod unified_support;

use label_printer_platform::{
    editor_store::{EditorKind, ResourceKind, validate_resource},
    editor_store_unified::validate_unified_document,
    print_profiles::{
        CenterHole, FoldLine, FoldLineStyle, FolderTabSpec, KeepoutEnforcement, KeepoutZone,
        KeepoutZoneKind, LabelShape, LabelShapeKind, LabelTails, LaminateZone, ManualCutLineShape,
        ManualCutLinesSpec, MultiColumnLayout, ShapeAxis, ShapeCircle, ShapeEdge, ShapeRect,
    },
    store::Store,
};
use serde_json::{Value, json};
use std::path::Path;
use unified_support::{mono_v1_doc, unified_doc};

fn all_15_valid_shapes() -> Vec<LabelShape> {
    vec![
        LabelShape {
            kind: LabelShapeKind::Continuous,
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
                min_edge_inset_mm: Some(2.0),
            }),
            ..LabelShape::new(LabelShapeKind::Continuous)
        },
        LabelShape {
            kind: LabelShapeKind::Rectangular,
            multi_column: Some(MultiColumnLayout {
                columns: 2,
                cross_gap_mm: 3.0,
            }),
            ..LabelShape::new(LabelShapeKind::Rectangular)
        },
        LabelShape {
            kind: LabelShapeKind::RoundedRectangle,
            corner_radius_mm: Some(2.5),
            ..LabelShape::new(LabelShapeKind::RoundedRectangle)
        },
        LabelShape::round_with_center_hole(22.0),
        LabelShape::new(LabelShapeKind::Oval),
        LabelShape {
            kind: LabelShapeKind::Wristband,
            tails: Some(LabelTails {
                leading_mm: Some(80.01),
                trailing_mm: Some(35.98),
                leading_width_mm: None,
                trailing_width_mm: None,
            }),
            ..LabelShape::new(LabelShapeKind::Wristband)
        },
        LabelShape {
            kind: LabelShapeKind::PriceTag,
            folds: vec![FoldLine {
                position_axis: ShapeAxis::Feed,
                position_mm: None,
                position_ratio: Some(0.5),
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            }],
            ..LabelShape::new(LabelShapeKind::PriceTag)
        },
        LabelShape {
            kind: LabelShapeKind::Glasses,
            folds: vec![FoldLine {
                position_axis: ShapeAxis::Feed,
                position_mm: None,
                position_ratio: Some(0.5),
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            }],
            keepout_zones: vec![KeepoutZone {
                kind: KeepoutZoneKind::Cutout,
                enforcement: Some(KeepoutEnforcement::Mask),
                rect: Some(ShapeRect {
                    feed_start_mm: Some(12.0),
                    feed_end_mm: Some(18.0),
                    cross_start_mm: Some(0.0),
                    cross_end_mm: Some(5.0),
                }),
                circle: None,
                corner_radius_mm: Some(1.0),
            }],
            ..LabelShape::new(LabelShapeKind::Glasses)
        },
        LabelShape {
            kind: LabelShapeKind::SelfExpiring,
            keepout_zones: vec![KeepoutZone {
                kind: KeepoutZoneKind::ExpiringOverlay,
                enforcement: Some(KeepoutEnforcement::Warn),
                rect: Some(ShapeRect {
                    feed_start_mm: Some(4.0),
                    feed_end_mm: Some(16.0),
                    cross_start_mm: Some(4.0),
                    cross_end_mm: Some(20.0),
                }),
                circle: None,
                corner_radius_mm: None,
            }],
            ..LabelShape::new(LabelShapeKind::SelfExpiring)
        },
        LabelShape {
            kind: LabelShapeKind::Flag,
            folds: vec![FoldLine {
                position_axis: ShapeAxis::Cross,
                position_mm: None,
                position_ratio: Some(0.5),
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            }],
            tails: Some(LabelTails {
                leading_mm: None,
                trailing_mm: Some(40.0),
                leading_width_mm: None,
                trailing_width_mm: Some(7.0),
            }),
            ..LabelShape::new(LabelShapeKind::Flag)
        },
        LabelShape {
            kind: LabelShapeKind::Folder,
            folds: vec![FoldLine {
                position_axis: ShapeAxis::Cross,
                position_mm: Some(12.0),
                position_ratio: None,
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            }],
            tab: Some(FolderTabSpec {
                edge: ShapeEdge::CrossStart,
                span_mm: Some(30.0),
                depth_mm: Some(6.0),
                offset_mm: Some(5.0),
                corner_radius_mm: Some(1.5),
            }),
            ..LabelShape::new(LabelShapeKind::Folder)
        },
        LabelShape::new(LabelShapeKind::Tube),
        LabelShape {
            kind: LabelShapeKind::SelfLaminating,
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    feed_start_mm: None,
                    feed_end_mm: None,
                    cross_start_mm: Some(10.0),
                    cross_end_mm: None,
                },
                outside_printable: false,
            }),
            ..LabelShape::new(LabelShapeKind::SelfLaminating)
        },
        LabelShape {
            kind: LabelShapeKind::HangTag,
            folds: vec![FoldLine {
                position_axis: ShapeAxis::Feed,
                position_mm: Some(30.0),
                position_ratio: None,
                style: Some(FoldLineStyle::Perforation),
                invert_back_panel: None,
            }],
            keepout_zones: vec![KeepoutZone {
                kind: KeepoutZoneKind::Cutout,
                enforcement: Some(KeepoutEnforcement::Mask),
                rect: None,
                circle: Some(ShapeCircle {
                    feed_mm: Some(5.0),
                    cross_mm: None,
                    diameter_mm: 4.0,
                }),
                corner_radius_mm: None,
            }],
            ..LabelShape::new(LabelShapeKind::HangTag)
        },
        LabelShape {
            kind: LabelShapeKind::Notched,
            keepout_zones: vec![KeepoutZone {
                kind: KeepoutZoneKind::RfidInlay,
                enforcement: Some(KeepoutEnforcement::Warn),
                rect: Some(ShapeRect {
                    feed_start_mm: Some(10.0),
                    feed_end_mm: Some(30.0),
                    cross_start_mm: Some(4.0),
                    cross_end_mm: Some(16.0),
                }),
                circle: None,
                corner_radius_mm: None,
            }],
            ..LabelShape::new(LabelShapeKind::Notched)
        },
    ]
}

fn malformed_shape_payloads() -> Vec<(&'static str, Value)> {
    vec![
        ("non_object", json!("round")),
        ("unknown_kind", json!({"kind": "hexagon"})),
        (
            "negative_corner_radius",
            json!({"kind": "rounded_rectangle", "corner_radius_mm": -1.0}),
        ),
        (
            "zero_center_hole",
            json!({"kind": "round", "center_hole": {"diameter_mm": 0.0}}),
        ),
        (
            "huge_center_hole_offset",
            json!({"kind": "round", "center_hole": {"diameter_mm": 10.0, "feed_offset_mm": 1500.0}}),
        ),
        (
            "zero_tail_width",
            json!({"kind": "flag", "tails": {"trailing_mm": 40.0, "trailing_width_mm": 0.0}}),
        ),
        (
            "fold_missing_position",
            json!({"kind": "flag", "folds": [{"position_axis": "cross"}]}),
        ),
        (
            "fold_ratio_out_of_range",
            json!({"kind": "flag", "folds": [{"position_axis": "cross", "position_ratio": 1.2}]}),
        ),
        (
            "fold_bad_axis",
            json!({"kind": "flag", "folds": [{"position_axis": "diagonal", "position_ratio": 0.5}]}),
        ),
        (
            "keepout_neither_rect_nor_circle",
            json!({"kind": "glasses", "keepout_zones": [{"kind": "cutout"}]}),
        ),
        (
            "keepout_both_rect_and_circle",
            json!({
                "kind": "glasses",
                "keepout_zones": [{
                    "kind": "cutout",
                    "rect": {"feed_end_mm": 5.0},
                    "circle": {"diameter_mm": 3.0}
                }]
            }),
        ),
        (
            "keepout_inverted_rect",
            json!({
                "kind": "glasses",
                "keepout_zones": [{
                    "kind": "no_print",
                    "rect": {"feed_start_mm": 10.0, "feed_end_mm": 5.0}
                }]
            }),
        ),
        (
            "keepout_zero_circle",
            json!({
                "kind": "hang_tag",
                "keepout_zones": [{"kind": "cutout", "circle": {"diameter_mm": 0.0}}]
            }),
        ),
        (
            "laminate_negative_when_inside",
            json!({
                "kind": "self_laminating",
                "laminate_zone": {
                    "region": {"cross_start_mm": -2.0, "cross_end_mm": 10.0},
                    "outside_printable": false
                }
            }),
        ),
        (
            "laminate_bad_outside_printable_type",
            json!({
                "kind": "self_laminating",
                "laminate_zone": {"region": {}, "outside_printable": "yes"}
            }),
        ),
        (
            "tab_zero_depth",
            json!({"kind": "folder", "tab": {"edge": "cross_start", "depth_mm": 0.0}}),
        ),
        (
            "manual_cut_bad_shape",
            json!({
                "kind": "continuous",
                "manual_cut_lines": {"supported": true, "shapes": ["pentagon"]}
            }),
        ),
        (
            "multi_column_less_than_two",
            json!({"kind": "rectangular", "multi_column": {"columns": 1, "cross_gap_mm": 2.0}}),
        ),
        (
            "multi_column_fractional",
            json!({"kind": "rectangular", "multi_column": {"columns": 2.5, "cross_gap_mm": 2.0}}),
        ),
    ]
}

#[test]
fn v3_unified_accepts_all_15_shapes_cut_lines_and_guide_region_no_print() {
    for shape in all_15_valid_shapes() {
        let mut doc = unified_doc("monochrome");
        doc["canvas"]["label_shape"] = serde_json::to_value(&shape).unwrap();
        let summary = validate_unified_document(&doc)
            .unwrap_or_else(|e| panic!("shape {:?} failed validation: {e}", shape.kind));
        assert_eq!(
            summary["label_shape_kind"],
            json!(shape.kind.as_media_shape_str())
        );
    }

    // Outside-printable laminate_zone allows negative coordinates.
    let mut doc = unified_doc("monochrome");
    doc["canvas"]["label_shape"] = json!({
        "kind": "self_laminating",
        "laminate_zone": {
            "region": {"feed_start_mm": -10.0, "feed_end_mm": 0.0},
            "outside_printable": true
        }
    });
    assert!(validate_unified_document(&doc).is_ok());

    // Manual cut_lines (including horizontal/vertical line with zero height or width) + guide_regions[].no_print.
    let mut full = unified_doc("full_color");
    full["canvas"]["cut_lines"] = json!([
        {
            "id": "cut-1",
            "shape": "rounded_rectangle",
            "x_mm": 2.0,
            "y_mm": 2.0,
            "width_mm": 50.0,
            "height_mm": 18.0,
            "corner_radius_mm": 2.5,
            "rotation_deg": 0.0,
            "printable": true
        },
        {
            "id": "cut-line-h",
            "shape": "line",
            "x_mm": 4.0,
            "y_mm": 12.0,
            "width_mm": 50.0,
            "height_mm": 0.0
        },
        {
            "id": "cut-line-v",
            "shape": "line",
            "x_mm": 30.0,
            "y_mm": 2.0,
            "width_mm": 0.0,
            "height_mm": 20.0,
            "printable": false
        }
    ]);
    full["guide_regions"] = json!([
        {
            "x_mm": 0.0,
            "y_mm": 12.0,
            "width_mm": 62.0,
            "height_mm": 12.0,
            "name": "透明覆膜区",
            "no_print": true
        }
    ]);
    assert!(validate_unified_document(&full).is_ok());
}

#[test]
fn v3_unified_rejects_malformed_shapes_cut_lines_and_guide_region_no_print() {
    for (name, bad) in malformed_shape_payloads() {
        let mut doc = unified_doc("monochrome");
        doc["canvas"]["label_shape"] = bad;
        assert!(
            validate_unified_document(&doc).is_err(),
            "expected malformed v3 label_shape `{name}` to be rejected"
        );
    }

    // Explicit null on v3 canvas.label_shape is rejected.
    let mut null_shape = unified_doc("monochrome");
    null_shape["canvas"]["label_shape"] = Value::Null;
    assert!(validate_unified_document(&null_shape).is_err());

    // Malformed cut_lines cases.
    let bad_cut_lines = [
        json!("not-array"),
        json!([{"id": "", "shape": "circle", "x_mm": 1, "y_mm": 1, "width_mm": 10, "height_mm": 10}]),
        json!([
            {"id": "dup", "shape": "circle", "x_mm": 1, "y_mm": 1, "width_mm": 10, "height_mm": 10},
            {"id": "dup", "shape": "circle", "x_mm": 2, "y_mm": 2, "width_mm": 10, "height_mm": 10}
        ]),
        json!([{"id": "c1", "shape": "oval", "x_mm": 1, "y_mm": 1, "width_mm": 10, "height_mm": 10}]),
        json!([{"id": "c1", "shape": "circle", "x_mm": 1, "y_mm": 1, "width_mm": 0, "height_mm": 10}]),
        json!([{"id": "c1", "shape": "line", "x_mm": 1, "y_mm": 1, "width_mm": 0, "height_mm": 0}]),
        json!([{"id": "c1", "shape": "rectangle", "x_mm": 1, "y_mm": 1, "width_mm": 10, "height_mm": 10, "printable": "yes"}]),
    ];
    for bad in bad_cut_lines {
        let mut doc = unified_doc("monochrome");
        doc["canvas"]["cut_lines"] = bad.clone();
        assert!(
            validate_unified_document(&doc).is_err(),
            "expected invalid cut_lines to fail: {bad}"
        );
    }

    // Non-boolean guide_regions[].no_print is rejected.
    let mut bad_region = unified_doc("monochrome");
    bad_region["guide_regions"] = json!([
        {"x_mm": 0.0, "y_mm": 0.0, "width_mm": 10.0, "height_mm": 10.0, "no_print": "true"}
    ]);
    assert!(validate_unified_document(&bad_region).is_err());
}

#[test]
fn v1_mono_validates_and_persists_label_shape_and_preserves_legacy_docs() {
    // Legacy v1 document without label_shape still passes and omits label_shape_kind from summary.
    let legacy = mono_v1_doc();
    let legacy_summary = validate_resource(ResourceKind::Template, &legacy).unwrap();
    assert!(legacy_summary.get("label_shape_kind").is_none());

    // Valid v1 document with label_shape + guide_regions[].no_print.
    let mut shaped = mono_v1_doc();
    shaped["label_shape"] = serde_json::to_value(LabelShape {
        kind: LabelShapeKind::Round,
        center_hole: Some(CenterHole::centered(22.0)),
        ..LabelShape::new(LabelShapeKind::Round)
    })
    .unwrap();
    shaped["guide_regions"] = json!([
        {"x_mm": 0.0, "y_mm": 10.0, "width_mm": 50.0, "height_mm": 8.0, "name": "禁印区", "no_print": true}
    ]);
    let summary = validate_resource(ResourceKind::Template, &shaped).unwrap();
    assert_eq!(summary["label_shape_kind"], json!("round"));

    // Malformed v1 label_shape is rejected.
    for (name, bad) in malformed_shape_payloads() {
        let mut doc = mono_v1_doc();
        doc["label_shape"] = bad;
        assert!(
            validate_resource(ResourceKind::Template, &doc).is_err(),
            "expected malformed v1 label_shape `{name}` to be rejected"
        );
    }

    // SQLite round-trip for both v1 and v3 templates via Store.
    let store = Store::open(Path::new(":memory:")).unwrap();

    let saved_v1 = store
        .save_resource_for_editor(
            ResourceKind::Template,
            EditorKind::Mono,
            None,
            "圆标 v1",
            shaped.clone(),
            None,
        )
        .unwrap();
    let loaded_v1 = store
        .resource_by_editor(
            ResourceKind::Template,
            saved_v1["id"].as_str().unwrap(),
            EditorKind::Mono,
        )
        .unwrap()
        .unwrap();
    assert_eq!(loaded_v1["document"]["label_shape"], shaped["label_shape"]);

    let mut v3 = unified_doc("monochrome");
    v3["canvas"]["label_shape"] = serde_json::to_value(LabelShape {
        kind: LabelShapeKind::Flag,
        folds: vec![FoldLine {
            position_axis: ShapeAxis::Cross,
            position_mm: None,
            position_ratio: Some(0.5),
            style: Some(FoldLineStyle::Fold),
            invert_back_panel: Some(true),
        }],
        tails: Some(LabelTails {
            leading_mm: None,
            trailing_mm: Some(40.0),
            leading_width_mm: None,
            trailing_width_mm: Some(7.0),
        }),
        ..LabelShape::new(LabelShapeKind::Flag)
    })
    .unwrap();
    v3["canvas"]["cut_lines"] = json!([
        {"id": "c1", "shape": "line", "x_mm": 2.0, "y_mm": 12.0, "width_mm": 58.0, "height_mm": 0.0}
    ]);
    let saved_v3 = store
        .save_resource_for_editor(
            ResourceKind::Template,
            EditorKind::Unified,
            None,
            "旗帜标 v3",
            v3.clone(),
            None,
        )
        .unwrap();
    let loaded_v3 = store
        .resource_by_editor(
            ResourceKind::Template,
            saved_v3["id"].as_str().unwrap(),
            EditorKind::Unified,
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        loaded_v3["document"]["canvas"]["label_shape"],
        v3["canvas"]["label_shape"]
    );
    assert_eq!(
        loaded_v3["document"]["canvas"]["cut_lines"],
        v3["canvas"]["cut_lines"]
    );
}
