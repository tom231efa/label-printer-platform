use super::*;
use crate::protocol::brother_ql2::{QL_2150NWB, QL_4150NWB, Ql2MediaChipV1, parse_status_slice};

fn ql2_input(model: &str) -> PrinterInput {
    PrinterInput {
        name: model.into(),
        manufacturer: "Brother".into(),
        model: model.into(),
        location: String::new(),
        adapter: "brother_ql2".into(),
        endpoint: "tcp://192.0.2.10:9100".into(),
        web_url: None,
        media_width_mm: Some(62),
        enabled: true,
    }
}

fn ql2_frame(model: &brother_ql2::Ql2Model, mt: u8, w: u8, l: u8, tc: bool) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, model.series_code, model.model_code, 0x30]);
    f[10] = w;
    f[11] = mt;
    f[15] = 0x01;
    f[16] = 0x55; // (255 - 85) * 0.5 = 85.0%
    f[17] = l;
    f[25] = if tc { 0x81 } else { 0x01 };
    f
}

#[test]
fn brother_ql2_observation_records_chip_remaining_two_color_and_mismatch() {
    let p = ql2_input("QL-2150NWB");
    let status = parse_status_slice(&ql2_frame(&QL_2150NWB, 0x4A, 62, 0, true)).unwrap();
    let chip = Ql2MediaChipV1 {
        paper_size_id: 259,
        product_name_mm: "62mm Red/Black".into(),
        product_name_inch: "2.4 in".into(),
        tape_width_cent_inch: 244,
        tape_length_cent_inch: 0,
        media_total_length_mm: 15_240,
        media_constraints: 0,
        media_shape_type: 1,
        effective_print_width_cent_mm: 5_900,
        head_dot_count: 720,
        media_color_type: 1,
        text_color_1_rgb: [0x11, 0x11, 0x11],
        text_color_2_rgb: [0xCC, 0x00, 0x00],
        background_color_rgb: [0xFF, 0xFF, 0xFF],
        header_paper_begin_cent_mm: 0,
        header_printable_begin_cent_mm: 100,
        header_guarantee_begin_cent_mm: 100,
        header_guarantee_end_cent_mm: 6_100,
        header_printable_end_cent_mm: 6_100,
        header_paper_end_cent_mm: 6_200,
        header_paper_begin_dot: 0,
        header_printable_begin_dot: 12,
        header_guarantee_begin_dot: 12,
        header_guarantee_end_dot: 709,
        header_printable_end_dot: 709,
        header_paper_end_dot: 720,
        feeder_paper_begin_cent_mm: 0,
        feeder_printable_begin_cent_mm: 300,
        feeder_guarantee_begin_cent_mm: 300,
        feeder_guarantee_end_cent_mm: 0,
        feeder_printable_end_cent_mm: 0,
        feeder_paper_end_cent_mm: 0,
        approximate_label_gap_cent_mm: 0,
        feeder_paper_begin_dot: 0,
        feeder_printable_begin_dot: 35,
        feeder_guarantee_begin_dot: 35,
        feeder_guarantee_end_dot: 0,
        feeder_printable_end_dot: 0,
        feeder_paper_end_dot: 0,
        manufacturer_id: 1,
        tape_width_mm: 62,
        tape_length_mm: 0,
    }
    .summarize(Some(&QL_2150NWB));
    let (cls, cap) = brother_ql2_observation(&p, status, Some(chip)).unwrap();
    assert_eq!(cls, "ready");
    assert_eq!(cap["source"], "brother_ql2_status");
    assert_eq!(cap["supports_mode9"], true);
    assert_eq!(cap["remaining_percent"], 85.0);
    assert_eq!(cap["native_print_allowed"], true);
    assert_eq!(cap["loaded_media"]["matched_code"], "62");
    assert_eq!(cap["loaded_media"]["two_color_detected"], true);
    assert_eq!(cap["loaded_media"]["two_color_capable"], true);
    assert_eq!(cap["loaded_media"]["total_length_mm"], 15_240);
    assert_eq!(cap["loaded_media"]["text2_rgb"], "#cc0000");
    assert_eq!(cap["media_chip"]["product_name_mm"], "62mm Red/Black");

    // Model mismatch blocks native printing.
    let wrong = parse_status_slice(&ql2_frame(&QL_4150NWB, 0x4A, 62, 0, false)).unwrap();
    let (cls, cap) = brother_ql2_observation(&p, wrong, None).unwrap();
    assert_eq!(cls, "stopped");
    assert_eq!(cap["native_print_allowed"], false);
    assert_eq!(cap["device_state"]["issues"][0]["code"], "model_mismatch");

    // Extended error (0x1D = cover open) marks device stopped.
    let mut err_raw = ql2_frame(&QL_2150NWB, 0x4A, 62, 0, false);
    err_raw[7] = 0x1D;
    let err_status = parse_status_slice(&err_raw).unwrap();
    let (cls, cap) = brother_ql2_observation(&p, err_status, None).unwrap();
    assert_eq!(cls, "stopped");
    assert_eq!(cap["native_print_allowed"], false);
}
