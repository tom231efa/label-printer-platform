//! Media beyond plain tape of the PT-P900 series: the 3.5 mm tape, flexible ID tape, heat-shrink
//! tubes 2:1 / 3:1 and FLe die-cut flag 21 × 45 mm. No device is contacted.
use super::options::{PrintOptions, Resolution};
use super::*;
use crate::models;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

/// A page of one colour, `width` pixels along tape feed and `height` pixels across the tape.
fn sized_page(width: u32, height: u32, black: bool) -> Vec<u8> {
    let shade = if black { 0 } else { 255 };
    let image = RgbaImage::from_pixel(width, height, Rgba([shade, shade, shade, 255]));
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

/// A 100-dot-long page of one colour, `height` pixels across the tape.
fn page(height: u32, black: bool) -> Vec<u8> {
    sized_page(100, height, black)
}

/// The status of an idle PT-P950NW on mains power with the given media type, width, length and color.
fn status_with_length(kind: u8, width: u8, length: u8, tape_color: u8) -> BrotherStatus {
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x70, 0x30]);
    f[6] = 4;
    f[10] = width;
    f[11] = kind;
    f[17] = length;
    f[24] = tape_color;
    f[25] = 8;
    parse_status(&f).unwrap()
}

/// The status of an idle PT-P950NW on mains power with the given continuous media type and width code.
fn status(kind: u8, width: u8, tape_color: u8) -> BrotherStatus {
    status_with_length(kind, width, 0, tape_color)
}

#[test]
fn flexible_id_tape_prints_as_tape_without_half_cut_or_fine_modes() {
    let status = status(0x14, 12, 0x90);
    let options = PrintOptions {
        expected_media_type: Some(0x14),
        ..Default::default()
    };
    options.validate_for_status(&status, 12).unwrap();
    // The print information names no media type: the tape is sent as ordinary tape.
    assert_eq!(options.print_media(), (0x84, 0x00));
    for refused in [
        PrintOptions {
            half_cut: true,
            ..options.clone()
        },
        PrintOptions {
            resolution: Resolution::HighResolution,
            ..options.clone()
        },
    ] {
        assert!(refused.validate_for_status(&status, 12).is_err());
    }
    // Official specs support Flexible ID on E550 and E800T; PT-9800PCN stays closed.
    for supported in [&models::brother::E550, &models::brother::E800T] {
        assert!(
            PrintOptions {
                series: supported,
                ..options.clone()
            }
            .validate()
            .is_ok()
        );
    }
    let closed = PrintOptions {
        series: &models::brother::PT9800,
        ..options
    };
    assert!(closed.validate().is_err());
}

#[test]
fn a_heat_shrink_tube_has_its_own_area_limits_and_no_cutter() {
    let tube = PrintOptions {
        expected_media_type: Some(0x11),
        special_tape_no_cut: true,
        auto_cut: false,
        cut_every: 0,
        margin_dots: 28,
        ..Default::default()
    };
    tube.validate().unwrap();
    // Raster Command Reference 1.02 p.21: HS 11.7 mm prints 132 pins, 222 pins from the right.
    assert_eq!(tube.area(12).unwrap(), (132, 222));
    assert_eq!(tube.area(6).unwrap(), (56, 260));
    assert!(tube.area(36).is_err());
    assert!(tube.area(4).is_err());
    // 4.2 mm to 500 mm (p.18), both margins included.
    assert_eq!(tube.raster_limits().unwrap(), (60, 7_087 - 56));
    assert_eq!(tube.print_media(), (0x86, 0x11));
    for refused in [
        PrintOptions {
            margin_dots: 14,
            ..tube.clone()
        },
        PrintOptions {
            special_tape_no_cut: false,
            auto_cut: true,
            cut_every: 1,
            ..tube.clone()
        },
        PrintOptions {
            resolution: Resolution::HighResolution,
            ..tube.clone()
        },
        PrintOptions {
            series: &models::brother::P910BT,
            ..tube.clone()
        },
        PrintOptions {
            series: &models::brother::PT9800,
            ..tube.clone()
        },
    ] {
        assert!(refused.validate().is_err());
    }
    // Official specs confirm HS 2:1 on D800 / E800T (360 dpi) and E550 / P710BT (180 dpi).
    for supported in [&models::brother::D800, &models::brother::E800T] {
        assert!(
            PrintOptions {
                series: supported,
                ..tube.clone()
            }
            .validate()
            .is_ok()
        );
    }
    assert_eq!(
        PrintOptions {
            series: &models::brother::E550,
            margin_dots: 14,
            ..tube.clone()
        }
        .area(12)
        .unwrap(),
        (66, 31)
    );
    let loaded = status(0x11, 12, 0x70);
    tube.validate_for_status(&loaded, 12).unwrap();
    // The registered width is the width the tube reports.
    assert!(tube.validate_for_status(&loaded, 18).is_err());
    // A tube is never printed as tape, and tape never with the tube's area.
    assert!(
        PrintOptions::default()
            .validate_for_status(&loaded, 12)
            .is_err()
    );
    assert!(tube.validate_for_status(&status(0x01, 12, 1), 12).is_err());
    // The image is as tall as the tube's print area, and the page names the tube.
    let job = encode_job(&[&page(132, true)], 12, &tube).unwrap();
    let data = &job.pages[0][206..];
    assert_eq!(&data[..7], [0x1b, 0x69, 0x7a, 0x86, 0x11, 12, 0]);
    // First raster line: pins 222..354 are set, counted from the left of the 560-pin head.
    let line = data
        .windows(3)
        .position(|w| w == [0x47, 70, 0])
        .map(|at| &data[at + 3..at + 73])
        .unwrap();
    let set: Vec<usize> = (0..560)
        .filter(|pin| line[pin / 8] & (0x80 >> (pin % 8)) != 0)
        .collect();
    assert_eq!((set[0], set.len(), *set.last().unwrap()), (222, 132, 353));
    assert_eq!(job.cut_after, [false]);
    // A tape image of the same width code does not fit the tube.
    assert!(encode_job(&[&page(150, false)], 12, &tube).is_err());
}

