//! Independent unit tests for QL2 (`ql2-bson`) media-chip DC1/BSON/v1 binary framing and
//! semantic decoding.
use super::{
    chip::{
        BSON_DOCUMENT_LEN, DC1_HEADER_LEN, DC1_RESPONSE_LEN, MEDIA_CHIP_REQUEST,
        Ql2ChipColorStructure, Ql2ChipGeometryDots, Ql2ChipShape, Ql2Dc1Result, Ql2MediaChipV1,
        SNMP_MEDIA_CHIP_OID, V1_BINARY_LEN, decode_bson_media_chip, decode_dc1_response,
        encode_bson_media_chip, encode_dc1_response, parse_dc1_header,
    },
    encoding::{Ql2Compression, Ql2PrintOptions, Ql2Resolution, encode_job},
    encoding_tests::make_rgba_png,
    media::{self, Ql2MediaKind, Ql2MediaShape, from_chip},
    models::{
        BROTHER_SNMP_MEDIA_CHIP_OID, BROTHER_SNMP_STATUS_OID, QL_2010, QL_2140NW, QL_2150NWB,
        QL_4150NWB, QL2_SERIES_CODE, Ql2Model,
    },
    net::{
        Ql2LinkTimeouts, Ql2NetTarget, build_snmp_test_reply, encode_oid_arcs_for_test,
        print_job_auto_at, probe_with_chip_at, requested_snmp_oid,
    },
    status::{
        check_ready_for, chip_media_for_status, evaluate_with_chip, parse_status,
        summarize_with_loaded_chip,
    },
};
use crate::protocol::device_state::PrintFailure;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, UdpSocket},
};

/// Builds a 141-byte v1 binary fixture from raw little-endian bytes independently of the
/// module's encoder to verify every field offset and signedness rule.
fn raw_v1_fixture_62mm_bicolor() -> [u8; V1_BINARY_LEN] {
    let mut raw = [0_u8; V1_BINARY_LEN];
    // 0x00: paper_size_id = 259 (0x0103)
    raw[0x00..0x02].copy_from_slice(&259_u16.to_le_bytes());
    // 0x02..0x22: product_name_mm ("DN-2251RB 62mm")
    let mm = b"DN-2251RB 62mm";
    raw[0x02..0x02 + mm.len()].copy_from_slice(mm);
    // 0x22..0x42: product_name_inch ("2.4 in")
    let inch = b"2.4 in";
    raw[0x22..0x22 + inch.len()].copy_from_slice(inch);
    // 0x42: tape_width_cent_inch = 244 (2.44 in)
    raw[0x42..0x44].copy_from_slice(&244_u16.to_le_bytes());
    // 0x44: tape_length_cent_inch = 0 (continuous)
    raw[0x44..0x46].copy_from_slice(&0_u16.to_le_bytes());
    // 0x46: media_total_length_mm = 15240 (15.24 m)
    raw[0x46..0x48].copy_from_slice(&15_240_u16.to_le_bytes());
    // 0x48: media_constraints = 0x03
    raw[0x48] = 0x03;
    // 0x49: media_shape_type = 1 (Standard)
    raw[0x49] = 1;
    // 0x4A: effective_print_width_cent_mm = 5900 (59.00 mm)
    raw[0x4A..0x4C].copy_from_slice(&5_900_u16.to_le_bytes());
    // 0x4C: head_dot_count = 720
    raw[0x4C..0x4E].copy_from_slice(&720_u16.to_le_bytes());
    // 0x4E: media_color_type = 1 (BiColor)
    raw[0x4E] = 1;
    // 0x4F..0x58: text1 (black), text2 (red), background (white)
    raw[0x4F..0x52].copy_from_slice(&[0x00, 0x00, 0x00]);
    raw[0x52..0x55].copy_from_slice(&[0xFF, 0x00, 0x00]);
    raw[0x55..0x58].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    // 0x58..0x6F: 12 signed i16_le header* fields (explicitly include negative values!)
    let header_vals: [i16; 12] = [-150, 100, 200, 6000, 6100, 6200, -18, 12, 24, 697, 709, 720];
    for (idx, val) in header_vals.iter().enumerate() {
        let off = 0x58 + idx * 2;
        raw[off..off + 2].copy_from_slice(&val.to_le_bytes());
    }
    // 0x70..0x89: 13 unsigned u16_le feeder* + gap fields (explicitly include > 32767!)
    let feeder_vals: [u16; 13] = [
        0, 300, 350, 40_000, 40_500, 41_000, 0, 0, 35, 40, 35_000, 35_035, 35_070,
    ];
    for (idx, val) in feeder_vals.iter().enumerate() {
        let off = 0x70 + idx * 2;
        raw[off..off + 2].copy_from_slice(&val.to_le_bytes());
    }
    // 0x8A..0x8C: manufacturer_id, tape_width_mm, tape_length_mm
    raw[0x8A] = 0x01;
    raw[0x8B] = 62;
    raw[0x8C] = 0;
    raw
}

