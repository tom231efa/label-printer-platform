//! Byte-level wire verification across every Epson LabelWorks protocol sub-family, plus proof
//! that the existing Level 3 and Level 4 encoders produce byte-identical output.
//!
//! Every expected byte sequence below is derived directly from the documented ESC/LW framing and
//! LW-Print SDK command specifications:
//! - Frame envelope: `1B 7B <len = 3 + payload_len> <opcode> <payload...> <sum8(opcode + payload)> 7D`.
//! - Job prefix (16 bytes): `1B 7B 03 40 40 7D` (`@`) + `1B 7B 07 7B 00 00 53 54 22 7D` (`{`).
//! - Cut `C`: `EachLabel`=`[1,1,1,1]`, `EachLabel+HalfCut`=`[2,2,1,1]`,
//!   `AfterJob`=`[1,0,1,1]`, `AfterJob+HalfCut`=`[2,0,1,1]`, `None`=`[0,0,0,0]`.
//! - Density `D`: `[density + 5]`, default 0 -> wire `0x05`.
//! - Job start `G`: `1B 7B 03 47 47 7D`.
//! - Page end: `0x0C` (FF). Group end: `1B 7B 03 40 40 7D` (`@`).
//! - Raster column: `1B 2E 00 <v> <h> 01 <height_u16_le> <ceil(height/8) bytes>`, MSB-first with
//!   pin 0 mapped to the bottom row `y = height - 1`.
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::protocol::epson::{
    self,
    options::{CutMode, EpsonOptions, Speed},
};
use std::io::Cursor;

const JOB_PREFIX: &[u8] = b"\x1b{\x03@@}\x1b{\x07{\x00\x00ST\x22}";
const PRINT_END: &[u8] = b"\x1b{\x03@@}";

fn png(width: u32, height: u32, marks: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    for &(x, y, pixel) in marks {
        image.put_pixel(x, y, Rgba(pixel));
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

/// Independent protocol frame builder for test expectations (derived solely from the ESC/LW spec).
fn spec_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 6);
    out.extend_from_slice(&[0x1b, 0x7b, (payload.len() + 3) as u8, opcode]);
    out.extend_from_slice(payload);
    let checksum = payload
        .iter()
        .fold(opcode, |sum, byte| sum.wrapping_add(*byte));
    out.push(checksum);
    out.push(0x7d);
    out
}

fn spec_raster_col(v: u8, h: u8, height: u16, column_bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + column_bytes.len());
    out.extend_from_slice(&[0x1b, 0x2e, 0x00, v, h, 0x01]);
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(column_bytes);
    out
}

