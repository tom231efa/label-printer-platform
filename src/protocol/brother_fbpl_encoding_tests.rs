//! Byte-for-byte FBPL encoder tests grounded in FBPL Command Reference (Version 14).

use super::{encoding::*, models::*, options::*};
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgba, RgbaImage};
use std::io::Cursor;

fn gray_png(width: u32, height: u32, is_black: impl Fn(u32, u32) -> bool) -> Vec<u8> {
    let img = GrayImage::from_fn(width, height, |x, y| {
        Luma([if is_black(x, y) { 0 } else { 255 }])
    });
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}

fn rgba_png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let img = RgbaImage::from_fn(width, height, |x, y| Rgba(pixel(x, y)));
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}

/// Official 16x16 top-left arrow from FBPL Command Reference v14 Section 6.4 (`BITMAP`, p. 52).
/// In FBPL wire polarity: `0` = black printed dot, `1` = white unprinted dot.
/// Note: Row 14 in the binary table on p. 52 is `00011111 11110111` (`1F F7`).
const OFFICIAL_ARROW_FBPL_BYTES: [u8; 32] = [
    0x00, 0x00, // row 1
    0x00, 0x00, // row 2
    0x00, 0x00, // row 3
    0x07, 0xFF, // row 4
    0x03, 0xFF, // row 5
    0x11, 0xFF, // row 6
    0x18, 0xFF, // row 7
    0x1C, 0x7F, // row 8
    0x1E, 0x3F, // row 9
    0x1F, 0x1F, // row 10
    0x1F, 0x8F, // row 11
    0x1F, 0xC7, // row 12
    0x1F, 0xE3, // row 13
    0x1F, 0xF7, // row 14
    0x1F, 0xFF, // row 15
    0x1F, 0xFF, // row 16
];

#[test]
fn bitmap_polarity_matches_official_fbpl_v14_p52_arrow_byte_for_byte() {
    // Conventional monochrome representation where `1` = black dot, `0` = white.
    let black_is_one: Vec<u8> = OFFICIAL_ARROW_FBPL_BYTES.iter().map(|b| !b).collect();
    let png = gray_png(16, 16, |x, y| {
        let byte = black_is_one[y as usize * 2 + (x / 8) as usize];
        byte & (0x80 >> (x % 8)) != 0
    });
    let rgba = rgba_png(16, 16, |x, y| {
        let byte = black_is_one[y as usize * 2 + (x / 8) as usize];
        if byte & (0x80 >> (x % 8)) != 0 {
            [0, 0, 0, 255]
        } else {
            [0, 0, 0, 0] // Transparent composited on white -> white (bit 1).
        }
    });

    let mut opts = FbplOptions::new(
        FbplLabelSize::inches_hundredths(400, 200),
        FbplMediaMode::Continuous,
    );
    opts.bitmap_origin = (200, 200);

    let encoded_png = encode_job("TD-4420TN", &[&png], &opts).unwrap();
    let encoded_rgba = encode_job("TD-4420TN", &[&rgba], &opts).unwrap();
    let encoded_raw = encode_raw_bitmap_job(
        "TD-4420TN",
        &[FbplRawBitmap {
            width_px: 16,
            height_px: 16,
            black_is_one: &black_is_one,
        }],
        &opts,
    )
    .unwrap();
    assert_eq!(encoded_png.bytes, encoded_rgba.bytes);
    assert_eq!(encoded_png.bytes, encoded_raw.bytes);

    let expected_header = concat!(
        "SIZE 4,2\r\n",
        "GAP 0,0\r\n",
        "SET RIBBON OFF\r\n",
        "SPEED 4\r\n",
        "DENSITY 8\r\n",
        "DIRECTION 0,0\r\n",
        "REFERENCE 0,0\r\n",
        "SET CUTTER OFF\r\n",
        "SET PEEL OFF\r\n",
        "SET TEAR ON\r\n",
    );
    let mut expected = Vec::new();
    expected.extend_from_slice(expected_header.as_bytes());
    expected.extend_from_slice(b"CLS\r\nBITMAP 200,200,2,16,0,");
    expected.extend_from_slice(&OFFICIAL_ARROW_FBPL_BYTES);
    expected.extend_from_slice(b"\r\nPRINT 1,1\r\n");
    assert_eq!(encoded_png.bytes, expected);
    assert_eq!(encoded_png.header_bytes, expected_header.len());

    let planned = plan_job("TD-4420TN", &[(16, 16, png.len())], &[0], &opts).unwrap();
    assert_eq!(planned.encoded_bytes, encoded_png.encoded_bytes);
    assert_eq!(planned.header_bytes, encoded_png.header_bytes);
    assert_eq!(planned.total_labels, 1);
    assert_eq!(planned.print_commands, 1);
}