fn wrap_raw_bson(v1: &[u8]) -> Vec<u8> {
    let mut doc = Vec::new();
    let total = (4 + 1 + 2 + 4 + 1 + v1.len() + 1) as i32;
    doc.extend_from_slice(&total.to_le_bytes());
    doc.push(0x05); // Binary
    doc.extend_from_slice(b"1\0");
    doc.extend_from_slice(&(v1.len() as i32).to_le_bytes());
    doc.push(0x00); // subtype
    doc.extend_from_slice(v1);
    doc.push(0x00); // terminator
    doc
}

fn wrap_raw_dc1(result: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(DC1_HEADER_LEN + payload.len());
    frame.extend_from_slice(&[0x49, 0x4C, result]);
    frame.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    frame.extend_from_slice(payload);
    frame
}

#[test]
fn constants_match_wire_spec() {
    assert_eq!(
        MEDIA_CHIP_REQUEST,
        [0x1B, 0x69, 0x11, 0x49, 0x4C, 0x00, 0x00, 0x00]
    );
    assert_eq!(
        SNMP_MEDIA_CHIP_OID,
        &[1, 3, 6, 1, 4, 1, 2435, 3, 3, 9, 1, 8, 1, 50, 1, 2, 1]
    );
    assert_eq!(DC1_HEADER_LEN, 5);
    assert_eq!(BSON_DOCUMENT_LEN, 154);
    assert_eq!(V1_BINARY_LEN, 141);
    assert_eq!(DC1_RESPONSE_LEN, 159);
}

#[test]
fn decodes_all_42_fields_signed_and_unsigned_and_roundtrips() {
    let raw_v1 = raw_v1_fixture_62mm_bicolor();
    let raw_bson = wrap_raw_bson(&raw_v1);
    assert_eq!(raw_bson.len(), 154);
    let raw_dc1 = wrap_raw_dc1(0x00, &raw_bson);
    assert_eq!(raw_dc1.len(), 159);

    let header = parse_dc1_header(&raw_dc1).expect("valid DC1 header");
    assert_eq!(header.cmd1, 0x49);
    assert_eq!(header.cmd2, 0x4C);
    assert_eq!(header.result, Ql2Dc1Result::Ok);
    assert_eq!(header.payload_len, 154);

    let chip = decode_dc1_response(&raw_dc1).expect("decode 159B DC1 response");
    assert_eq!(chip.paper_size_id, 259);
    assert_eq!(chip.product_name_mm, "DN-2251RB 62mm");
    assert_eq!(chip.product_name_inch, "2.4 in");
    assert_eq!(chip.tape_width_cent_inch, 244);
    assert_eq!(chip.tape_length_cent_inch, 0);
    assert_eq!(chip.media_total_length_mm, 15_240);
    assert_eq!(chip.media_constraints, 0x03);
    assert_eq!(chip.media_shape_type, 1);
    assert_eq!(chip.effective_print_width_cent_mm, 5_900);
    assert_eq!(chip.head_dot_count, 720);
    assert_eq!(chip.media_color_type, 1);
    assert_eq!(chip.text_color_1_rgb, [0, 0, 0]);
    assert_eq!(chip.text_color_2_rgb, [255, 0, 0]);
    assert_eq!(chip.background_color_rgb, [255, 255, 255]);
    // Signed i16 checks (negative values preserved)
    assert_eq!(chip.header_paper_begin_cent_mm, -150);
    assert_eq!(chip.header_paper_begin_dot, -18);
    assert_eq!(chip.header_printable_begin_dot, 12);
    assert_eq!(chip.header_printable_end_dot, 709);
    assert_eq!(chip.header_paper_end_dot, 720);
    // Unsigned u16 checks (> 32767 preserved without sign-extension)
    assert_eq!(chip.feeder_guarantee_end_cent_mm, 40_000);
    assert_eq!(chip.feeder_printable_end_cent_mm, 40_500);
    assert_eq!(chip.feeder_paper_end_cent_mm, 41_000);
    assert_eq!(chip.feeder_guarantee_end_dot, 35_000);
    assert_eq!(chip.feeder_printable_end_dot, 35_035);
    assert_eq!(chip.feeder_paper_end_dot, 35_070);
    assert_eq!(chip.manufacturer_id, 0x01);
    assert_eq!(chip.tape_width_mm, 62);
    assert_eq!(chip.tape_length_mm, 0);

    // Exact byte-for-byte roundtrip through v1 binary, BSON, and DC1
    assert_eq!(chip.to_bytes().expect("v1 encode"), raw_v1);
    assert_eq!(
        encode_bson_media_chip(&chip)
            .expect("bson encode")
            .as_slice(),
        raw_bson.as_slice()
    );
    assert_eq!(
        encode_dc1_response(&chip).expect("dc1 encode").as_slice(),
        raw_dc1.as_slice()
    );

    // Semantic summary + catalog matching
    let summary = chip.summarize(Some(&QL_2140NW));
    assert_eq!(summary.kind, Ql2MediaKind::Continuous);
    assert_eq!(summary.shape, Ql2ChipShape::Standard);
    assert_eq!(summary.color_structure, Ql2ChipColorStructure::BiColor);
    assert_eq!(summary.printable_dots_cross_feed, Some(697));
    assert_eq!(summary.printable_dots_feed, Some(35_000));
    assert_eq!(summary.matched_catalog_code.as_deref(), Some("62"));
    assert_eq!(summary.display_name, "DN-2251RB 62mm");
}

