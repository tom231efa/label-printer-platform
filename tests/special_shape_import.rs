//! Integration tests for S-13 label-shape extraction in Brother `.lbx`/`.xml` and Epson `.leb` importers.
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use label_printer_platform::{
    editor_store::{ResourceKind, validate_resource},
    label_import,
    print_profiles::{
        CenterHole, FoldLine, FoldLineStyle, LabelShape, LabelShapeKind, LabelTails, LaminateZone,
        ShapeAxis, ShapeRect,
    },
};
use serde_json::Value;
use std::io::Cursor;

fn build_lbx_xml(
    printer_name: &str,
    format: Option<u32>,
    width_mm: f64,
    height_mm: f64,
    auto_length: bool,
) -> Vec<u8> {
    let w_pt = width_mm * 72.0 / 25.4;
    let h_pt = height_mm * 72.0 / 25.4;
    let fmt_attr = format
        .map(|f| format!(r#" format="{f}""#))
        .unwrap_or_default();
    let prn_attr = if printer_name.is_empty() {
        String::new()
    } else {
        format!(r#" printerName="{printer_name}""#)
    };
    let auto_str = if auto_length { "true" } else { "false" };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<pt:document xmlns:pt="http://schemas.brother.info/ptouch/2007/lbx/main"
             xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style">
  <style:sheet>
    <style:paper width="{w_pt:.2}pt" height="{h_pt:.2}pt"
                 marginLeft="2.8pt" marginRight="2.8pt" marginTop="2.8pt" marginBottom="2.8pt"
                 orientation="landscape" autoLength="{auto_str}"{fmt_attr}{prn_attr}/>
    <style:backGround x="2.8pt" y="2.8pt" width="120pt" height="40pt" brushStyle="NULL" brushId="0"/>
    <pt:objects/>
  </style:sheet>
</pt:document>"#
    )
    .into_bytes()
}

fn import_lbx_shape(
    printer_name: &str,
    format: Option<u32>,
    width_mm: f64,
    height_mm: f64,
    auto_length: bool,
) -> Option<LabelShape> {
    let xml = build_lbx_xml(printer_name, format, width_mm, height_mm, auto_length);
    let res = label_import::identify("sample.xml", &xml).unwrap();
    assert_eq!(res["supported"], true, "unexpected failure: {res}");
    validate_resource(ResourceKind::Template, &res["document"]).unwrap();
    res["document"]
        .get("label_shape")
        .map(|v| serde_json::from_value::<LabelShape>(v.clone()).unwrap())
}

fn make_bmp() -> Vec<u8> {
    let img = RgbImage::from_fn(4, 4, |_, _| Rgb([255, 255, 255]));
    let mut cur = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, ImageFormat::Bmp)
        .unwrap();
    cur.into_inner()
}

fn push_cstr_u16(buf: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    buf.extend_from_slice(&[0xFF, 0xFE, 0xFF]);
    buf.push(units.len() as u8);
    for u in units {
        buf.extend_from_slice(&u.to_le_bytes());
    }
}

fn build_leb(
    tape_name: &str,
    tape_type: &str,
    width_mm: f64,
    height_mm: f64,
    tape_kind_id: u16,
    v1_hi: u16,
) -> Vec<u8> {
    let mut out = make_bmp();
    let mut hdr = vec![0u8; 0x80];
    let title: Vec<u8> = "Label Editor D for Windows"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    hdr[..title.len()].copy_from_slice(&title);
    out.extend_from_slice(&hdr);
    out.extend_from_slice(&1u32.to_le_bytes()); // sub_ver
    out.extend_from_slice(&1u32.to_le_bytes()); // n_fonts
    push_cstr_u16(&mut out, "Arial");

    // TapeSetup (doc_ver = 9 => tape_ver = 3)
    out.extend_from_slice(&0u16.to_le_bytes());
    push_cstr_u16(&mut out, tape_name);
    out.extend_from_slice(&0u32.to_le_bytes());
    push_cstr_u16(&mut out, tape_type);
    out.extend_from_slice(&height_mm.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // strip_count
    out.extend_from_slice(&(width_mm * 100.0).to_le_bytes()); // size_x_001mm
    out.extend_from_slice(&(height_mm * 100.0).to_le_bytes()); // size_y_001mm
    out.extend_from_slice(&0u32.to_le_bytes()); // auto_len
    out.extend_from_slice(&1u32.to_le_bytes()); // landscape
    out.extend_from_slice(&(width_mm * 100.0).to_le_bytes());
    out.extend_from_slice(&(height_mm * 100.0).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0.0f64.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x00FF_FFFFu32.to_le_bytes()); // bg_colorref
    out.resize(out.len() + 16, 0);
    push_cstr_u16(&mut out, "");
    push_cstr_u16(&mut out, "");
    out.resize(out.len() + 2 + 12, 0);
    // tape_ver >= 1: packed (v1_hi << 16) | tape_kind_id
    let v1_word = (u32::from(v1_hi) << 16) | u32::from(tape_kind_id);
    out.extend_from_slice(&v1_word.to_le_bytes());
    // tape_ver >= 2
    out.resize(out.len() + 7 * 4 + 32 + 16 + 8 + 8, 0);
    push_cstr_u16(&mut out, "");
    out.resize(out.len() + 4 + 24, 0);
    // tape_ver >= 3
    out.resize(out.len() + 2 + 4 + 0x79 * 16 + 4 + 8, 0);

    // page_count = 1, obj_count = 0
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn import_leb_shape(
    tape_name: &str,
    tape_type: &str,
    width_mm: f64,
    height_mm: f64,
    tape_kind_id: u16,
    v1_hi: u16,
) -> Option<LabelShape> {
    let raw = build_leb(
        tape_name,
        tape_type,
        width_mm,
        height_mm,
        tape_kind_id,
        v1_hi,
    );
    let res: Value = label_import::identify("sample.leb", &raw).unwrap();
    assert_eq!(res["supported"], true, "unexpected failure: {res}");
    validate_resource(ResourceKind::Template, &res["document"]).unwrap();
    res["document"]
        .get("label_shape")
        .map(|v| serde_json::from_value::<LabelShape>(v.clone()).unwrap())
}

#[test]
fn brother_lbx_extracts_special_shapes_and_disambiguates_colliding_format_ids() {
    // Round 58 mm CD/DVD with 22 mm center hole (format=273).
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(273), 58.2, 58.2, false),
        Some(LabelShape {
            kind: LabelShapeKind::Round,
            center_hole: Some(CenterHole::centered(22.0)),
            ..LabelShape::new(LabelShapeKind::Round)
        })
    );
    // Round 12 mm & 24 mm without center hole (format=362, 363).
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(362), 12.0, 12.0, false),
        Some(LabelShape::round())
    );
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(363), 24.1, 24.1, false),
        Some(LabelShape::round())
    );
    // QL2 special die-cut formats 460..=464.
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(460), 26.0, 57.0, false),
        Some(LabelShape {
            kind: LabelShapeKind::PriceTag,
            folds: vec![FoldLine {
                position_axis: ShapeAxis::Feed,
                position_mm: None,
                position_ratio: Some(0.5),
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            }],
            ..LabelShape::new(LabelShapeKind::PriceTag)
        })
    );
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(461), 25.4, 254.0, false),
        Some(LabelShape {
            kind: LabelShapeKind::Wristband,
            tails: Some(LabelTails {
                leading_mm: Some(80.01),
                trailing_mm: Some(35.98),
                leading_width_mm: None,
                trailing_width_mm: None,
            }),
            ..LabelShape::new(LabelShapeKind::Wristband)
        })
    );
    for (fmt, w, h) in [(462, 18.0, 30.0), (463, 21.0, 35.0)] {
        assert_eq!(
            import_lbx_shape("Brother QL-820NWB", Some(fmt), w, h, false),
            Some(LabelShape {
                kind: LabelShapeKind::Glasses,
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Feed,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                }],
                ..LabelShape::new(LabelShapeKind::Glasses)
            })
        );
    }
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(464), 47.0, 71.0, false),
        Some(LabelShape::new(LabelShapeKind::SelfExpiring))
    );

    // Colliding ID 447: PT FLe flag vs TD rectangular die-cut.
    assert_eq!(
        import_lbx_shape("Brother PT-E850TKW", Some(447), 21.0, 45.0, false),
        Some(LabelShape {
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
    );
    assert_eq!(
        import_lbx_shape("Brother TD-4550DNWB", Some(447), 60.0, 100.0, false),
        Some(LabelShape::new(LabelShapeKind::Rectangular))
    );

    // Colliding ID 419: PT heat-shrink tube vs TD 102x51 die-cut.
    assert_eq!(
        import_lbx_shape("Brother PT-E850TKW", Some(419), 23.7, 500.0, true),
        Some(LabelShape::new(LabelShapeKind::Tube))
    );
    assert_eq!(
        import_lbx_shape("Brother TD-4550DNWB", Some(419), 101.6, 49.9, false),
        Some(LabelShape::new(LabelShapeKind::Rectangular))
    );
    // Colliding ID 415: TD 102 mm continuous roll.
    assert_eq!(
        import_lbx_shape("Brother TD-4000", Some(415), 101.6, 200.0, false),
        Some(LabelShape::new(LabelShapeKind::Continuous))
    );

    // Colliding IDs 457/458: PT self-laminating 24/36 mm vs TP-M5000N ribbon continuous roll.
    assert_eq!(
        import_lbx_shape("Brother PT-E550W", Some(457), 24.0, 54.0, false),
        Some(LabelShape {
            kind: LabelShapeKind::SelfLaminating,
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    cross_start_mm: Some(10.0),
                    ..ShapeRect::default()
                },
                outside_printable: false,
            }),
            ..LabelShape::new(LabelShapeKind::SelfLaminating)
        })
    );
    assert_eq!(
        import_lbx_shape("Brother PT-E550W", Some(458), 36.0, 70.0, false),
        Some(LabelShape {
            kind: LabelShapeKind::SelfLaminating,
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    cross_start_mm: Some(15.0),
                    ..ShapeRect::default()
                },
                outside_printable: false,
            }),
            ..LabelShape::new(LabelShapeKind::SelfLaminating)
        })
    );
    assert_eq!(
        import_lbx_shape("Brother TP-M5000N", Some(457), 50.0, 100.0, false),
        Some(LabelShape::new(LabelShapeKind::Continuous))
    );

    // Standard continuous & rectangular die-cut, plus omitted format.
    assert_eq!(
        import_lbx_shape("Brother PT-P900W", Some(261), 24.0, 80.0, true),
        Some(LabelShape::new(LabelShapeKind::Continuous))
    );
    assert_eq!(
        import_lbx_shape("Brother QL-820NWB", Some(271), 29.0, 90.0, false),
        Some(LabelShape::new(LabelShapeKind::Rectangular))
    );
    assert_eq!(import_lbx_shape("", None, 24.0, 60.0, false), None);
}

