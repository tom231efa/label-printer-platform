//! Independent byte-level wire tests for newly opened official Brother P-touch families:
//! - `pt-G-d410` (`PT-D410`, `PT-D460BT`, `PT-D610BT`)
//! - `pt-G-d450` (`PT-D450`, `PT-D600`)
//! - `pt-bt-cube` (`PT-P300BT`, `PT-P320BT`, `PT-N25BT`) plus `series_code = 0x41` status decoding
//!
//! Expected wire bytes are constructed independently from official Brother app behavior.
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    models,
    protocol::brother::{
        self, BrotherStatus, codec_cube, codec_d410, codec_d450,
        options::{PrintOptions, Resolution},
        packbits::Compression,
    },
};
use serde_json::json;
use std::io::Cursor;

fn png(width: u32, height: u32, marks: &[(u32, u32)]) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    for &(x, y) in marks {
        image.put_pixel(x, y, Rgba([0, 0, 0, 255]));
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn pin_line(line_bytes: usize, pins: &[u32]) -> Vec<u8> {
    let mut line = vec![0u8; line_bytes];
    for &pin in pins {
        line[(pin / 8) as usize] |= 0x80 >> (pin % 8);
    }
    line
}

fn opts_for(model: &str) -> PrintOptions {
    let series = models::brother_series(model).expect(model);
    PrintOptions {
        auto_cut: series.auto_cut,
        cut_every: u8::from(series.auto_cut),
        series,
        ..PrintOptions::default()
    }
}

/// `pt-G-d410` (`PT-D410`, `PT-D460BT`, `PT-D610BT`): 200B invalidate + `ESC @`, 57-byte control
/// header (`ESC i a 01`, `ESC i ! 00`, `ESC i z` with `n9=0/1/2`, `ESC i M`, `ESC i A`, `ESC i K`,
/// `ESC i p 01`, `ESC i L`, `ESC i C`, `ESC i d`, `M 02` PackBits + `Z`), high-res `n2=09h` on
/// `PT-D610BT`, and manual-cut / 18 mm limits on `PT-D410` / `PT-D460BT`.
#[test]
fn pt_g_d410_wire_bytes_and_limits_match_official_behavior() {
    // 12 mm tape = 70 pins after 29 skipped; 31 lines (min length 4.4 mm).
    // Line 0 has pin 29 (byte 3 bit 2 = 0x04) -> PackBits [0xFE, 0x00, 0x00, 0x04, 0xF5, 0x00] (6B).
    // Lines 1..30 are all zero -> 30x 0x5A (`Z`).
    let img = png(31, 70, &[(0, 0)]);
    let mut expected_d410 = vec![0u8; 200];
    expected_d410.extend_from_slice(&[0x1b, 0x40]);
    expected_d410.extend_from_slice(&[
        0x1b, 0x69, 0x61, 0x01, // ESC i a 01
        0x1b, 0x69, 0x21, 0x00, // ESC i ! 00 (Notify)
        0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31, 0x00, 0x00, 0x00, 0x02,
        0x00, // ESC i z (single page -> n9=2)
        0x1b, 0x69, 0x4d, 0x00, // ESC i M 00 (manual cut)
        0x1b, 0x69, 0x41, 0x00, // ESC i A 00 (no auto-cut)
        0x1b, 0x69, 0x4b, 0x08, // ESC i K 08 (no chain, no half-cut)
        0x1b, 0x69, 0x70, 0x01, // ESC i p 01 (buffered)
        0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01, // ESC i L
        0x1b, 0x69, 0x43, 0x01, 0xff, 0xff, 0xff, // ESC i C
        0x1b, 0x69, 0x64, 0x0e, 0x00, // ESC i d 0E 00 (14 dots)
        0x4d, 0x02, // M 02 (TIFF PackBits default)
    ]);
    expected_d410.extend_from_slice(&[0x47, 6, 0, 0xfe, 0x00, 0x00, 0x04, 0xf5, 0x00]);
    expected_d410.extend_from_slice(&[0x5a; 30]);
    expected_d410.push(0x1a);

    for model in ["PT-D410", "PT-D460BT"] {
        let encoded = brother::encode_job(&[&img], 12, &opts_for(model)).unwrap();
        assert_eq!(encoded.pages.len(), 1, "{model}");
        assert_eq!(encoded.pages[0], expected_d410, "{model}");
        assert_eq!(encoded.cut_after, vec![false], "{model}");
        // Refuses 24 mm, auto-cut, half-cut, high-res, HS 3:1, and 30-line (< 31) images.
        assert!(brother::encode_job(&[&png(31, 128, &[])], 24, &opts_for(model)).is_err());
        assert!(brother::encode_job(&[&png(30, 70, &[])], 12, &opts_for(model)).is_err());
        assert!(
            PrintOptions {
                auto_cut: true,
                cut_every: 1,
                ..opts_for(model)
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintOptions {
                half_cut: true,
                ..opts_for(model)
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintOptions {
                resolution: Resolution::HighResolution,
                margin_dots: 28,
                ..opts_for(model)
            }
            .validate()
            .is_err()
        );
        assert!(
            PrintOptions {
                expected_media_type: Some(0x17),
                special_tape_no_cut: true,
                ..opts_for(model)
            }
            .validate()
            .is_err()
        );
    }

    // PT-D610BT: 24 mm auto-cut 1..99, no half-cut, 180x360 high-res with n2=09h (min 62 dots).
    let mut expected_d610 = expected_d410.clone();
    expected_d610[202 + 24] = 0x40; // ESC i M 40 (auto cut)
    expected_d610[202 + 28] = 0x01; // ESC i A 01
    let d610 = brother::encode_job(&[&img], 12, &opts_for("PT-D610BT")).unwrap();
    assert_eq!(d610.pages[0], expected_d610);
    assert_eq!(d610.cut_after, vec![true]);

    let hi_d610 = brother::encode_job(
        &[&png(62, 70, &[])],
        12,
        &PrintOptions {
            resolution: Resolution::HighResolution,
            margin_dots: 28,
            ..opts_for("PT-D610BT")
        },
    )
    .unwrap();
    assert_eq!(&hi_d610.pages[0][210..215], &[0x1b, 0x69, 0x7a, 0x86, 0x09]);
    assert_eq!(&hi_d610.pages[0][231..235], &[0x1b, 0x69, 0x4b, 0x48]);
    assert!(
        brother::encode_job(
            &[&png(61, 70, &[])],
            12,
            &PrintOptions {
                resolution: Resolution::HighResolution,
                margin_dots: 28,
                ..opts_for("PT-D610BT")
            },
        )
        .is_err()
    );
    assert!(
        PrintOptions {
            half_cut: true,
            ..opts_for("PT-D610BT")
        }
        .validate()
        .is_err()
    );

    // Explicit uncompressed wire option switches M 02 -> M 00 and emits raw 16-byte G lines.
    let raw = codec_d410::encode_job_with_config(
        &[&img],
        12,
        &opts_for("PT-D610BT"),
        codec_d410::WireConfig {
            compression: Compression::None,
            notify_status: true,
            concurrent_print: false,
        },
    )
    .unwrap();
    assert_eq!(&raw.pages[0][257..262], &[0x4d, 0x00, 0x47, 16, 0]);
}

/// `pt-G-d450` (`PT-D450`, `PT-D600`): 100B invalidate + `ESC @` + `ESC i a 01`, no `ESC i !`,
/// no `ESC i p/L/C`, TIFF PackBits (`M 02` + `Z`), `PT-D450` omits `ESC i A` completely while
/// `PT-D600` emits `ESC i A` (1..99), and neither supports half-cut or mobile high-resolution.
#[test]
fn pt_g_d450_wire_bytes_and_limits_match_official_behavior() {
    let img = png(31, 70, &[(0, 0)]);

    // PT-D450: manual cutter -> ESC i M 00, NO ESC i A, ESC i K 08, M 02 PackBits + Z.
    let mut expected_d450 = vec![0u8; 100];
    expected_d450.extend_from_slice(&[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
    expected_d450.extend_from_slice(&[
        0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1b, 0x69, 0x4d,
        0x00, // manual cut
        // NO ESC i A on PT-D450
        0x1b, 0x69, 0x4b, 0x08, // no chain, no half-cut
        0x1b, 0x69, 0x64, 0x0e, 0x00, 0x4d, 0x02,
    ]);
    expected_d450.extend_from_slice(&[0x47, 6, 0, 0xfe, 0x00, 0x00, 0x04, 0xf5, 0x00]);
    expected_d450.extend_from_slice(&[0x5a; 30]);
    expected_d450.push(0x1a);

    let d450 = brother::encode_job(&[&img], 12, &opts_for("PT-D450")).unwrap();
    assert_eq!(d450.pages[0], expected_d450);
    assert!(!d450.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x41]));
    assert!(!d450.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x21]));
    assert!(!d450.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x4c]));
    assert!(brother::encode_job(&[&png(31, 128, &[])], 24, &opts_for("PT-D450")).is_err());

    // PT-D600: auto-cut 1..99 -> ESC i M 40, ESC i A {n}, ESC i K 08, M 02 PackBits + Z.
    let mut expected_d600 = vec![0u8; 100];
    expected_d600.extend_from_slice(&[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
    expected_d600.extend_from_slice(&[
        0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1b, 0x69, 0x4d,
        0x40, // auto cut
        0x1b, 0x69, 0x41, 0x02, // cut every 2
        0x1b, 0x69, 0x4b, 0x08, // no chain, no half-cut
        0x1b, 0x69, 0x64, 0x0e, 0x00, 0x4d, 0x02,
    ]);
    expected_d600.extend_from_slice(&[0x47, 6, 0, 0xfe, 0x00, 0x00, 0x04, 0xf5, 0x00]);
    expected_d600.extend_from_slice(&[0x5a; 30]);
    expected_d600.push(0x1a);

    let d600 = brother::encode_job(
        &[&img],
        12,
        &PrintOptions {
            cut_every: 2,
            ..opts_for("PT-D600")
        },
    )
    .unwrap();
    assert_eq!(d600.pages[0], expected_d600);
    assert!(!d600.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x21]));
    assert!(!d600.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x4c]));

    // Both PT-D450 and PT-D600 reject half-cut and high-resolution (matching official mobile SDK).
    for model in ["PT-D450", "PT-D600"] {
        assert!(
            PrintOptions {
                half_cut: true,
                ..opts_for(model)
            }
            .validate()
            .is_err(),
            "{model}"
        );
        assert!(
            PrintOptions {
                resolution: Resolution::HighResolution,
                margin_dots: 28,
                ..opts_for(model)
            }
            .validate()
            .is_err(),
            "{model}"
        );
    }

    // Uncompressed fallback emits M 00 and 16-byte raw G lines.
    let raw_d600 = codec_d450::encode_job_with_config(
        &[&img],
        12,
        &opts_for("PT-D600"),
        codec_d450::WireConfig {
            compression: Compression::None,
        },
    )
    .unwrap();
    assert_eq!(&raw_d600.pages[0][136..141], &[0x4d, 0x00, 0x47, 16, 0]);
}