#[test]
fn summarizes_4inch_die_cut_chip_and_matches_catalog() {
    let mut chip = Ql2MediaChipV1::from_bytes(&raw_v1_fixture_62mm_bicolor()).unwrap();
    chip.paper_size_id = 385;
    chip.product_name_mm = String::new();
    chip.media_color_type = 0;
    chip.media_shape_type = 1;
    chip.head_dot_count = 1_280;
    chip.header_printable_begin_dot = 24;
    chip.header_printable_end_dot = 1_224;
    chip.feeder_printable_begin_dot = 35;
    chip.feeder_printable_end_dot = 1_902;
    chip.tape_width_mm = 104;
    chip.tape_length_mm = 164;

    let bson = encode_bson_media_chip(&chip).unwrap();
    let decoded = decode_bson_media_chip(&bson).unwrap();
    let summary = decoded.summarize(Some(&QL_4150NWB));
    assert_eq!(summary.kind, Ql2MediaKind::DieCut);
    assert_eq!(summary.color_structure, Ql2ChipColorStructure::Monochrome);
    assert_eq!(summary.printable_dots_cross_feed, Some(1_200));
    assert_eq!(summary.printable_dots_feed, Some(1_867));
    assert_eq!(summary.matched_catalog_code.as_deref(), Some("103.6x164"));
    assert_eq!(summary.display_name, "模切标签 103.6×164 mm");
}

#[test]
fn rejects_malformed_dc1_and_bson_frames() {
    let raw_v1 = raw_v1_fixture_62mm_bicolor();
    let raw_bson = wrap_raw_bson(&raw_v1);

    // DC1 error result
    let err_dc1 = wrap_raw_dc1(0x01, &[]);
    assert_eq!(
        parse_dc1_header(&err_dc1).unwrap().result,
        Ql2Dc1Result::Error
    );
    assert!(decode_dc1_response(&err_dc1).is_err());

    // DC1 invalid result byte
    assert!(parse_dc1_header(&wrap_raw_dc1(0x02, &raw_bson)).is_err());
    // DC1 wrong command bytes
    let mut bad_cmd = wrap_raw_dc1(0x00, &raw_bson);
    bad_cmd[0] = 0x58;
    assert!(decode_dc1_response(&bad_cmd).is_err());
    // DC1 truncated payload
    let trunc_dc1 = wrap_raw_dc1(0x00, &raw_bson)[..100].to_vec();
    assert!(decode_dc1_response(&trunc_dc1).is_err());

    // BSON binary payload 140 bytes (not strict 141)
    assert!(decode_bson_media_chip(&wrap_raw_bson(&raw_v1[..140])).is_err());
    // BSON binary payload 142 bytes (not strict 141)
    let mut v1_142 = raw_v1.to_vec();
    v1_142.push(0);
    assert!(decode_bson_media_chip(&wrap_raw_bson(&v1_142)).is_err());

    // BSON wrong key ("2" instead of "1")
    let mut wrong_key = raw_bson.clone();
    wrong_key[5] = b'2';
    assert!(decode_bson_media_chip(&wrong_key).is_err());

    // BSON missing trailing NUL terminator
    let mut bad_term = raw_bson.clone();
    *bad_term.last_mut().unwrap() = 0x01;
    assert!(decode_bson_media_chip(&bad_term).is_err());

    // BSON declared doc_len mismatch
    let mut bad_len = raw_bson.clone();
    bad_len[0] = 150;
    assert!(decode_bson_media_chip(&bad_len).is_err());
}