#[test]
fn epson_leb_extracts_special_shapes_from_tape_kind_id_and_name_fallback() {
    // Continuous tape (tape_kind_id=0) vs 100 mm pre-cut rectangular (v1_hi=160).
    assert_eq!(
        import_leb_shape("24mm", "Standard", 60.0, 24.0, 0, 0),
        Some(LabelShape::new(LabelShapeKind::Continuous))
    );
    assert_eq!(
        import_leb_shape("100mm(Pre-cut Label)", "Standard", 90.0, 45.0, 0, 160),
        Some(LabelShape::new(LabelShapeKind::Rectangular))
    );

    // Continuous self-laminating cable tapes (kind 1 = 24 mm, kind 2 = 36 mm).
    assert_eq!(
        import_leb_shape("24mm cable tape", "Cable", 50.0, 24.0, 1, 0),
        Some(LabelShape {
            kind: LabelShapeKind::SelfLaminating,
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    cross_start_mm: Some(7.0),
                    ..ShapeRect::default()
                },
                outside_printable: false,
            }),
            ..LabelShape::new(LabelShapeKind::SelfLaminating)
        })
    );
    assert_eq!(
        import_leb_shape("36mm cable tape", "Cable", 50.0, 36.0, 2, 0),
        Some(LabelShape {
            kind: LabelShapeKind::SelfLaminating,
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    cross_start_mm: Some(12.0),
                    ..ShapeRect::default()
                },
                outside_printable: false,
            }),
            ..LabelShape::new(LabelShapeKind::SelfLaminating)
        })
    );

    // Index / folder tapes (kind 3, 4, 9).
    for kind in [3u16, 4, 9] {
        assert_eq!(
            import_leb_shape("24mm index", "Index", 60.0, 24.0, kind, 0),
            Some(LabelShape {
                kind: LabelShapeKind::Folder,
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Cross,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                }],
                ..LabelShape::new(LabelShapeKind::Folder)
            })
        );
    }

    // Heat-shrink tubes (continuous 5..=8, 10..=13; die-cut 75, 76).
    for kind in [5u16, 8, 12, 13, 75, 76] {
        assert_eq!(
            import_leb_shape("Shrink Tube", "Tube", 40.0, 11.0, kind, 0),
            Some(LabelShape::new(LabelShapeKind::Tube))
        );
    }

    // Die-cut oval (20), circle (21), rectangle (22, 40..=44).
    assert_eq!(
        import_leb_shape("Die-Cut Oval 1\"x1.5\"", "DieCut", 38.1, 25.4, 20, 0),
        Some(LabelShape::new(LabelShapeKind::Oval))
    );
    assert_eq!(
        import_leb_shape("Die-Cut Circle 1\"", "DieCut", 25.4, 25.4, 21, 0),
        Some(LabelShape::new(LabelShapeKind::Round))
    );
    for kind in [22u16, 40, 44] {
        assert_eq!(
            import_leb_shape("Die-Cut Rectangle", "DieCut", 38.1, 25.4, kind, 0),
            Some(LabelShape::new(LabelShapeKind::Rectangular))
        );
    }

    // Die-cut self-laminating #1 (71 -> 5.3 mm) and #2/#3/#4 (72..=74 -> 11.7 mm).
    assert_eq!(
        import_leb_shape("Die-Cut Self-Lam #1", "Cable", 19.0, 12.7, 71, 0),
        Some(LabelShape {
            kind: LabelShapeKind::SelfLaminating,
            laminate_zone: Some(LaminateZone {
                region: ShapeRect {
                    cross_start_mm: Some(5.3),
                    ..ShapeRect::default()
                },
                outside_printable: false,
            }),
            ..LabelShape::new(LabelShapeKind::SelfLaminating)
        })
    );
    for kind in [72u16, 73, 74] {
        assert_eq!(
            import_leb_shape("Die-Cut Self-Lam #2", "Cable", 38.1, 25.4, kind, 0),
            Some(LabelShape {
                kind: LabelShapeKind::SelfLaminating,
                laminate_zone: Some(LaminateZone {
                    region: ShapeRect {
                        cross_start_mm: Some(11.7),
                        ..ShapeRect::default()
                    },
                    outside_printable: false,
                }),
                ..LabelShape::new(LabelShapeKind::SelfLaminating)
            })
        );
    }

    // Name-only fallback when tape_kind_id is 0.
    assert_eq!(
        import_leb_shape("Die-Cut Circle 1\"", "DieCut", 25.4, 25.4, 0, 0),
        Some(LabelShape::new(LabelShapeKind::Round))
    );
}