/// `pt-bt-cube` (`PT-P300BT`, `PT-P320BT`, `PT-N25BT`): verifies 128-pin PackBits vs 64-pin raw
/// geometry, per-model `ESC i ! / p / L / C` and `n9` differences, cut-mark wire flag, and
/// `series_code = 0x41` status decoding + backward-compatible JSON deserialization.
#[test]
fn pt_bt_cube_wire_bytes_geometry_and_series_0x41_status_match_official_behavior() {
    // 1. PT-P300BT: 128 pins (16B/line), 12 mm -> 64 pins after 32 skipped (byte 4 bit 7 = 0x80).
    // Line 0: [0x00*4, 0x80, 0x00*11] -> PackBits [0xFD, 0x00, 0x00, 0x80, 0xF6, 0x00] (6B).
    let img_12 = png(31, 64, &[(0, 0)]);
    let mut expected_p300 = vec![0u8; 100];
    expected_p300.extend_from_slice(&[0x1b, 0x40]);
    expected_p300.extend_from_slice(&[
        0x1b, 0x69, 0x61, 0x01, // ESC i a 01
        0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31, 0x00, 0x00, 0x00, 0x00,
        0x00, // ESC i z (marks_last_page=false -> n9=0)
        0x1b, 0x69, 0x4d, 0x00, // ESC i M 00 (no mirror, no cut mark)
        0x1b, 0x69, 0x4b, 0x08, // ESC i K 08 (no chain)
        0x1b, 0x69, 0x64, 0x0e, 0x00, // ESC i d 0E 00
        0x4d, 0x02, // M 02 (TIFF PackBits default)
    ]);
    expected_p300.extend_from_slice(&[0x47, 6, 0, 0xfd, 0x00, 0x00, 0x80, 0xf6, 0x00]);
    expected_p300.extend_from_slice(&[0x5a; 30]);
    expected_p300.push(0x1a);

    let p300 = brother::encode_job(&[&img_12], 12, &opts_for("PT-P300BT")).unwrap();
    assert_eq!(p300.pages[0], expected_p300);
    assert!(!p300.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x41]));
    assert!(!p300.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x21]));
    assert!(!p300.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x4c]));
    // 3.5 mm (code 4) on PT-P300BT has 18 printable pins centered on 128 pins (55 skipped).
    assert!(brother::encode_job(&[&png(31, 18, &[(0, 0)])], 4, &opts_for("PT-P300BT")).is_ok());
    assert!(brother::encode_job(&[&png(31, 112, &[])], 18, &opts_for("PT-P300BT")).is_err());

    // 2. PT-P320BT: 64 pins (8B/line), 12 mm -> 64 pins with 0 skipped (pin 0 = byte 0 bit 7 = 0x80).
    // NO ESC i !, NO ESC i p, YES ESC i L/C, n9=2 single page, M 00 raw only (NO Z!).
    let mut expected_p320 = vec![0u8; 100];
    expected_p320.extend_from_slice(&[0x1b, 0x40]);
    expected_p320.extend_from_slice(&[
        0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31, 0x00, 0x00, 0x00, 0x02,
        0x00, 0x1b, 0x69, 0x4d, 0x00, 0x1b, 0x69, 0x4b, 0x08, 0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01,
        0x1b, 0x69, 0x43, 0x01, 0xff, 0xff, 0xff, 0x1b, 0x69, 0x64, 0x0e, 0x00, 0x4d, 0x00,
    ]);
    for x in 0..31u32 {
        expected_p320.extend_from_slice(&[0x47, 8, 0]);
        if x == 0 {
            expected_p320.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 0]);
        } else {
            expected_p320.extend_from_slice(&[0; 8]);
        }
    }
    expected_p320.push(0x1a);

    let p320 = brother::encode_job(&[&img_12], 12, &opts_for("PT-P320BT")).unwrap();
    assert_eq!(p320.pages[0], expected_p320);
    assert!(!p320.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x21]));
    assert!(!p320.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x70]));
    assert!(!p320.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x41]));
    // 3.5 mm (code 4) on PT-P320BT has 18 pins after 23 skipped -> pin 23 is byte 2 bit 0 (0x01).
    let p320_narrow =
        brother::encode_job(&[&png(31, 18, &[(0, 0)])], 4, &opts_for("PT-P320BT")).unwrap();
    assert_eq!(
        &p320_narrow.pages[0][102 + 45..102 + 45 + 11],
        &[0x47, 8, 0, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00]
    );
    // TIFF compression must be rejected on uncompressed-only PT-P320BT.
    assert!(
        codec_cube::encode_job_with_config(
            &[&img_12],
            12,
            &opts_for("PT-P320BT"),
            codec_cube::WireConfig {
                compression: Some(Compression::Tiff),
                ..Default::default()
            }
        )
        .is_err()
    );

    // 3. PT-N25BT: 64 pins (8B/line), 12 mm Btag only, YES ESC i ! 00 + ESC i p 01 + ESC i L/C,
    // n9=2 single page, M 00 raw only, cut_mark sets ESC i M bit 6 (0x40).
    let mut expected_n25 = vec![0u8; 100];
    expected_n25.extend_from_slice(&[0x1b, 0x40]);
    expected_n25.extend_from_slice(&[
        0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x21, 0x00, // ESC i ! 00 (Notify)
        0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31, 0x00, 0x00, 0x00, 0x02, 0x00, 0x1b, 0x69, 0x4d,
        0x40, // ESC i M 40 (cut mark ON)
        0x1b, 0x69, 0x4b, 0x08, // ESC i K 08
        0x1b, 0x69, 0x70, 0x01, // ESC i p 01 (buffered)
        0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01, 0x1b, 0x69, 0x43, 0x01, 0xff, 0xff, 0xff, 0x1b, 0x69,
        0x64, 0x0e, 0x00, 0x4d, 0x00,
    ]);
    for x in 0..31u32 {
        expected_n25.extend_from_slice(&[0x47, 8, 0]);
        if x == 0 {
            expected_n25.extend_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 0]);
        } else {
            expected_n25.extend_from_slice(&[0; 8]);
        }
    }
    expected_n25.push(0x1a);

    let n25 = codec_cube::encode_job_with_config(
        &[&img_12],
        12,
        &opts_for("PT-N25BT"),
        codec_cube::WireConfig {
            cut_mark: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(n25.pages[0], expected_n25);
    // PT-N25BT accepts 12 mm Btag only (refuses 9 mm and fabric/satin/tubes).
    assert!(brother::encode_job(&[&png(31, 50, &[])], 9, &opts_for("PT-N25BT")).is_err());
    assert!(
        PrintOptions {
            expected_media_type: Some(0x04),
            special_tape_no_cut: true,
            ..opts_for("PT-N25BT")
        }
        .validate()
        .is_err()
    );
    assert!(
        codec_cube::encode_job_with_config(
            &[&img_12],
            12,
            &opts_for("PT-N25BT"),
            codec_cube::WireConfig {
                compression: Some(Compression::Tiff),
                ..Default::default()
            }
        )
        .is_err()
    );

    // 4. series_code = 0x41 (PT-N25BT) status frame decoding, evaluation, and media description.
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x41, 0x30, 0x30]);
    f[10] = 12;
    f[11] = 1;
    f[24] = 1;
    f[25] = 8;
    let status = brother::parse_status(&f).unwrap();
    assert_eq!((status.series_code, status.model_code), (0x41, 0x30));
    assert_eq!(brother::status::evaluate(&status).category, "ready");
    opts_for("PT-N25BT")
        .validate_for_status(&status, 12)
        .unwrap();
    let desc = brother::media::describe(&serde_json::to_value(&status).unwrap(), Some(12));
    assert_eq!(desc["model_name"], "PT-N25BT");
    assert_eq!(desc["native_print_allowed"], true);
    // Reject mismatched series_code (e.g. 0x30 with 0x30 is NOT PT-N25BT).
    let mut wrong_series = f;
    wrong_series[3] = 0x30;
    let bad = brother::parse_status(&wrong_series).unwrap();
    assert!(opts_for("PT-N25BT").validate_for_status(&bad, 12).is_err());
    // Reject unknown series_code (e.g. 0x42).
    let mut unknown_series = f;
    unknown_series[3] = 0x42;
    assert!(brother::parse_status(&unknown_series).is_err());

    // Legacy JSON without `series_code` deserializes with default 0x30.
    let legacy: BrotherStatus = serde_json::from_value(json!({
        "model_code": 0x70,
        "media_width_mm": 12,
        "media_type": 1,
        "error_1": 0,
        "error_2": 0,
        "state_type": 0,
        "phase_type": 0,
        "extended_error": 0,
        "country_code": 0x30,
        "battery_level": 4,
        "media_width_code": 12,
        "media_length_mm": 0,
        "mode": 0,
        "phase_number": 0,
        "notification_number": 0,
        "tape_color": 1,
        "text_color": 8,
        "raw_status_hex": "00"
    }))
    .unwrap();
    assert_eq!(legacy.series_code, 0x30);
}