#[test]
fn non_byte_aligned_bitmap_pads_trailing_bits_with_white_ones() {
    // 10px wide, 2px tall: all pixels black -> byte 0 = 0x00, byte 1 = 0b0011_1111 = 0x3F.
    let packed = pack_bitmap_inverted(10, 2, |_, _| true).unwrap();
    assert_eq!(packed, vec![0x00, 0x3F, 0x00, 0x3F]);

    // Same check through `invert_1bpp_to_fbpl`, even if caller left dirty bits in trailing pad.
    let raw = FbplRawBitmap {
        width_px: 10,
        height_px: 1,
        black_is_one: &[0xFF, 0xFF],
    };
    assert_eq!(invert_1bpp_to_fbpl(&raw).unwrap(), vec![0x00, 0x3F]);
}

#[test]
fn gap_black_mark_and_continuous_media_modes_format_with_required_mm_space() {
    let png = gray_png(8, 8, |x, y| x == y);

    // Die-cut gap (FBPL v14 p. 7 example: 7.62 mm, 2.54 mm).
    let gap_opts = FbplOptions::new(
        FbplLabelSize::mm(50, 25),
        FbplMediaMode::Gap {
            gap: FbplLength::MmHundredths(762),
            offset: FbplLength::MmHundredths(254),
        },
    );
    let gap_job = encode_job("TD-4420TN", &[&png], &gap_opts).unwrap();
    let gap_head = std::str::from_utf8(&gap_job.bytes[..gap_job.header_bytes]).unwrap();
    assert!(gap_head.starts_with("SIZE 50 mm,25 mm\r\nGAP 7.62 mm,2.54 mm\r\n"));

    // Black mark (FBPL v14 p. 11 example: 5.08 mm, 12.7 mm) within RJ-2055WB 48 mm ceiling.
    let bline_opts = FbplOptions::new(
        FbplLabelSize::mm(48, 30),
        FbplMediaMode::BlackMark {
            height: FbplLength::MmHundredths(508),
            offset: FbplLength::MmHundredths(1270),
        },
    );
    let bline_job = encode_job("RJ-2055WB", &[&png], &bline_opts).unwrap();
    let bline_head = std::str::from_utf8(&bline_job.bytes[..bline_job.header_bytes]).unwrap();
    assert!(bline_head.starts_with("SIZE 48 mm,30 mm\r\nBLINE 5.08 mm,12.7 mm\r\n"));
    // RJ-2055WB does not support SET RIBBON, SET CUTTER, or SET PEEL: must never emit them.
    assert!(!bline_head.contains("SET RIBBON"));
    assert!(!bline_head.contains("SET CUTTER"));
    assert!(!bline_head.contains("SET PEEL"));
    assert!(bline_head.contains("SET TEAR ON\r\n"));
}

#[test]
fn different_resolutions_203_300_600_dpi_validate_and_encode() {
    // 203 dpi (TD-4420TN): 100 mm = 800 dots.
    let p203 = gray_png(800, 16, |x, _| x % 2 == 0);
    let o203 = FbplOptions::new(FbplLabelSize::mm(100, 20), FbplMediaMode::Continuous);
    let j203 = encode_job("TD-4420TN", &[&p203], &o203).unwrap();
    let pl203 = plan_job("TD-4420TN", &[(800, 16, p203.len())], &[0], &o203).unwrap();
    assert_eq!(j203.encoded_bytes, pl203.encoded_bytes);

    // 300 dpi (TD-4520TN): 100 mm = 1200 dots.
    let p300 = gray_png(1200, 12, |_, y| y == 0);
    let o300 = FbplOptions::new(FbplLabelSize::mm(100, 20), FbplMediaMode::Continuous);
    let j300 = encode_job("TD-4520TN", &[&p300], &o300).unwrap();
    let pl300 = plan_job("TD-4520TN", &[(1200, 12, p300.len())], &[0], &o300).unwrap();
    assert_eq!(j300.encoded_bytes, pl300.encoded_bytes);

    // 600 dpi (TJ-4620TN): 100 mm = 2400 dots (within confirmed 101.6 mm ceiling).
    let p600 = gray_png(2400, 4, |x, _| x < 24);
    let mut o600 = FbplOptions::new(FbplLabelSize::mm(100, 10), FbplMediaMode::Continuous);
    o600.speed = Some(FbplSpeed::Ips6);
    o600.thermal_mode = FbplThermalMode::ThermalTransfer;
    let j600 = encode_job("TJ-4620TN", &[&p600], &o600).unwrap();
    let pl600 = plan_job("TJ-4620TN", &[(2400, 4, p600.len())], &[0], &o600).unwrap();
    assert_eq!(j600.encoded_bytes, pl600.encoded_bytes);
    let head600 = std::str::from_utf8(&j600.bytes[..j600.header_bytes]).unwrap();
    assert!(head600.contains("SET RIBBON ON\r\n"));
    assert!(head600.contains("SPEED 6\r\n"));
}