#[test]
fn the_narrowest_tape_is_width_four_on_both_series() {
    // Raster Command Reference: P900 1.02 p.20 (48 pins, 264 from the right) and E550 1.02 p.20.
    assert_eq!(models::brother::P900.tape(4).unwrap(), (48, 264));
    assert_eq!(models::brother::E550.tape(4).unwrap(), (24, 52));
    let job = encode_job(&[&page(48, true)], 4, &PrintOptions::default()).unwrap();
    // The print information names the tape by its status width, 04h.
    assert_eq!(
        &job.pages[0][206..213],
        [0x1b, 0x69, 0x7a, 0x84, 0x00, 4, 0]
    );
    PrintOptions::default()
        .validate_for_status(&status(0x01, 4, 1), 4)
        .unwrap();
}

#[test]
fn heat_shrink_tube_3_to_1_uses_documented_areas_and_conservative_no_cut() {
    let tube = PrintOptions {
        expected_media_type: Some(0x17),
        special_tape_no_cut: true,
        auto_cut: false,
        cut_every: 0,
        margin_dots: 28,
        ..Default::default()
    };
    tube.validate().unwrap();
    // Raster Command Reference 1.02 p.14 & p.21; HS 3:1 status width codes 5/9/11/21/31.
    let sizes = [
        (5_u8, 5.2_f64, 40_u32, 268_u32),
        (9, 9.0, 88, 244),
        (11, 11.2, 100, 238),
        (21, 21.0, 240, 168),
        (31, 31.0, 360, 108),
    ];
    assert_eq!(tube.margin_limits().unwrap(), (28, 1800));
    assert_eq!(tube.raster_limits().unwrap(), (60, 7_087 - 56));
    assert_eq!(tube.print_media(), (0x86, 0x17));
    assert_eq!(tube.print_length(), 0);
    for (width_code, physical_mm, pins, skipped) in sizes {
        assert_eq!(tube.area(width_code).unwrap(), (pins, skipped));
        assert_eq!(
            media::physical_size(0x17, width_code, 0),
            (Some(physical_mm), None, Some(true))
        );
        let loaded = status(0x17, width_code, 0x70);
        tube.validate_for_status(&loaded, width_code).unwrap();
        let job = encode_job(&[&page(pins, true)], width_code, &tube).unwrap();
        let data = &job.pages[0][206..];
        assert_eq!(&data[..7], [0x1b, 0x69, 0x7a, 0x86, 0x17, width_code, 0]);
        assert_eq!(
            &data[13..25],
            [
                0x1b, 0x69, 0x4d, 0x00, 0x1b, 0x69, 0x41, 0x00, 0x1b, 0x69, 0x4b, 0x18
            ]
        );
        assert_eq!(&data[28..30], &28_u16.to_le_bytes());
        let line = data
            .windows(3)
            .position(|w| w == [0x47, 70, 0])
            .map(|at| &data[at + 3..at + 73])
            .unwrap();
        let set: Vec<usize> = (0..560)
            .filter(|pin| line[pin / 8] & (0x80 >> (pin % 8)) != 0)
            .collect();
        assert_eq!(
            (set[0], set.len(), *set.last().unwrap()),
            (
                skipped as usize,
                pins as usize,
                (skipped + pins - 1) as usize
            )
        );
        assert_eq!(job.cut_after, [false]);
        assert_eq!(job.half_cut_after, [false]);
    }
    // Width codes that are not HS 3:1 (including HS 2:1 codes 6/12/18/24 and tape codes 4/36) fail.
    for invalid in [4, 6, 12, 18, 24, 36] {
        assert!(tube.area(invalid).is_err(), "width {invalid}");
        assert_eq!(media::physical_size(0x17, invalid, 0), (None, None, None));
        assert!(
            tube.validate_for_status(&status(0x17, invalid, 0x70), invalid)
                .is_err()
        );
    }
    // Cross-type mismatches and invalid options are rejected.
    let loaded = status(0x17, 11, 0x70);
    assert!(
        PrintOptions::default()
            .validate_for_status(&loaded, 11)
            .is_err()
    );
    assert!(tube.validate_for_status(&loaded, 21).is_err());
    assert!(
        tube.validate_for_status(&status_with_length(0x17, 11, 45, 0x70), 11)
            .is_err()
    );
    assert!(
        tube.validate_for_status(&status(0x11, 12, 0x70), 12)
            .is_err()
    );
    for refused in [
        PrintOptions {
            margin_dots: 14,
            ..tube.clone()
        },
        PrintOptions {
            special_tape_no_cut: false,
            auto_cut: true,
            cut_every: 1,
            ..tube.clone()
        },
        PrintOptions {
            half_cut: true,
            ..tube.clone()
        },
        PrintOptions {
            chain: true,
            ..tube.clone()
        },
        PrintOptions {
            resolution: Resolution::HighResolution,
            ..tube.clone()
        },
        PrintOptions {
            series: &models::brother::P710BT,
            ..tube.clone()
        },
        PrintOptions {
            series: &models::brother::P910BT,
            ..tube.clone()
        },
    ] {
        assert!(refused.validate().is_err());
    }
    // Official specs confirm HS 3:1 on D800 / E800T (360 dpi) and E550 (180 dpi).
    for supported in [&models::brother::D800, &models::brother::E800T] {
        assert!(
            PrintOptions {
                series: supported,
                ..tube.clone()
            }
            .validate()
            .is_ok()
        );
    }
    assert_eq!(
        PrintOptions {
            series: &models::brother::E550,
            margin_dots: 14,
            ..tube.clone()
        }
        .area(11)
        .unwrap(),
        (50, 39)
    );
    // Length limits: 60..=(7087 - 56) dots.
    assert!(encode_job(&[&sized_page(59, 100, false)], 11, &tube).is_err());
    assert!(encode_job(&[&sized_page(7_087 - 55, 100, false)], 11, &tube).is_err());
    assert!(encode_job(&[&sized_page(60, 100, false)], 11, &tube).is_ok());
    assert!(encode_job(&[&sized_page(100, 150, false)], 11, &tube).is_err());
}