/// Proof that existing Level 4 (LW-Z5000, LW-Z5010) and Level 3 (LW-1000P, OK1000P, LW-PX800)
/// encoders remain byte-for-byte identical to the baseline protocol specification.
#[test]
fn existing_level_4_and_level_3_encoders_produce_byte_identical_output() {
    // --- Level 4: LW-Z5000 & LW-Z5010, 4 mm tape (36 dots -> 5 bytes/col), width=2 ---
    // Column 0: black pixel at bottom edge y=35 -> pin 0 -> byte[0]=0x80.
    // Column 1: black pixel at top edge y=0 -> pin 35 -> byte[4]=0x10.
    // Leading blank columns = 0 -> T = 0.
    let z_img = png(2, 36, &[(0, 35, [0, 0, 0, 255]), (1, 0, [0, 0, 0, 255])]);
    let mut expected_l4 = Vec::new();
    expected_l4.extend_from_slice(JOB_PREFIX);
    expected_l4.extend_from_slice(&spec_frame(b'C', &[1, 1, 1, 1]));
    expected_l4.extend_from_slice(&spec_frame(b'Y', &[0]));
    expected_l4.extend_from_slice(&spec_frame(b'v', &[0]));
    expected_l4.extend_from_slice(&spec_frame(b'D', &[5]));
    expected_l4.extend_from_slice(&spec_frame(b'G', &[]));
    expected_l4.extend_from_slice(&spec_frame(b'L', &2u32.to_le_bytes()));
    expected_l4.extend_from_slice(&spec_frame(b'T', &0u16.to_le_bytes()));
    expected_l4.extend_from_slice(&spec_frame(b'H', &[5]));
    expected_l4.extend_from_slice(&spec_frame(b's', &[0]));
    expected_l4.extend_from_slice(&spec_frame(b'X', &[0]));
    expected_l4.extend_from_slice(&spec_frame(b'o', &[0, 0]));
    expected_l4.extend_from_slice(&spec_raster_col(0, 0, 36, &[0x80, 0, 0, 0, 0]));
    expected_l4.extend_from_slice(&spec_raster_col(0, 0, 36, &[0, 0, 0, 0, 0x10]));
    expected_l4.push(0x0c);
    expected_l4.extend_from_slice(PRINT_END);

    for model in ["LW-Z5000", "LW-Z5010"] {
        let encoded =
            epson::encode_pages(model, &[&z_img], 4, 1, &EpsonOptions::default()).unwrap();
        assert_eq!(encoded.groups.len(), 1);
        assert_eq!(encoded.groups[0].data, expected_l4, "{model}");
    }

    // --- Level 3: LW-1000P, OK1000P, LW-PX800, 6 mm tape (72 dots -> 9 bytes/col), width=2 ---
    // Column 0 blank, column 1 has bottom dot y=71 -> T = 1.
    let l3_img = png(2, 72, &[(1, 71, [0, 0, 0, 255])]);
    let l3_opts = EpsonOptions {
        speed: Speed::Low,
        density: 2,
        cut_mode: CutMode::AfterJob,
        half_cut: true,
        ..EpsonOptions::default()
    };
    let mut expected_l3 = Vec::new();
    expected_l3.extend_from_slice(JOB_PREFIX);
    expected_l3.extend_from_slice(&spec_frame(b'C', &[2, 0, 1, 1]));
    expected_l3.extend_from_slice(&spec_frame(b'D', &[7]));
    expected_l3.extend_from_slice(&spec_frame(b'G', &[]));
    expected_l3.extend_from_slice(&spec_frame(b'L', &2u32.to_le_bytes()));
    expected_l3.extend_from_slice(&spec_frame(b'T', &1u16.to_le_bytes()));
    expected_l3.extend_from_slice(&spec_frame(b'H', &[5]));
    expected_l3.extend_from_slice(&spec_frame(b's', &[1]));
    expected_l3.extend_from_slice(&spec_raster_col(0, 0, 72, &[0; 9]));
    expected_l3.extend_from_slice(&spec_raster_col(0, 0, 72, &[0x80, 0, 0, 0, 0, 0, 0, 0, 0]));
    expected_l3.push(0x0c);
    expected_l3.extend_from_slice(PRINT_END);

    for model in ["LW-1000P", "OK1000P", "LW-PX800"] {
        let encoded = epson::encode_pages(model, &[&l3_img], 6, 1, &l3_opts).unwrap();
        assert_eq!(encoded.groups[0].data, expected_l3, "{model}");
    }

    // Special medium on Level 4 (12 mm Ribbon, TR=146): requires CutMode::None, encodes cleanly.
    let ribbon_img = png(1, 120, &[(0, 119, [0, 0, 0, 255])]);
    let mut status78 = [0u8; 78];
    status78[0] = 78;
    status78[3] = 3; // 12 mm
    status78[4] = 146; // Ribbon
    let ribbon_status = epson::parse_status_20_78("LW-Z5000", &status78).unwrap();
    let ribbon_opts = ribbon_status.recommended_options().unwrap();
    assert_eq!(ribbon_opts.cut_mode, CutMode::None);
    ribbon_status
        .validate_ready_with_options(12, &ribbon_opts)
        .unwrap();
    let ribbon_wire = epson::encode_pages("LW-Z5000", &[&ribbon_img], 12, 1, &ribbon_opts).unwrap();
    assert_eq!(
        &ribbon_wire.groups[0].data[16..26],
        &spec_frame(b'C', &[0, 0, 0, 0])
    );
}