#[test]
fn multi_page_copies_cutter_partial_cutter_peeler_and_backfeed_behave_per_spec() {
    let page_a = gray_png(8, 4, |_, y| y == 0);
    let page_b = gray_png(8, 4, |_, y| y == 3);

    // 1) Single page x 6 copies with SET CUTTER 2 + SET BACK OFF.
    let mut cut2 = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    cut2.copies = 6;
    cut2.direction = FbplDirection::Rotated180;
    cut2.mirror = true;
    cut2.density = 12;
    cut2.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::EveryN(2),
        backfeed_after_cut: Some(false),
    };
    let j_cut2 = encode_job("TD-4650TNWB", &[&page_a], &cut2).unwrap();
    let h_cut2 = std::str::from_utf8(&j_cut2.bytes[..j_cut2.header_bytes]).unwrap();
    assert!(h_cut2.contains("DIRECTION 1,1\r\n"));
    assert!(h_cut2.contains("DENSITY 12\r\n"));
    assert!(h_cut2.contains("SET PEEL OFF\r\nSET TEAR OFF\r\nSET CUTTER 2\r\nSET BACK OFF\r\n"));
    assert!(j_cut2.bytes.ends_with(b"\r\nPRINT 1,6\r\n"));
    assert_eq!(j_cut2.print_commands, 1);
    assert_eq!(j_cut2.total_labels, 6);
    assert_eq!(
        j_cut2.cut_after,
        vec![false, true, false, true, false, true]
    );
    assert!(j_cut2.warnings.is_empty());

    // 2) Single page x 5 copies with SET CUTTER 2 produces trailing-remainder warning.
    cut2.copies = 5;
    let j_cut2_odd = encode_job("TD-4650TNWB", &[&page_a], &cut2).unwrap();
    assert_eq!(j_cut2_odd.cut_after, vec![false, true, false, true, false]);
    assert_eq!(j_cut2_odd.warnings.len(), 1);

    // 3) Single page x 4 copies with SET CUTTER BATCH.
    let mut batch = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    batch.copies = 4;
    batch.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::AfterBatch,
        backfeed_after_cut: None,
    };
    let j_batch = encode_job("TJ-4020TN", &[&page_a], &batch).unwrap();
    assert!(
        std::str::from_utf8(&j_batch.bytes[..j_batch.header_bytes])
            .unwrap()
            .contains("SET CUTTER BATCH\r\n")
    );
    assert_eq!(j_batch.cut_after, vec![false, false, false, true]);

    // 4) Partial cutter on TD-4T.
    let mut partial = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    partial.copies = 2;
    partial.post_print = FbplPostPrint::PartialCutter {
        schedule: FbplCutSchedule::EachLabel,
    };
    let j_partial = encode_job("TD-4420TN", &[&page_a], &partial).unwrap();
    assert!(
        std::str::from_utf8(&j_partial.bytes[..j_partial.header_bytes])
            .unwrap()
            .contains("SET PARTIAL_CUTTER 1\r\n")
    );
    assert_eq!(j_partial.partial_cut_after, vec![true, true]);
    assert_eq!(j_partial.cut_after, vec![false, false]);

    // 5) Peeler mode on TD-4T / TJ explicitly disables cutter and tear.
    let mut peel = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    peel.post_print = FbplPostPrint::Peel;
    let j_peel = encode_job("TJ-4120TN", &[&page_a], &peel).unwrap();
    assert!(
        std::str::from_utf8(&j_peel.bytes[..j_peel.header_bytes])
            .unwrap()
            .contains("SET CUTTER OFF\r\nSET TEAR OFF\r\nSET PEEL ON\r\n")
    );

    // 6) Multi-page uncollated (2 pages x 3 copies -> 2 PRINT 1,3 blocks) vs collated (6 PRINT 1,1 blocks).
    let mut multi = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    multi.copies = 3;
    multi.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::EachLabel,
        backfeed_after_cut: None,
    };
    let j_uncollated = encode_job("TD-4420TN", &[&page_a, &page_b], &multi).unwrap();
    let pl_uncollated = plan_job(
        "TD-4420TN",
        &[(8, 4, page_a.len()), (8, 4, page_b.len())],
        &[0, 1],
        &multi,
    )
    .unwrap();
    assert_eq!(j_uncollated.print_commands, 2);
    assert_eq!(j_uncollated.total_labels, 6);
    assert_eq!(j_uncollated.encoded_bytes, pl_uncollated.encoded_bytes);
    assert_eq!(j_uncollated.cut_after, vec![true; 6]);

    multi.collate = true;
    let j_collated = encode_job("TD-4420TN", &[&page_a, &page_b], &multi).unwrap();
    let pl_collated = plan_job(
        "TD-4420TN",
        &[(8, 4, page_a.len()), (8, 4, page_b.len())],
        &[0, 1],
        &multi,
    )
    .unwrap();
    assert_eq!(j_collated.print_commands, 6);
    assert_eq!(j_collated.total_labels, 6);
    assert_eq!(j_collated.encoded_bytes, pl_collated.encoded_bytes);

    // 7) Mobile print quality on RJ-2035B.
    let mut rj_opts = FbplOptions::new(FbplLabelSize::mm(48, 30), FbplMediaMode::Continuous);
    rj_opts.print_quality = Some(FbplPrintQuality::Optimum);
    rj_opts.post_print = FbplPostPrint::TearOff;
    let j_rj = encode_job("RJ-2035B", &[&page_a], &rj_opts).unwrap();
    let h_rj = std::str::from_utf8(&j_rj.bytes[..j_rj.header_bytes]).unwrap();
    assert!(h_rj.contains("SET PRINTQUALITY OPTIMUM\r\n"));
    assert!(h_rj.contains("SET TEAR OFF\r\n"));
}