#[test]
fn fle_die_cut_flag_uses_fixed_page_auto_cut_only_and_length_flag() {
    let fle = PrintOptions {
        expected_media_type: Some(0x13),
        auto_cut: true,
        cut_every: 1,
        margin_dots: 70,
        ..Default::default()
    };
    fle.validate().unwrap();
    // FLe 21 × 45 mm fixed geometry: 254 × 496 dots, left 146 / right 160 pins, margin 70 dots.
    assert_eq!(fle.area(21).unwrap(), (254, 160));
    assert!(fle.area(12).is_err());
    assert_eq!(fle.margin_limits().unwrap(), (70, 70));
    assert_eq!(fle.raster_limits().unwrap(), (496, 496));
    // Raster Reference 1.02 p.33: PI_RECOVER(80h)|PI_LENGTH(08h)|PI_WIDTH(04h)|PI_KIND(02h)=8Eh.
    assert_eq!(fle.print_media(), (0x8e, 0x13));
    assert_eq!(fle.print_length(), 0x2d);
    let loaded = status_with_length(0x13, 0x15, 0x2d, 0x01);
    fle.validate_for_status(&loaded, 21).unwrap();
    let job = encode_job(&[&sized_page(496, 254, true)], 21, &fle).unwrap();
    let data = &job.pages[0][206..];
    assert_eq!(
        &data[..13],
        [
            0x1b, 0x69, 0x7a, 0x8e, 0x13, 0x15, 0x2d, 0xf0, 0x01, 0x00, 0x00, 0x02, 0x00
        ]
    );
    assert_eq!(
        &data[13..30],
        [
            0x1b, 0x69, 0x4d, 0x40, 0x1b, 0x69, 0x41, 0x01, 0x1b, 0x69, 0x4b, 0x08, 0x1b, 0x69,
            0x64, 0x46, 0x00
        ]
    );
    let line = data
        .windows(3)
        .position(|w| w == [0x47, 70, 0])
        .map(|at| &data[at + 3..at + 73])
        .unwrap();
    let set: Vec<usize> = (0..560)
        .filter(|pin| line[pin / 8] & (0x80 >> (pin % 8)) != 0)
        .collect();
    assert_eq!((set[0], set.len(), *set.last().unwrap()), (160, 254, 413));
    assert_eq!(job.cut_after, [true]);
    assert_eq!(job.half_cut_after, [false]);
    // Wrong dimensions are rejected strictly (fixed 496 × 254).
    for (w, h) in [(495, 254), (497, 254), (496, 253), (496, 255)] {
        assert!(
            encode_job(&[&sized_page(w, h, false)], 21, &fle).is_err(),
            "{w}x{h}"
        );
    }
    // Every disallowed cut/mode/margin/mirror/series option is rejected.
    for refused in [
        PrintOptions {
            margin_dots: 69,
            ..fle.clone()
        },
        PrintOptions {
            margin_dots: 71,
            ..fle.clone()
        },
        PrintOptions {
            margin_dots: 14,
            ..fle.clone()
        },
        PrintOptions {
            auto_cut: false,
            cut_every: 0,
            ..fle.clone()
        },
        PrintOptions {
            cut_every: 2,
            ..fle.clone()
        },
        PrintOptions {
            half_cut: true,
            ..fle.clone()
        },
        PrintOptions {
            chain: true,
            ..fle.clone()
        },
        PrintOptions {
            special_tape_no_cut: true,
            auto_cut: false,
            cut_every: 0,
            ..fle.clone()
        },
        PrintOptions {
            mirror: true,
            ..fle.clone()
        },
        PrintOptions {
            resolution: Resolution::HighResolution,
            ..fle.clone()
        },
        PrintOptions {
            resolution: Resolution::HighSpeed,
            ..fle.clone()
        },
        PrintOptions {
            resolution: Resolution::HighQuality,
            ..fle.clone()
        },
        PrintOptions {
            series: &models::brother::E550,
            ..fle.clone()
        },
        PrintOptions {
            series: &models::brother::P910BT,
            ..fle.clone()
        },
    ] {
        assert!(refused.validate().is_err());
    }
    // Official specs confirm FLe 21 x 45 mm on D800, E800T, and PT-E920BT.
    for supported_fle in [
        &models::brother::D800,
        &models::brother::E800T,
        &models::brother::E920BT,
    ] {
        let opt = PrintOptions {
            series: supported_fle,
            ..fle.clone()
        };
        opt.validate().unwrap();
        assert_eq!(opt.area(21).unwrap(), (254, 160));
    }
    // Wrong status length/width/media, plain tape fallback, SL (16h) and PVC (12h) stay refused.
    assert!(
        fle.validate_for_status(&status_with_length(0x13, 21, 0, 1), 21)
            .is_err()
    );
    assert!(
        fle.validate_for_status(&status_with_length(0x13, 21, 44, 1), 21)
            .is_err()
    );
    assert!(
        fle.validate_for_status(&status_with_length(0x13, 12, 45, 1), 12)
            .is_err()
    );
    assert!(
        PrintOptions::default()
            .validate_for_status(&loaded, 21)
            .is_err()
    );
    assert!(fle.validate_for_status(&status(0x01, 12, 1), 12).is_err());
    assert!(
        PrintOptions::default()
            .validate_for_status(&status(0x16, 24, 1), 24)
            .is_err()
    );
    assert!(
        PrintOptions::default()
            .validate_for_status(&status(0x12, 6, 1), 6)
            .is_err()
    );
    // Plain tape still refuses special-medium-only registered widths.
    for special_width in [5, 11, 21, 31] {
        assert!(
            PrintOptions::default()
                .validate_for_status(&status(0x01, special_width, 1), special_width)
                .is_err()
        );
    }
    // Compatibility table reflects P900 support and D800/E550/SL closure accurately.
    let p900_table = media::compatibility_table(&models::brother::P900);
    let row = |table: &serde_json::Value, code: u64| {
        table["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["media_type"] == code)
            .unwrap()
            .clone()
    };
    assert_eq!(row(&p900_table, 0x13)["native_options_supported"], true);
    assert_eq!(row(&p900_table, 0x13)["requires_explicit_media_type"], true);
    assert_eq!(
        row(&p900_table, 0x13)["requires_special_tape_no_cut"],
        false
    );
    assert_eq!(row(&p900_table, 0x17)["native_options_supported"], true);
    assert_eq!(row(&p900_table, 0x17)["requires_special_tape_no_cut"], true);
    assert!(p900_table["note"].as_str().unwrap().contains("PVC 套管"));
    let p710_table = media::compatibility_table(&models::brother::P710BT);
    assert_eq!(row(&p710_table, 0x11)["native_options_supported"], true);
    assert_eq!(row(&p710_table, 0x17)["native_options_supported"], false);
    for opened in [
        &models::brother::D800,
        &models::brother::E800T,
        &models::brother::E550,
    ] {
        let table = media::compatibility_table(opened);
        assert_eq!(row(&table, 0x11)["native_options_supported"], true);
        assert_eq!(row(&table, 0x17)["native_options_supported"], true);
    }
}

fn model_status(model_code: u8, kind: u8, width: u8, color: u8) -> BrotherStatus {
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, model_code, 0x30]);
    f[10] = width;
    f[11] = kind;
    f[24] = color;
    f[25] = 8;
    parse_status(&f).unwrap()
}