#[test]
fn decodes_all_chip_shape_variants() {
    assert_eq!(Ql2ChipShape::from_byte(0), Ql2ChipShape::Undefined);
    assert_eq!(Ql2ChipShape::from_byte(1), Ql2ChipShape::Standard);
    assert_eq!(Ql2ChipShape::from_byte(2), Ql2ChipShape::Round);
    assert_eq!(Ql2ChipShape::from_byte(3), Ql2ChipShape::Glasses);
    assert_eq!(Ql2ChipShape::from_byte(4), Ql2ChipShape::Wristband);
    assert_eq!(Ql2ChipShape::from_byte(5), Ql2ChipShape::PriceTag);
    assert_eq!(Ql2ChipShape::from_byte(6), Ql2ChipShape::SelfExpiring);
    assert_eq!(Ql2ChipShape::from_byte(99), Ql2ChipShape::Unknown(99));
}

fn chip_from_spec(
    paper_size_id: u16,
    name: &str,
    head_dot_count: u16,
    style: (u8, u8),
    dims: (u8, u8, u16, u16),
    header: [i16; 6],
    feeder: [u16; 6],
) -> Ql2MediaChipV1 {
    let (shape, color) = style;
    Ql2MediaChipV1 {
        paper_size_id,
        product_name_mm: name.into(),
        product_name_inch: name.into(),
        tape_width_cent_inch: dims.2,
        tape_length_cent_inch: dims.3,
        media_total_length_mm: 15_240,
        media_constraints: 0,
        media_shape_type: shape,
        effective_print_width_cent_mm: if head_dot_count == 1_280 {
            10_842
        } else {
            6_098
        },
        head_dot_count,
        media_color_type: color,
        text_color_1_rgb: [0, 0, 0],
        text_color_2_rgb: if color == 1 { [255, 0, 0] } else { [0, 0, 0] },
        background_color_rgb: [255, 255, 255],
        header_paper_begin_cent_mm: 0,
        header_printable_begin_cent_mm: 0,
        header_guarantee_begin_cent_mm: 0,
        header_guarantee_end_cent_mm: 0,
        header_printable_end_cent_mm: 0,
        header_paper_end_cent_mm: 0,
        header_paper_begin_dot: header[0],
        header_printable_begin_dot: header[1],
        header_guarantee_begin_dot: header[2],
        header_guarantee_end_dot: header[3],
        header_printable_end_dot: header[4],
        header_paper_end_dot: header[5],
        feeder_paper_begin_cent_mm: 0,
        feeder_printable_begin_cent_mm: 0,
        feeder_guarantee_begin_cent_mm: 0,
        feeder_guarantee_end_cent_mm: 0,
        feeder_printable_end_cent_mm: 0,
        feeder_paper_end_cent_mm: 0,
        approximate_label_gap_cent_mm: 300,
        feeder_paper_begin_dot: feeder[0],
        feeder_printable_begin_dot: feeder[1],
        feeder_guarantee_begin_dot: feeder[2],
        feeder_guarantee_end_dot: feeder[3],
        feeder_printable_end_dot: feeder[4],
        feeder_paper_end_dot: feeder[5],
        manufacturer_id: 1,
        tape_width_mm: dims.0,
        tape_length_mm: dims.1,
    }
}