/// Dedicated `esclw_20b_z900` sub-family (`LW-Z900`, `LW-PX900`): USB-only 360 dpi models absent
/// from the mobile SDK. Matches the official desktop driver wire sequence: job-level `C`, `D`,
/// neutral alignment `l([5, 5])`, job-level speed `s([0])`, `G`; page-level `L`, `T` only (no
/// `H(5)`, no page-level `s`); and 360 dpi `(0x0A, 0x0A)` raster resolution bytes.
#[test]
fn z900_subfamily_matches_official_desktop_driver_wire_bytes() {
    let img = png(2, 44, &[(0, 43, [0, 0, 0, 255])]);
    let mut expected = Vec::new();
    expected.extend_from_slice(JOB_PREFIX);
    expected.extend_from_slice(&spec_frame(b'C', &[2, 2, 1, 1]));
    expected.extend_from_slice(&spec_frame(b'D', &[5]));
    expected.extend_from_slice(&spec_frame(b'l', &[5, 5]));
    expected.extend_from_slice(&spec_frame(b's', &[0]));
    expected.extend_from_slice(&spec_frame(b'G', &[]));
    expected.extend_from_slice(&spec_frame(b'L', &2u32.to_le_bytes()));
    expected.extend_from_slice(&spec_frame(b'T', &0u16.to_le_bytes()));
    expected.extend_from_slice(&spec_raster_col(0x0a, 0x0a, 44, &[0x80, 0, 0, 0, 0, 0]));
    expected.extend_from_slice(&spec_raster_col(0x0a, 0x0a, 44, &[0; 6]));
    expected.push(0x0c);
    expected.extend_from_slice(PRINT_END);

    let opts = EpsonOptions {
        half_cut: true,
        ..EpsonOptions::default()
    };
    for model in ["LW-Z900", "LW-PX900"] {
        let encoded = epson::encode_pages(model, &[&img], 4, 1, &opts).unwrap();
        assert_eq!(encoded.groups[0].data, expected, "{model}");
        assert!(
            !encoded.groups[0]
                .data
                .windows(4)
                .any(|w| w == b"\x1b{\x04H")
        );
        assert!(
            epson::encode_pages(
                model,
                &[&img],
                4,
                1,
                &EpsonOptions {
                    speed: Speed::Low,
                    ..EpsonOptions::default()
                }
            )
            .is_err()
        );
        assert!(
            epson::encode_pages(
                model,
                &[&img],
                4,
                1,
                &EpsonOptions {
                    speed: Speed::Middle,
                    ..EpsonOptions::default()
                }
            )
            .is_err()
        );
    }
}