#[test]
fn unsupported_or_unconfirmed_combinations_are_explicitly_rejected() {
    let png = gray_png(8, 8, |x, y| x == y);

    // 1) Width above confirmed ceiling on models whose exact max physical width is unconfirmed.
    let wide_tj4620 = FbplOptions::new(
        FbplLabelSize::mm_hundredths(10560, 2000),
        FbplMediaMode::Continuous,
    );
    assert_eq!(
        encode_job("TJ-4620TN", &[&png], &wide_tj4620)
            .unwrap_err()
            .to_string(),
        "超已确认打印宽度"
    );
    let wide_rj3035 = FbplOptions::new(FbplLabelSize::mm(72, 30), FbplMediaMode::Continuous);
    assert_eq!(
        encode_job("RJ-3035B", &[&png], &wide_rj3035)
            .unwrap_err()
            .to_string(),
        "超已确认打印宽度"
    );

    // 2) Die-cut gap rejected on standard RJ-x035B/x055WB (Spec Sheet v02 p. 4: no gap sensor).
    let gap_rj = FbplOptions::new(
        FbplLabelSize::mm(48, 30),
        FbplMediaMode::Gap {
            gap: FbplLength::mm(3),
            offset: FbplLength::mm(0),
        },
    );
    assert_eq!(
        encode_job("RJ-2055WB", &[&png], &gap_rj)
            .unwrap_err()
            .to_string(),
        "该机型无间隙传感器"
    );

    // 3) Cutter and peeler rejected on RJ models.
    let mut rj_cut = FbplOptions::new(FbplLabelSize::mm(48, 30), FbplMediaMode::Continuous);
    rj_cut.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::EachLabel,
        backfeed_after_cut: None,
    };
    assert_eq!(
        encode_job("RJ-2035B", &[&png], &rj_cut)
            .unwrap_err()
            .to_string(),
        "该机型不支持切刀"
    );
    rj_cut.post_print = FbplPostPrint::Peel;
    assert_eq!(
        encode_job("RJ-2035B", &[&png], &rj_cut)
            .unwrap_err()
            .to_string(),
        "该机型不支持剥离"
    );

    // 4) Partial cutter rejected on TJ models (TD-4T only per Appendix A p. 297).
    let mut tj_partial = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    tj_partial.post_print = FbplPostPrint::PartialCutter {
        schedule: FbplCutSchedule::EachLabel,
    };
    assert_eq!(
        encode_job("TJ-4020TN", &[&png], &tj_partial)
            .unwrap_err()
            .to_string(),
        "该机型不支持半切"
    );

    // 5) Thermal transfer rejected on direct-thermal-only models (TJ-4005DN, RJ-x035B/x055WB).
    let mut tt = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    tt.thermal_mode = FbplThermalMode::ThermalTransfer;
    assert_eq!(
        encode_job("TJ-4005DN", &[&png], &tt)
            .unwrap_err()
            .to_string(),
        "该机型不支持热转印"
    );

    // 6) RFID tags cannot use cutter or peeler; non-RFID models reject rfid_media.
    let mut rfid_cut = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    rfid_cut.rfid_media = true;
    rfid_cut.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::EachLabel,
        backfeed_after_cut: None,
    };
    assert_eq!(
        encode_job("TD-4650TNWBR", &[&png], &rfid_cut)
            .unwrap_err()
            .to_string(),
        "RFID 标签禁用切刀"
    );
    rfid_cut.post_print = FbplPostPrint::Peel;
    assert_eq!(
        encode_job("TJ-4021TNR", &[&png], &rfid_cut)
            .unwrap_err()
            .to_string(),
        "RFID 标签禁用剥离"
    );
    rfid_cut.post_print = FbplPostPrint::TearOn;
    assert_eq!(
        encode_job("TD-4650TNWB", &[&png], &rfid_cut)
            .unwrap_err()
            .to_string(),
        "该机型不支持RFID"
    );

    // 7) Multi-page with EveryN(>=2) or AfterBatch is rejected (unsupported across multiple PRINTs).
    let mut mp_every = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    mp_every.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::EveryN(2),
        backfeed_after_cut: None,
    };
    assert_eq!(
        encode_job("TD-4420TN", &[&png, &png], &mp_every)
            .unwrap_err()
            .to_string(),
        "多张不支持间隔切割"
    );
    mp_every.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::AfterBatch,
        backfeed_after_cut: None,
    };
    assert_eq!(
        encode_job("TD-4420TN", &[&png, &png], &mp_every)
            .unwrap_err()
            .to_string(),
        "多张不支持任务末切刀"
    );

    // 8) Speed, density, print quality, and EveryN(0) bounds.
    let mut bad = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    bad.speed = Some(FbplSpeed::Ips1);
    assert_eq!(
        encode_job("TD-4420TN", &[&png], &bad)
            .unwrap_err()
            .to_string(),
        "该机型不支持此打印速度"
    );
    bad.speed = None;
    bad.density = 16;
    assert_eq!(
        encode_job("TD-4420TN", &[&png], &bad)
            .unwrap_err()
            .to_string(),
        "打印浓度须在0到15内"
    );
    bad.density = 8;
    bad.print_quality = Some(FbplPrintQuality::Draft);
    assert_eq!(
        encode_job("TD-4420TN", &[&png], &bad)
            .unwrap_err()
            .to_string(),
        "该机型不支持打印品质设置"
    );
    bad.print_quality = None;
    bad.post_print = FbplPostPrint::FullCutter {
        schedule: FbplCutSchedule::EveryN(0),
        backfeed_after_cut: None,
    };
    assert_eq!(
        encode_job("TD-4420TN", &[&png], &bad)
            .unwrap_err()
            .to_string(),
        "间隔切割张数无效"
    );

    // 9) Gap > 25.4 mm, offset > label length, non-PNG input, and oversized bitmap.
    let big_gap = FbplOptions::new(
        FbplLabelSize::mm(50, 25),
        FbplMediaMode::Gap {
            gap: FbplLength::mm(30),
            offset: FbplLength::mm(0),
        },
    );
    assert_eq!(
        encode_job("TD-4420TN", &[&png], &big_gap)
            .unwrap_err()
            .to_string(),
        "间隙尺寸超出范围"
    );
    let big_off = FbplOptions::new(
        FbplLabelSize::mm(50, 25),
        FbplMediaMode::BlackMark {
            height: FbplLength::mm(3),
            offset: FbplLength::mm(30),
        },
    );
    assert_eq!(
        encode_job("TD-4420TN", &[&png], &big_off)
            .unwrap_err()
            .to_string(),
        "偏移超出标签长度"
    );
    let ok_opts = FbplOptions::new(FbplLabelSize::mm(50, 25), FbplMediaMode::Continuous);
    assert!(encode_job("TD-4420TN", &[b"not-a-png"], &ok_opts).is_err());
    assert_eq!(
        plan_job("TD-4420TN", &[(401, 10, 100)], &[0], &ok_opts)
            .unwrap_err()
            .to_string(),
        "图像尺寸超出标签范围"
    );
}