fn status_frame(
    model: &Ql2Model,
    media_type: u8,
    width: u8,
    length: u8,
    status_type: u8,
    phase: u8,
) -> [u8; 32] {
    let mut f = [0_u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, QL2_SERIES_CODE, model.model_code, 0x30]);
    f[10] = width;
    f[11] = media_type;
    f[15] = 0x01; // Mode 9 supported
    f[16] = 0x37; // 100% remaining
    f[17] = length;
    f[18] = status_type;
    f[19] = phase;
    f[25] = 0x01;
    f
}

#[test]
fn from_chip_matches_verified_recommended_margin_geometry_across_720_and_1280_heads() {
    // 1. 720-pin 62 mm continuous with negative paper begin (-7) and paper end > head (726)
    let c62 = chip_from_spec(
        901,
        "Custom 62mm RB",
        720,
        (1, 1),
        (62, 0, 244, 0),
        [-7, 0, 12, 709, 720, 726],
        [0, 35, 35, 11_811, 11_811, 11_846],
    )
    .summarize(Some(&QL_2150NWB));
    let m62 = from_chip(&QL_2150NWB, &c62).unwrap();
    let cat62 = media::find_media(&QL_2150NWB, "62").unwrap();
    assert!(m62.is_dynamic_chip());
    assert_eq!(m62.left_margin_pins, cat62.left_margin_pins);
    assert_eq!(m62.printable_pins, cat62.printable_pins);
    assert_eq!(m62.right_margin_pins, cat62.right_margin_pins);
    assert_eq!(m62.width_offset_dots, cat62.width_offset_dots);
    assert_eq!(m62.length_offset_dots, cat62.length_offset_dots);
    assert!(m62.two_color_capable);
    assert!(!m62.energy_up);

    // 2. Non-62 mm continuous bi-color chip stays conservatively monochrome-only.
    let c45_bi = chip_from_spec(
        902,
        "Custom 45mm RB",
        720,
        (1, 1),
        (45, 0, 177, 0),
        [-7, 0, 12, 502, 514, 524],
        [0, 45, 45, 0, 0, 0],
    )
    .summarize(Some(&QL_2150NWB));
    let m45 = from_chip(&QL_2150NWB, &c45_bi).unwrap();
    assert!(!m45.two_color_capable);
    assert_eq!(m45.left_margin_pins, 12);
    assert_eq!(m45.printable_pins, 490);
    assert_eq!(m45.right_margin_pins, 218);
    assert_eq!(m45.length_offset_dots, 45);
    let mut opts = Ql2PrintOptions::default_for(&QL_2150NWB);
    assert_eq!(opts.resolved_margin_dots(&QL_2150NWB, &m45).unwrap(), 45);
    opts.resolution = Ql2Resolution::HighResolution;
    assert_eq!(opts.resolved_margin_dots(&QL_2150NWB, &m45).unwrap(), 90);
    opts.margin_dots = Some(70);
    assert!(opts.resolved_margin_dots(&QL_2150NWB, &m45).is_err());

    // 3. 720-pin wristband geometry reproduces exact leading (945) and printable (1630) dots.
    let c_wb = chip_from_spec(
        903,
        "25.4x254 Custom Wristband",
        720,
        (4, 0),
        (25, 254, 100, 1000),
        [-30, 0, 0, 253, 270, 270],
        [0, 425, 945, 2575, 2610, 3000],
    )
    .summarize(Some(&QL_2150NWB));
    let m_wb = from_chip(&QL_2150NWB, &c_wb).unwrap();
    let cat_wb = media::find_media(&QL_2150NWB, "25x254wristband").unwrap();
    assert_eq!(m_wb.shape, Ql2MediaShape::Wristband);
    assert_eq!(m_wb.left_margin_pins, cat_wb.left_margin_pins);
    assert_eq!(m_wb.printable_pins, cat_wb.printable_pins);
    assert_eq!(m_wb.right_margin_pins, cat_wb.right_margin_pins);
    assert_eq!(m_wb.width_offset_dots, cat_wb.width_offset_dots);
    assert_eq!(
        m_wb.printable_length_dots_300,
        cat_wb.printable_length_dots_300
    );
    assert_eq!(m_wb.length_offset_dots, cat_wb.length_offset_dots);

    // 4. 1280-pin unknown 80x50 mm die-cut chip
    let c80 = chip_from_spec(
        904,
        "80x50 Custom DieCut",
        1_280,
        (1, 0),
        (80, 50, 315, 197),
        [12, 24, 30, 938, 944, 956],
        [0, 20, 35, 555, 570, 590],
    )
    .summarize(Some(&QL_4150NWB));
    let m80 = from_chip(&QL_4150NWB, &c80).unwrap();
    assert_eq!(m80.left_margin_pins, 30);
    assert_eq!(m80.printable_pins, 908);
    assert_eq!(m80.right_margin_pins, 342);
    assert_eq!(
        m80.left_margin_pins + m80.printable_pins + m80.right_margin_pins,
        1_280
    );
    assert_eq!(m80.printable_length_dots_300, Some(520));
    assert_eq!(m80.width_offset_dots, 18);
    assert_eq!(m80.length_offset_dots, 35);
}