/// F3 (`esclw_l1_8b`): omits `H` and `s`, emits `L` + `T` only (18B page header), applies per-model
/// `(v, h)` resolution bytes, enforces LW-C410 96-dot 18 mm head, PEARLabel 270 270 dpi, and
/// half-cut gating (allowed on LW-900P/PEARLabel 360/OK900P only).
#[test]
fn f3_l1_8b_exact_bytes_across_single_multi_page_cut_modes_and_special_heads() {
    // 1) LW-C410 (SDK L1, 180 dpi, v=h=0, 18 mm -> 96 dots -> 12 bytes/col).
    let c410_img = png(2, 96, &[(1, 95, [0, 0, 0, 255])]);
    let mut expected_c410 = Vec::new();
    expected_c410.extend_from_slice(JOB_PREFIX);
    expected_c410.extend_from_slice(&spec_frame(b'C', &[1, 1, 1, 1]));
    expected_c410.extend_from_slice(&spec_frame(b'D', &[5]));
    expected_c410.extend_from_slice(&spec_frame(b'G', &[]));
    expected_c410.extend_from_slice(&spec_frame(b'L', &2u32.to_le_bytes()));
    expected_c410.extend_from_slice(&spec_frame(b'T', &1u16.to_le_bytes()));
    expected_c410.extend_from_slice(&spec_raster_col(0, 0, 96, &[0; 12]));
    expected_c410.extend_from_slice(&spec_raster_col(
        0,
        0,
        96,
        &[0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ));
    expected_c410.push(0x0c);
    expected_c410.extend_from_slice(PRINT_END);

    let c410 =
        epson::encode_pages("LW-C410", &[&c410_img], 18, 1, &EpsonOptions::default()).unwrap();
    assert_eq!(c410.groups[0].data, expected_c410);
    assert!(
        epson::encode_pages(
            "LW-C410",
            &[&png(2, 108, &[])],
            18,
            1,
            &EpsonOptions::default()
        )
        .is_err()
    );
    assert!(
        epson::encode_pages(
            "LW-C410",
            &[&c410_img],
            18,
            1,
            &EpsonOptions {
                half_cut: true,
                ..EpsonOptions::default()
            }
        )
        .is_err()
    );

    // 2) PEARLabel 270 (270 dpi, v=h=0x0d = 3600/270, 4 mm -> 33 dots -> 5 bytes/col).
    let p270_img = png(1, 33, &[(0, 32, [0, 0, 0, 255])]);
    let mut expected_p270 = Vec::new();
    expected_p270.extend_from_slice(JOB_PREFIX);
    expected_p270.extend_from_slice(&spec_frame(b'C', &[0, 0, 0, 0]));
    expected_p270.extend_from_slice(&spec_frame(b'D', &[3]));
    expected_p270.extend_from_slice(&spec_frame(b'G', &[]));
    expected_p270.extend_from_slice(&spec_frame(b'L', &1u32.to_le_bytes()));
    expected_p270.extend_from_slice(&spec_frame(b'T', &0u16.to_le_bytes()));
    expected_p270.extend_from_slice(&spec_raster_col(0x0d, 0x0d, 33, &[0x80, 0, 0, 0, 0]));
    expected_p270.push(0x0c);
    expected_p270.extend_from_slice(PRINT_END);

    let p270 = epson::encode_pages(
        "PEARLabel 270",
        &[&p270_img],
        4,
        1,
        &EpsonOptions {
            density: -2,
            cut_mode: CutMode::None,
            ..EpsonOptions::default()
        },
    )
    .unwrap();
    assert_eq!(p270.groups[0].data, expected_p270);

    // 3) LW-900P & PEARLabel 360 (360 dpi, v=h=0x0a, half-cut supported, multi-page cut modes).
    let p900_a = png(1, 44, &[(0, 43, [0, 0, 0, 255])]);
    let p900_b = png(2, 44, &[(1, 43, [0, 0, 0, 255])]);
    for (cut_mode, half_cut, expected_c, expected_groups, expected_cuts) in [
        (
            CutMode::EachLabel,
            false,
            [1, 1, 1, 1],
            1usize,
            vec![true, true, true],
        ),
        (
            CutMode::EachLabel,
            true,
            [2, 2, 1, 1],
            1,
            vec![true, true, true],
        ),
        (
            CutMode::AfterJob,
            false,
            [1, 0, 1, 1],
            1,
            vec![false, false, true],
        ),
        (
            CutMode::AfterJob,
            true,
            [2, 0, 1, 1],
            1,
            vec![false, false, true],
        ),
        (
            CutMode::None,
            false,
            [0, 0, 0, 0],
            1,
            vec![false, false, false],
        ),
        (
            CutMode::EveryN,
            false,
            [1, 0, 1, 1],
            2,
            vec![false, true, true],
        ),
    ] {
        let opts = EpsonOptions {
            cut_mode,
            cut_every_n: (cut_mode == CutMode::EveryN).then_some(2),
            half_cut,
            ..EpsonOptions::default()
        };
        let encoded =
            epson::encode_pages("LW-900P", &[&p900_a, &p900_b, &p900_a], 4, 1, &opts).unwrap();
        assert_eq!(encoded.groups.len(), expected_groups);
        assert_eq!(encoded.cut_after, expected_cuts);
        for g in &encoded.groups {
            assert_eq!(&g.data[16..26], &spec_frame(b'C', &expected_c));
            assert!(
                g.data
                    .windows(8)
                    .any(|w| w == [0x1b, b'.', 0, 0x0a, 0x0a, 1, 44, 0])
            );
            assert!(!g.data.windows(4).any(|w| w == b"\x1b{\x04H"));
            assert!(!g.data.windows(4).any(|w| w == b"\x1b{\x04s"));
        }
        let alias = epson::encode_pages("PEARLabel 360", &[&p900_a, &p900_b, &p900_a], 4, 1, &opts)
            .unwrap();
        assert_eq!(
            alias.groups.iter().map(|g| &g.data).collect::<Vec<_>>(),
            encoded.groups.iter().map(|g| &g.data).collect::<Vec<_>>()
        );
    }

    // 4) LW-700 / 2020LSTB (180 dpi USB-only, v=h=0x14, no half-cut).
    let img180 = png(1, 22, &[(0, 21, [0, 0, 0, 255])]);
    let lw700 = epson::encode_pages("LW-700", &[&img180], 4, 1, &EpsonOptions::default()).unwrap();
    let ksun = epson::encode_pages("2020LSTB", &[&img180], 4, 1, &EpsonOptions::default()).unwrap();
    assert_eq!(lw700.groups[0].data, ksun.groups[0].data);
    assert!(
        lw700.groups[0]
            .data
            .windows(8)
            .any(|w| w == [0x1b, b'.', 0, 0x14, 0x14, 1, 22, 0])
    );
    assert!(
        epson::encode_pages(
            "LW-700",
            &[&img180],
            4,
            1,
            &EpsonOptions {
                half_cut: true,
                ..EpsonOptions::default()
            }
        )
        .is_err()
    );
}

/// F4 (`esclw_20b_nospeed`): `LW-Z700`, `LW-PX700`, `LW-K600`, `LW-PX750` — omits `H` and `s`,
/// uses 180 dpi `v=h=0x14`, supports half-cut across EachLabel / AfterJob, rejects speed overrides.
#[test]
fn f4_usb_20b_nospeed_exact_bytes_and_multi_page_cuts() {
    let p1 = png(1, 22, &[(0, 21, [0, 0, 0, 255])]);
    let p2 = png(2, 22, &[]);

    let mut expected = Vec::new();
    expected.extend_from_slice(JOB_PREFIX);
    expected.extend_from_slice(&spec_frame(b'C', &[2, 0, 1, 1]));
    expected.extend_from_slice(&spec_frame(b'D', &[5]));
    expected.extend_from_slice(&spec_frame(b'G', &[]));
    expected.extend_from_slice(&spec_frame(b'L', &1u32.to_le_bytes()));
    expected.extend_from_slice(&spec_frame(b'T', &0u16.to_le_bytes()));
    expected.extend_from_slice(&spec_raster_col(0x14, 0x14, 22, &[0x80, 0, 0]));
    expected.push(0x0c);
    expected.extend_from_slice(&spec_frame(b'L', &2u32.to_le_bytes()));
    expected.extend_from_slice(&spec_frame(b'T', &2u16.to_le_bytes()));
    expected.extend_from_slice(&spec_raster_col(0x14, 0x14, 22, &[0, 0, 0]));
    expected.extend_from_slice(&spec_raster_col(0x14, 0x14, 22, &[0, 0, 0]));
    expected.push(0x0c);
    expected.extend_from_slice(PRINT_END);

    let opts = EpsonOptions {
        cut_mode: CutMode::AfterJob,
        half_cut: true,
        ..EpsonOptions::default()
    };
    for model in ["LW-Z700", "LW-PX700", "LW-K600", "LW-PX750"] {
        let encoded = epson::encode_pages(model, &[&p1, &p2], 4, 1, &opts).unwrap();
        assert_eq!(encoded.groups.len(), 1);
        assert_eq!(encoded.groups[0].data, expected, "{model}");
        assert_eq!(encoded.cut_after, vec![false, true]);
        assert!(
            epson::encode_pages(
                model,
                &[&p1],
                4,
                1,
                &EpsonOptions {
                    speed: Speed::Low,
                    ..EpsonOptions::default()
                }
            )
            .is_err(),
            "{model} must reject Low speed"
        );
    }
}

/// F5 (`esclw_l5_bt2_ble`): `LW-C610`, `LW-C630`, `LW-Z730`, `LW-C650` — Command Level 5 omits
/// `H`, `s`, `X`, `o`, uses `(0, 0)` raster header, enforces 256-dot 24 mm head on C610/C650,
/// caps LW-C650 at 24 mm, excludes 4 mm on LW-C630, and rejects half-cut.
#[test]
fn f5_l5_bt2_ble_exact_bytes_head_overrides_and_width_bounds() {
    let img256 = png(1, 256, &[(0, 255, [0, 0, 0, 255])]);
    let mut col = [0u8; 32];
    col[0] = 0x80;
    let mut expected = Vec::new();
    expected.extend_from_slice(JOB_PREFIX);
    expected.extend_from_slice(&spec_frame(b'C', &[1, 1, 1, 1]));
    expected.extend_from_slice(&spec_frame(b'D', &[5]));
    expected.extend_from_slice(&spec_frame(b'G', &[]));
    expected.extend_from_slice(&spec_frame(b'L', &1u32.to_le_bytes()));
    expected.extend_from_slice(&spec_frame(b'T', &0u16.to_le_bytes()));
    expected.extend_from_slice(&spec_raster_col(0, 0, 256, &col));
    expected.push(0x0c);
    expected.extend_from_slice(PRINT_END);

    for model in ["LW-C610", "LW-C650"] {
        let encoded =
            epson::encode_pages(model, &[&img256], 24, 1, &EpsonOptions::default()).unwrap();
        assert_eq!(encoded.groups[0].data, expected, "{model}");
        assert!(
            epson::encode_pages(model, &[&png(1, 288, &[])], 24, 1, &EpsonOptions::default())
                .is_err()
        );
        assert!(
            epson::encode_pages(model, &[&png(1, 384, &[])], 36, 1, &EpsonOptions::default())
                .is_err()
        );
        assert!(
            epson::encode_pages(
                model,
                &[&img256],
                24,
                1,
                &EpsonOptions {
                    half_cut: true,
                    ..EpsonOptions::default()
                }
            )
            .is_err()
        );
    }

    let img4 = png(1, 22, &[]);
    assert!(epson::encode_pages("LW-C630", &[&img4], 4, 1, &EpsonOptions::default()).is_err());
    epson::encode_pages("LW-Z730", &[&img4], 4, 1, &EpsonOptions::default()).unwrap();

    let img6 = png(2, 36, &[(0, 35, [0, 0, 0, 255])]);
    let every2 = epson::encode_pages(
        "LW-C630",
        &[&img6, &img6, &img6],
        6,
        1,
        &EpsonOptions {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(2),
            ..EpsonOptions::default()
        },
    )
    .unwrap();
    assert_eq!(every2.groups.len(), 2);
    assert_eq!(every2.cut_after, vec![false, true, true]);
    assert_eq!(
        &every2.groups[0].data[16..26],
        &spec_frame(b'C', &[1, 0, 1, 1])
    );
}

/// F6 (`esclw_l2_pro100_12b`): `Pro100`, `PEARLabel 400iXL` — Command Level 2 emits
/// `L`, `T`, `W(height)`, `O(0x0223 for 24 mm; 0x0189 for 50 mm; 0x0061 for 100 mm)`,
/// `t([TW, TR, IR])` from the live device status, and 300 dpi `(0, 0)` raster with
/// 188 / 496 / 1088 dots.
#[test]
fn f6_l2_pro100_exact_bytes_for_24_50_100_mm_and_multi_page_cuts() {
    for (width_mm, height, tw_code, offset, ir_code) in [
        (24u8, 188u16, 0x22u8, 0x0223u16, 0x03u8),
        (50u8, 496u16, 0x21u8, 0x0189u16, 0x05u8),
        (100u8, 1088u16, 0x23u8, 0x0061u16, 0x07u8),
    ] {
        let img = png(
            1,
            u32::from(height),
            &[(0, u32::from(height - 1), [0, 0, 0, 255])],
        );
        let stride = usize::from(height).div_ceil(8);
        let mut col = vec![0u8; stride];
        col[0] = 0x80;

        let mut expected = Vec::new();
        expected.extend_from_slice(JOB_PREFIX);
        expected.extend_from_slice(&spec_frame(b'C', &[1, 1, 1, 1]));
        expected.extend_from_slice(&spec_frame(b'D', &[5]));
        expected.extend_from_slice(&spec_frame(b'G', &[]));
        expected.extend_from_slice(&spec_frame(b'L', &1u32.to_le_bytes()));
        expected.extend_from_slice(&spec_frame(b'T', &0u16.to_le_bytes()));
        expected.extend_from_slice(&spec_frame(b'W', &height.to_le_bytes()));
        expected.extend_from_slice(&spec_frame(b'O', &offset.to_le_bytes()));
        expected.extend_from_slice(&spec_frame(b't', &[tw_code, 0x00, ir_code]));
        expected.extend_from_slice(&spec_raster_col(0, 0, height, &col));
        expected.push(0x0c);
        expected.extend_from_slice(PRINT_END);

        for model in ["Pro100", "PEARLabel 400iXL"] {
            // Unified entry without status must refuse Pro100 so IR is never silently dropped.
            assert!(
                epson::encode_pages(model, &[&img], width_mm, 1, &EpsonOptions::default()).is_err(),
                "{model} {width_mm}mm must require status"
            );
            let frame = [12, 0, 0, tw_code, 0, 0, 0, 0, 0, ir_code, 0, 0];
            let st = epson::parse_status_12b(model, &frame).unwrap();
            let encoded = epson::encode_pages_with_status(
                model,
                &[&img],
                width_mm,
                1,
                &EpsonOptions::default(),
                &st,
            )
            .unwrap();
            assert_eq!(encoded.groups[0].data, expected, "{model} {width_mm}mm");
        }
    }

    // Status validation on encode_pages_with_status: rejects wrong model, wrong width, missing IR.
    let img100 = png(1, 1088, &[]);
    let st100 =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 0, 0, 0, 0, 0, 0x03, 0, 0]).unwrap();
    let st50 =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x21, 0, 0, 0, 0, 0, 0x03, 0, 0]).unwrap();
    assert!(
        epson::encode_pages_with_status(
            "PEARLabel 400iXL",
            &[&img100],
            100,
            1,
            &EpsonOptions::default(),
            &st100,
        )
        .is_err()
    );
    assert!(
        epson::encode_pages_with_status(
            "Pro100",
            &[&img100],
            100,
            1,
            &EpsonOptions::default(),
            &st50,
        )
        .is_err()
    );
    let mut no_ir = st100.clone();
    no_ir.raw_fields.remove("IR");
    assert!(
        epson::encode_pages_with_status(
            "Pro100",
            &[&img100],
            100,
            1,
            &EpsonOptions::default(),
            &no_ir,
        )
        .is_err()
    );

    // Half-cut and non-24/50/100 mm widths rejected.
    assert!(
        epson::encode_pages_with_status(
            "Pro100",
            &[&img100],
            100,
            1,
            &EpsonOptions {
                half_cut: true,
                ..EpsonOptions::default()
            },
            &st100,
        )
        .is_err()
    );
    assert!(
        epson::encode_pages_with_status(
            "Pro100",
            &[&png(1, 120, &[])],
            12,
            1,
            &EpsonOptions::default(),
            &st100,
        )
        .is_err()
    );
    // 240-dot 24 mm image (wrong legacy height) must be rejected; 188 dots is required.
    let st24 =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x22, 0, 0, 0, 0, 0, 0x03, 0, 0]).unwrap();
    assert!(
        epson::encode_pages_with_status(
            "Pro100",
            &[&png(1, 240, &[])],
            24,
            1,
            &EpsonOptions::default(),
            &st24,
        )
        .is_err()
    );
}