/// Independent wire verification for newly opened models on existing PT families:
/// `PT-E920BT` (`pt-G-p910bt` + FLe 21x45mm), `PT-P715eBT` & `PT-E720BT` (`pt-G-p710bt`),
/// and `PT-P750Wc` (`pt-G-e3e5`, 5.0 mm min length 35/70 dots, networked Wi-Fi + USB).
#[test]
fn newly_opened_existing_family_models_match_official_wire_bytes() {
    let fle_img = png(496, 254, &[(0, 0)]);
    let fle_opts = PrintOptions {
        expected_media_type: Some(0x13),
        margin_dots: 70,
        ..opts_for("PT-E920BT")
    };
    let e920_fle = brother::encode_job(&[&fle_img], 21, &fle_opts).unwrap();
    let p0 = &e920_fle.pages[0];
    assert!(p0[..200].iter().all(|&b| b == 0));
    assert_eq!(&p0[200..202], &[0x1b, 0x40]);
    let expected_e920_ctrl: &[u8] = &[
        0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x21, 0x00, 0x1b, 0x69, 0x7a, 0x8e, 0x13, 0x15, 0x2d,
        0xf0, 0x01, 0x00, 0x00, 0x02, 0x00, 0x1b, 0x69, 0x4d, 0x40, 0x1b, 0x69, 0x41, 0x01, 0x1b,
        0x69, 0x4b, 0x08, 0x1b, 0x69, 0x64, 0x46, 0x00, 0x4d, 0x00,
    ];
    assert_eq!(&p0[202..202 + expected_e920_ctrl.len()], expected_e920_ctrl);
    assert_eq!(&p0[242..245], &[0x47, 70, 0]);
    assert_eq!(&p0[245..315], pin_line(70, &[160]).as_slice());
    assert_eq!(*p0.last().unwrap(), 0x1a);

    let img_180 = png(31, 70, &[(0, 0)]);
    let expected_p710_ctrl: &[u8] = &[
        0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x21, 0x00, 0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 31,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x1b, 0x69, 0x4d, 0x40, 0x1b, 0x69, 0x4b, 0x08, 0x1b, 0x69,
        0x64, 0x0e, 0x00, 0x4d, 0x00,
    ];
    for model in ["PT-P715eBT", "PT-E720BT"] {
        let job = brother::encode_job(&[&img_180], 12, &opts_for(model)).unwrap();
        assert_eq!(&job.pages[0][100..102], &[0x1b, 0x40], "{model}");
        assert_eq!(
            &job.pages[0][102..102 + expected_p710_ctrl.len()],
            expected_p710_ctrl,
            "{model}"
        );
        assert!(
            !job.pages[0].windows(3).any(|w| w == [0x1b, 0x69, 0x41]),
            "{model} must never emit ESC i A"
        );
        assert!(
            PrintOptions {
                half_cut: true,
                ..opts_for(model)
            }
            .validate()
            .is_err(),
            "{model} must reject half-cut"
        );
    }

    let img_35 = png(35, 70, &[(0, 0)]);
    let p750wc_opts = PrintOptions {
        half_cut: true,
        ..opts_for("PT-P750Wc")
    };
    let wc_job = brother::encode_job(&[&img_35], 12, &p750wc_opts).unwrap();
    let wc0 = &wc_job.pages[0];
    assert!(wc0[..200].iter().all(|&b| b == 0));
    assert_eq!(&wc0[200..202], &[0x1b, 0x40]);
    let expected_wc_ctrl: &[u8] = &[
        0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x21, 0x00, 0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00, 35,
        0x00, 0x00, 0x00, 0x02, 0x00, 0x1b, 0x69, 0x4d, 0x40, 0x1b, 0x69, 0x41, 0x01, 0x1b, 0x69,
        0x4b, 0x0c, 0x1b, 0x69, 0x70, 0x01, 0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01, 0x1b, 0x69, 0x43,
        0x01, 0xff, 0xff, 0xff, 0x1b, 0x69, 0x64, 0x0e, 0x00, 0x4d, 0x00,
    ];
    assert_eq!(&wc0[202..202 + expected_wc_ctrl.len()], expected_wc_ctrl);
    assert!(brother::encode_job(&[&png(34, 70, &[])], 12, &p750wc_opts).is_err());
    let wc_hi = brother::encode_job(
        &[&png(70, 70, &[])],
        12,
        &PrintOptions {
            resolution: Resolution::HighResolution,
            margin_dots: 28,
            ..opts_for("PT-P750Wc")
        },
    )
    .unwrap();
    assert_eq!(&wc_hi.pages[0][210..215], &[0x1b, 0x69, 0x7a, 0x86, 0x09]);
    assert!(
        brother::encode_job(
            &[&png(69, 70, &[])],
            12,
            &PrintOptions {
                resolution: Resolution::HighResolution,
                margin_dots: 28,
                ..opts_for("PT-P750Wc")
            },
        )
        .is_err()
    );
}