#[test]
fn from_chip_rejects_incomplete_contradictory_and_unsupported_chips() {
    let valid_die = chip_from_spec(
        910,
        "40x30 Custom",
        720,
        (1, 0),
        (40, 30, 157, 118),
        [0, 12, 20, 440, 448, 460],
        [0, 20, 35, 335, 350, 370],
    )
    .summarize(Some(&QL_2150NWB));
    assert!(from_chip(&QL_2150NWB, &valid_die).is_ok());

    // Missing geometry_dots
    let mut missing_geom = valid_die.clone();
    missing_geom.geometry_dots = None;
    assert!(from_chip(&QL_2150NWB, &missing_geom).is_err());

    // Head dot count mismatch (1280 chip on 720-pin printer)
    assert!(from_chip(&QL_4150NWB, &valid_die).is_err());

    // Zero width
    let mut zero_w = valid_die.clone();
    zero_w.width_mm = 0;
    assert!(from_chip(&QL_2150NWB, &zero_w).is_err());

    // Die-cut with zero length
    let mut zero_l = valid_die.clone();
    zero_l.length_mm = 0;
    assert!(from_chip(&QL_2150NWB, &zero_l).is_err());

    // Continuous with non-zero length_cent_inch
    let mut cont_len = valid_die.clone();
    cont_len.kind = Ql2MediaKind::Continuous;
    cont_len.length_mm = 0;
    cont_len.length_cent_inch = 118;
    assert!(from_chip(&QL_2150NWB, &cont_len).is_err());

    // Continuous with die-cut-only shape (Round)
    let mut cont_round = valid_die.clone();
    cont_round.kind = Ql2MediaKind::Continuous;
    cont_round.length_mm = 0;
    cont_round.length_cent_inch = 0;
    cont_round.shape = Ql2ChipShape::Round;
    assert!(from_chip(&QL_2150NWB, &cont_round).is_err());

    // Metric mm vs imperial cent-inch conflict (40 mm vs 62 mm)
    let mut dim_conflict = valid_die.clone();
    dim_conflict.width_cent_inch = 244;
    assert!(from_chip(&QL_2150NWB, &dim_conflict).is_err());

    // Unknown color or unknown shape byte
    let mut bad_color = valid_die.clone();
    bad_color.color_structure = Ql2ChipColorStructure::Unknown(9);
    assert!(from_chip(&QL_2150NWB, &bad_color).is_err());
    let mut bad_shape = valid_die.clone();
    bad_shape.shape = Ql2ChipShape::Unknown(9);
    assert!(from_chip(&QL_2150NWB, &bad_shape).is_err());

    // Reversed / out-of-head header coordinates
    let mut rev_hdr = valid_die.clone();
    rev_hdr.geometry_dots = Some(Ql2ChipGeometryDots {
        header_guarantee_begin_dot: 450,
        header_guarantee_end_dot: 440,
        ..valid_die.geometry_dots.unwrap()
    });
    assert!(from_chip(&QL_2150NWB, &rev_hdr).is_err());

    let mut over_head = valid_die.clone();
    over_head.geometry_dots = Some(Ql2ChipGeometryDots {
        header_guarantee_end_dot: 725,
        header_printable_end_dot: 725,
        header_paper_end_dot: 730,
        ..valid_die.geometry_dots.unwrap()
    });
    assert!(from_chip(&QL_2150NWB, &over_head).is_err());

    // Paper width dots contradict nominal width (40 mm vs 15 mm)
    let mut tiny_hdr = valid_die.clone();
    tiny_hdr.geometry_dots = Some(Ql2ChipGeometryDots {
        header_paper_begin_dot: 0,
        header_printable_begin_dot: 10,
        header_guarantee_begin_dot: 20,
        header_guarantee_end_dot: 160,
        header_printable_end_dot: 170,
        header_paper_end_dot: 180,
        ..valid_die.geometry_dots.unwrap()
    });
    assert!(from_chip(&QL_2150NWB, &tiny_hdr).is_err());

    // Reversed feeder coordinates on die-cut
    let mut rev_feed = valid_die.clone();
    rev_feed.geometry_dots = Some(Ql2ChipGeometryDots {
        feeder_guarantee_begin_dot: 340,
        feeder_guarantee_end_dot: 335,
        ..valid_die.geometry_dots.unwrap()
    });
    assert!(from_chip(&QL_2150NWB, &rev_feed).is_err());

    // QL-2010 rejects round, special die-cut (price tag), and 54 mm continuous unknown chips.
    let mut round_chip = valid_die.clone();
    round_chip.shape = Ql2ChipShape::Round;
    assert!(from_chip(&QL_2150NWB, &round_chip).is_ok());
    assert!(from_chip(&QL_2010, &round_chip).is_err());

    let mut tag_chip = valid_die.clone();
    tag_chip.shape = Ql2ChipShape::PriceTag;
    assert!(from_chip(&QL_2010, &tag_chip).is_err());

    // Status vs chip mismatch & cover open rejection
    let status_ok = parse_status(&status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x00, 0x00)).unwrap();
    let dyn_media = chip_media_for_status(&status_ok, &QL_2150NWB, &valid_die).unwrap();
    assert!(!evaluate_with_chip(&status_ok, Some(&valid_die)).blocking);
    let summary = summarize_with_loaded_chip(&status_ok, Some(&valid_die));
    assert!(summary.can_print);
    assert_eq!(summary.loaded_media.display_name, "40x30 Custom");
    assert!(check_ready_for(&status_ok, &QL_2150NWB, &dyn_media).is_ok());

    let status_wrong = parse_status(&status_frame(&QL_2150NWB, 0x4B, 50, 30, 0x00, 0x00)).unwrap();
    assert!(chip_media_for_status(&status_wrong, &QL_2150NWB, &valid_die).is_err());
    assert!(evaluate_with_chip(&status_wrong, Some(&valid_die)).blocking);
    assert!(check_ready_for(&status_wrong, &QL_2150NWB, &dyn_media).is_err());

    let mut cover_open = status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x00, 0x00);
    cover_open[7] = 0x1D;
    let status_cover = parse_status(&cover_open).unwrap();
    assert!(evaluate_with_chip(&status_cover, Some(&valid_die)).blocking);
    assert!(check_ready_for(&status_cover, &QL_2150NWB, &dyn_media).is_err());
}