#[test]
fn self_laminating_tape_is_recognized_and_encoded_as_standard_tape_on_supported_models() {
    assert_eq!(media::media_name(0x16), Some("自覆膜带"));
    assert_eq!(media::tape_color_name(0x80), Some("白色（自覆膜）"));
    for (w, expected) in [(24, Some(24.0)), (36, Some(36.0))] {
        assert_eq!(
            media::physical_size(0x16, w, 0),
            (expected, None, Some(true))
        );
    }
    for (k, w, l) in [(0x16, 12, 0), (0x16, 18, 0), (0x16, 24, 45)] {
        assert_eq!(media::physical_size(k, w, l), (None, None, None));
    }

    // PT-P950NW with SL 24 mm (0x16, SelfWhite 0x80): non-blocking, standard 0x84/0x00 wire header.
    let sl24_status = status(0x16, 24, 0x80);
    assert!(!super::status::evaluate(&sl24_status).blocking);
    let desc = media::describe(&serde_json::to_value(&sl24_status).unwrap(), Some(24));
    assert_eq!(
        (
            desc["recognized"].as_bool(),
            desc["media_name"].as_str(),
            desc["width_mm"].as_f64(),
            desc["tape_color_name"].as_str(),
        ),
        (
            Some(true),
            Some("自覆膜带"),
            Some(24.0),
            Some("白色（自覆膜）")
        )
    );

    let sl_opts = PrintOptions {
        expected_media_type: Some(0x16),
        half_cut: true,
        ..Default::default()
    };
    sl_opts.validate_for_status(&sl24_status, 24).unwrap();
    sl_opts
        .validate_for_status(&status(0x16, 36, 0x80), 36)
        .unwrap();
    assert_eq!(sl_opts.area(24).unwrap(), (320, 128));
    assert_eq!(sl_opts.area(36).unwrap(), (454, 61));
    assert!(sl_opts.area(12).is_err());
    assert_eq!(sl_opts.print_media(), (0x84, 0x00));
    let job = encode_job(&[&page(320, true)], 24, &sl_opts).unwrap();
    assert_eq!(
        &job.pages[0][206..213],
        [0x1b, 0x69, 0x7a, 0x84, 0x00, 24, 0]
    );
    assert_eq!(
        (job.cut_after.as_slice(), job.half_cut_after.as_slice()),
        ([true].as_slice(), [true].as_slice())
    );

    // PT-E550W (0x66) & PT-E720BT (0x81) support SL 24 mm; PT-P750W (0x68) & PT-P710BT (0x76) reject it.
    let e550_sl = PrintOptions {
        series: &models::brother::E550,
        expected_media_type: Some(0x16),
        half_cut: true,
        ..Default::default()
    };
    e550_sl
        .validate_for_status(&model_status(0x66, 0x16, 24, 0x80), 24)
        .unwrap();
    assert!(
        e550_sl
            .validate_for_status(&model_status(0x68, 0x16, 24, 0x80), 24)
            .is_err()
    );
    let e720_sl = PrintOptions {
        series: models::brother_series("PT-E720BT").unwrap(),
        expected_media_type: Some(0x16),
        ..Default::default()
    };
    e720_sl
        .validate_for_status(&model_status(0x81, 0x16, 24, 0x80), 24)
        .unwrap();
    let p710_sl = PrintOptions {
        series: &models::brother::P710BT,
        expected_media_type: Some(0x16),
        ..Default::default()
    };
    assert!(
        p710_sl
            .validate_for_status(&model_status(0x76, 0x16, 24, 0x80), 24)
            .is_err()
    );

    // Non-standard modes, invalid width 12, plain-tape fallback, and non-SL series are refused.
    for (resolution, margin_dots, series) in [
        (Resolution::HighResolution, 28, &models::brother::P900),
        (Resolution::HighSpeed, 7, &models::brother::P900),
        (Resolution::HighQuality, 14, &models::brother::P900),
        (Resolution::Standard, 14, &models::brother::P910BT),
    ] {
        let refused = PrintOptions {
            resolution,
            margin_dots,
            series,
            ..sl_opts.clone()
        };
        assert!(refused.validate().is_err());
    }
    assert!(
        sl_opts
            .validate_for_status(&status(0x16, 12, 0x80), 12)
            .is_err()
    );
    assert!(
        PrintOptions::default()
            .validate_for_status(&sl24_status, 24)
            .is_err()
    );
}