#[test]
fn s04_big_roll_die_cut_self_lam_mask_and_shrink_tube_matrix() {
    let has_slice = |hay: &[u8], sub: &[u8]| hay.windows(sub.len()).any(|w| w == sub);

    // 1) LW-Z5000 big-roll die-cut TR=151 (BTK=100..=105): 592-dot shifted scanlines, l frame, cut rules.
    for (btk, h, l, pin_offset, each_ok) in [
        (100u16, 52u32, 128u32, 440u32, false),
        (101, 126, 128, 341, false),
        (102, 126, 273, 341, true),
        (103, 126, 417, 341, true),
        (104, 288, 59, 164, true),
        (105, 407, 112, 98, true),
    ] {
        let mut frame = [0u8; 78];
        frame[0] = 78;
        frame[3] = 0x57;
        frame[4] = 151;
        frame[20] = 0x10;
        frame[33] = 1;
        frame[59..61].copy_from_slice(&btk.to_be_bytes());
        frame[61] = 2;
        let st = epson::parse_status_20_78("LW-Z5000", &frame).unwrap();
        let rec = st.recommended_options().unwrap();
        let expect_cut = if each_ok {
            CutMode::EachLabel
        } else {
            CutMode::AfterJob
        };
        assert_eq!(rec.cut_mode, expect_cut);
        assert_eq!(st.validate_ready(50).is_ok(), each_ok, "BTK={btk}");
        st.validate_ready_with_options(50, &rec).unwrap();
        let img = png(l, h, &[(0, h - 1, [0, 0, 0, 255])]);
        let opts = EpsonOptions {
            cut_mode: rec.cut_mode,
            die_cut_width_offset: 2,
            die_cut_length_offset: -2,
            ..Default::default()
        };
        let wire = epson::encode_pages_with_status("LW-Z5000", &[&img], 50, 1, &opts, &st).unwrap();
        let plan = epson::options::plan_pages_with_status(
            "LW-Z5000",
            &[(l, h, img.len())],
            &[0],
            50,
            1,
            &opts,
            &st,
        )
        .unwrap();
        assert_eq!(plan.encoded_bytes, wire.encoded_bytes);
        assert!(has_slice(&wire.groups[0].data, &spec_frame(b'l', &[7, 3])));
        let hdr592 = [0x1b, b'.', 0, 0, 0, 1, 0x50, 0x02];
        let pos = wire.groups[0]
            .data
            .windows(8)
            .position(|w| w == hdr592)
            .unwrap();
        let col0 = &wire.groups[0].data[pos + 8..pos + 82];
        assert_ne!(
            col0[(pin_offset / 8) as usize] & (0x80 >> (pin_offset % 8)),
            0
        );
    }
    let mut cont_br = [0u8; 78];
    cont_br[0] = 78;
    cont_br[3] = 0x57;
    cont_br[33] = 1;
    let br_st = epson::parse_status_20_78("LW-Z5000", &cont_br).unwrap();
    assert!(br_st.validate_ready(50).is_err());

    // 2) TR=16 self-laminating clear-zone mask on L4 (24 mm: white_dots=60).
    let mut z5 = [0u8; 78];
    z5[0] = 78;
    z5[3] = 5;
    z5[4] = 16;
    let st_sl = epson::parse_status_20_78("LW-Z5000", &z5).unwrap();
    st_sl.validate_ready(24).unwrap();
    let sl_img = png(2, 240, &[(0, 0, [0, 0, 0, 255]), (1, 60, [0, 0, 0, 255])]);
    let sl_wire = epson::encode_pages_with_status(
        "LW-Z5000",
        &[&sl_img],
        24,
        1,
        &EpsonOptions::default(),
        &st_sl,
    )
    .unwrap();
    let hdr240 = [0x1b, b'.', 0, 0, 0, 1, 240, 0];
    let c0 = sl_wire.groups[0]
        .data
        .windows(8)
        .position(|w| w == hdr240)
        .unwrap();
    assert!(
        sl_wire.groups[0].data[c0 + 8..c0 + 38]
            .iter()
            .any(|&b| b != 0)
    );
    assert!(
        sl_wire.groups[0].data[c0 + 46..c0 + 76]
            .iter()
            .all(|&b| b == 0)
    );

    // 3) Shrink tube matrix: LW-900P rejects TR=117; LW-C410 rejects TR=115; LW-600P rejects TR=118.
    let st_900_18 = epson::parse_status_8b("LW-900P", &[8, 0, 0, 4, 117, 0, 0, 0]).unwrap();
    assert!(st_900_18.validate_ready(18).is_err());
    let st_900_12 = epson::parse_status_8b("LW-900P", &[8, 0, 0, 3, 115, 0, 0, 0]).unwrap();
    st_900_12.validate_ready(12).unwrap();
    let ascii = |tw: &str, tr: &str| {
        let mut f = format!("@BDC ST\r\nST:00;ER:00;TW:{tw};TR:{tr};EI:00;").into_bytes();
        f.resize(63, b' ');
        f.push(0xff);
        f
    };
    let c410_12 = epson::parse_status_ascii_bdc_st("LW-C410", &ascii("03", "73")).unwrap();
    assert!(c410_12.validate_ready(12).is_err());
    let c410_6 = epson::parse_status_ascii_bdc_st("LW-C410", &ascii("01", "71")).unwrap();
    c410_6.validate_ready(6).unwrap();
    let st8 = epson::parse_status_8b("LW-600P", &[8, 0, 0, 5, 118, 0, 0, 0]).unwrap();
    assert!(st8.validate_ready(24).is_err());
}