#[tokio::test]
async fn snmp_dynamic_chip_prints_exact_wire_and_rejects_swapped_chip_before_tcp_write() {
    let chip_a = chip_from_spec(
        955,
        "40x30 Unknown Tag",
        720,
        (5, 0),
        (40, 30, 157, 118),
        [0, 12, 20, 440, 448, 460],
        [0, 20, 35, 335, 350, 370],
    );
    let chip_b = chip_from_spec(
        956,
        "40x30 Different Pins",
        720,
        (5, 0),
        (40, 30, 157, 118),
        [0, 10, 10, 430, 440, 460],
        [0, 20, 35, 335, 350, 370],
    );
    let bson_a = encode_bson_media_chip(&chip_a).unwrap().to_vec();
    let bson_b = encode_bson_media_chip(&chip_b).unwrap().to_vec();

    let status_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_STATUS_OID);
    let chip_oid = encode_oid_arcs_for_test(&BROTHER_SNMP_MEDIA_CHIP_OID);
    let active_bson = Arc::new(Mutex::new(bson_a.clone()));
    let poll_step = Arc::new(AtomicUsize::new(0));
    let printing_mode = Arc::new(AtomicUsize::new(0));

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_addr = udp.local_addr().unwrap();
    let active_bson_srv = active_bson.clone();
    let poll_step_srv = poll_step.clone();
    let printing_mode_srv = printing_mode.clone();
    let snmp_task = tokio::spawn(async move {
        let mut buf = [0_u8; 1024];
        loop {
            let (n, from) = udp.recv_from(&mut buf).await.unwrap();
            let req = &buf[..n];
            let oid = requested_snmp_oid(req);
            let payload = if oid == chip_oid {
                active_bson_srv.lock().unwrap().clone()
            } else if oid == status_oid {
                let mode = printing_mode_srv.load(Ordering::SeqCst);
                let frame = if mode == 0 {
                    status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x00, 0x00)
                } else {
                    match poll_step_srv.fetch_add(1, Ordering::SeqCst) {
                        0 => status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x00, 0x00),
                        1 => status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x00, 0x00),
                        2 => status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x06, 0x01),
                        _ => status_frame(&QL_2150NWB, 0x4B, 40, 30, 0x00, 0x00),
                    }
                };
                frame.to_vec()
            } else {
                continue;
            };
            let reply = build_snmp_test_reply(req, None, &payload);
            udp.send_to(&reply, from).await.unwrap();
        }
    });

    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = tcp.local_addr().unwrap();
    let received_chunks: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let recv_srv = received_chunks.clone();
    let tcp_task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = tcp.accept().await {
            let mut data = Vec::new();
            let _ = stream.read_to_end(&mut data).await;
            recv_srv.lock().unwrap().push(data);
        }
    });

    let timeouts = Ql2LinkTimeouts {
        connect: Duration::from_millis(300),
        status: Duration::from_millis(250),
        write: Duration::from_millis(500),
        completion: Duration::from_millis(500),
        poll_start: Duration::from_millis(15),
        poll_steady: Duration::from_millis(30),
        poll_start_window: Duration::from_millis(60),
        snmp_attempts: 1,
        snmp_wait: Duration::from_millis(150),
    };

    // 1. Probe over SNMP returns unmatched 40x30 status + full chip summary with geometry_dots.
    let (probed_status, probed_chip) =
        probe_with_chip_at(tcp_addr, Some(agent_addr), &QL_2150NWB, timeouts)
            .await
            .unwrap();
    let probed_chip = probed_chip.expect("SNMP chip returned");
    assert_eq!(probed_chip.matched_catalog_code, None);
    let dyn_media = chip_media_for_status(&probed_status, &QL_2150NWB, &probed_chip).unwrap();
    assert_eq!(dyn_media.printable_pins, 420);
    assert_eq!(dyn_media.printable_length_dots_300, Some(300));

    let png = make_rgba_png(
        300,
        420,
        &[(0, 0, [0, 0, 0, 255]), (150, 210, [0, 0, 0, 255])],
    );
    let mut opts = Ql2PrintOptions::default_for(&QL_2150NWB);
    opts.margin_dots = Some(0);
    let target = Ql2NetTarget {
        address: tcp_addr,
        agent: Some(agent_addr),
        timeouts,
    };

    // 2. If the physical chip changes geometry before print starts (same 40x30 status bytes!),
    //    print_job_auto_at fails PreStart and transmits ZERO bytes on TCP.
    *active_bson.lock().unwrap() = bson_b;
    let swapped_err = print_job_auto_at(
        target,
        &QL_2150NWB,
        &[&png],
        &dyn_media,
        &opts,
        Some(&probed_status),
    )
    .await
    .unwrap_err();
    let pf = swapped_err
        .downcast_ref::<PrintFailure>()
        .expect("PrintFailure");
    assert!(matches!(pf, PrintFailure::PreStart { .. }));
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(
        received_chunks.lock().unwrap().iter().all(Vec::is_empty),
        "swapped chip must abort before writing any TCP bytes"
    );

    // 3. Restoring matching chip completes cleanly with exact wire bytes (Mode 9 + ESC i z 0B 40 30).
    *active_bson.lock().unwrap() = bson_a;
    printing_mode.store(1, Ordering::SeqCst);
    let outcome = print_job_auto_at(
        target,
        &QL_2150NWB,
        &[&png],
        &dyn_media,
        &opts,
        Some(&probed_status),
    )
    .await
    .unwrap();
    assert_eq!(outcome.completed_pages, 1);
    assert!(outcome.final_summary.can_print);
    tokio::time::sleep(Duration::from_millis(30)).await;
    let sent = received_chunks
        .lock()
        .unwrap()
        .iter()
        .find(|b| !b.is_empty())
        .cloned()
        .expect("transmitted bytes");
    let mut expected_opts = opts.clone();
    expected_opts.compression = Ql2Compression::Mode9;
    expected_opts.auto_status_notify = false;
    let expected = encode_job(&QL_2150NWB, &[&png], &dyn_media, &expected_opts).unwrap();
    assert_eq!(sent, expected.pages[0]);

    snmp_task.abort();
    tcp_task.abort();
}