#[test]
fn fabric_18mm_and_model_scoped_tube_support_match_official_specs() {
    let no_cut = |series: &'static models::Series, kind: u8, margin_dots: u16| PrintOptions {
        series,
        expected_media_type: Some(kind),
        special_tape_no_cut: true,
        auto_cut: false,
        cut_every: 0,
        margin_dots,
        ..Default::default()
    };
    let compat_geom = |series: &models::Series, kind: u64| -> String {
        media::compatibility_table(series)["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["media_type"] == kind)
            .unwrap()["geometry"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // Fabric tape (0x04): 12 & 18 mm (TZe-FA4) allowed on 18+ mm series; 24 mm refused; 18 mm refused on PT-P300BT.
    let fabric = no_cut(&models::brother::P900, 0x04, 14);
    fabric
        .validate_for_status(&status(0x04, 18, 1), 18)
        .unwrap();
    assert!(
        fabric
            .validate_for_status(&status(0x04, 24, 1), 24)
            .is_err()
    );
    assert!(
        no_cut(&models::brother::P300BT, 0x04, 14)
            .validate_for_status(&model_status(0x72, 0x04, 18, 1), 18)
            .is_err()
    );
    assert!(compat_geom(&models::brother::P900, 0x04).contains("12/18 mm"));
    assert!(compat_geom(&models::brother::P300BT, 0x04).contains("12 mm，"));

    // P710BT series: PT-P710BT (0x76) & PT-P715eBT (0x77) accept HS 2:1; PT-E720BT (0x81) rejects.
    let p710_hs2 = no_cut(&models::brother::P710BT, 0x11, 14);
    for code in [0x76u8, 0x77] {
        p710_hs2
            .validate_for_status(&model_status(code, 0x11, 12, 0x70), 12)
            .unwrap();
    }
    let e720_hs2 = model_status(0x81, 0x11, 12, 0x70);
    assert!(p710_hs2.validate_for_status(&e720_hs2, 12).is_err());
    assert!(
        media::describe(&serde_json::to_value(&e720_hs2).unwrap(), Some(12))["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("不支持该热缩管"))
    );

    // E500 series (PT-P700 0x67) accepts HS 2:1 + HS 3:1; H500 series (PT-H500 0x64) rejects HS 3:1.
    no_cut(&models::brother::E500, 0x17, 14)
        .validate_for_status(&model_status(0x67, 0x17, 11, 0x70), 11)
        .unwrap();
    assert!(
        no_cut(&models::brother::H500, 0x17, 14)
            .validate_for_status(&model_status(0x64, 0x17, 11, 0x70), 11)
            .is_err()
    );
}
