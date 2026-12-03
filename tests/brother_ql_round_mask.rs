//! Integration tests for S-08: Brother QL & QL2 circular outer-boundary and `58dia` 22 mm
//! center-hole raster pixel masking, plus non-masking of non-round die-cut labels.

use image::{GrayImage, ImageFormat, Luma, Rgba, RgbaImage};
use label_printer_platform::protocol::{
    brother_ql::{
        self, QL_800, QL_820NWB, QlCompression, QlMedia, QlModel, QlPrintOptions, QlResolution,
    },
    brother_ql2::{
        self, QL_2150NWB, Ql2Compression, Ql2Media, Ql2Model, Ql2PrintOptions, Ql2Resolution,
    },
};
use std::io::Cursor;

fn solid_black_luma_png(w: u32, h: u32) -> Vec<u8> {
    let img = GrayImage::from_pixel(w, h, Luma([0_u8]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

fn solid_black_rgba_png(w: u32, h: u32) -> Vec<u8> {
    let img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 255]));
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

fn decode_packbits(packed: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0;
    while i < packed.len() {
        let ctrl = packed[i] as i8;
        i += 1;
        if ctrl >= 0 {
            let count = (ctrl as usize) + 1;
            out.extend_from_slice(&packed[i..i + count]);
            i += count;
        } else if ctrl != -128 {
            let count = (1 - i32::from(ctrl)) as usize;
            let byte = packed[i];
            i += 1;
            out.resize(out.len() + count, byte);
        }
    }
    assert_eq!(out.len(), expected_len);
    out
}

/// Decodes uncompressed or TIFF-compressed monochrome raster lines (`g 00 <len>` / `Z`) from an
/// encoded QL or QL2 single-page wire buffer starting immediately after `raster_start`.
fn decode_mono_raster_lines(
    page: &[u8],
    raster_start: usize,
    line_bytes: usize,
    tiff: bool,
) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut pos = raster_start;
    let end = page.len() - 1; // exclude trailing 0x1A / 0x0C
    while pos < end {
        match page[pos] {
            0x5A => {
                lines.push(vec![0_u8; line_bytes]);
                pos += 1;
            }
            0x67 => {
                assert_eq!(page[pos + 1], 0x00);
                let len = usize::from(page[pos + 2]);
                let payload = &page[pos + 3..pos + 3 + len];
                if tiff {
                    lines.push(decode_packbits(payload, line_bytes));
                } else {
                    assert_eq!(len, line_bytes);
                    lines.push(payload.to_vec());
                }
                pos += 3 + len;
            }
            other => panic!("unexpected raster opcode 0x{other:02X} at offset {pos}"),
        }
    }
    assert_eq!(pos, end);
    lines
}

fn ql_raster_start(model: &QlModel, options: &QlPrintOptions) -> usize {
    let mut off = model.protocol.invalidate_bytes + 2; // Invalidate + ESC @
    if model.protocol.supports_command_mode_switch {
        off += 4;
    }
    if model.protocol.supports_auto_status_notify_cmd {
        off += 4;
    }
    off += 13 + 4; // ESC i z + ESC i M
    if options.auto_cut {
        off += 4;
    }
    off += 4 + 5; // ESC i K + ESC i d
    if model.protocol.supports_compression {
        off += 2;
    }
    off
}

fn ql2_raster_start(model: &Ql2Model, options: &Ql2PrintOptions) -> usize {
    let mut off = model.protocol.invalidate_bytes + 2; // Invalidate + ESC @
    off += 4 + 4 + 4 + 13 + 4 + 4; // ESC i a, !, p, z, K, M
    if options.auto_cut {
        off += 4;
    }
    off += 6 + 5 + 2 + 13; // ESC i U h, ESC i d, M mode, MONO_COLOR_INFO
    off
}

fn bit_set(lines: &[Vec<u8>], right_margin: u32, x: u32, y: u32) -> bool {
    let pin = right_margin + y;
    let byte = lines[x as usize][(pin / 8) as usize];
    (byte & (0x80 >> (pin % 8))) != 0
}

fn encode_and_decode_ql(
    model: &QlModel,
    media: &QlMedia,
    options: &QlPrintOptions,
    png: &[u8],
) -> Vec<Vec<u8>> {
    let job = brother_ql::encode_job(model, &[png], media, options).unwrap();
    let start = ql_raster_start(model, options);
    decode_mono_raster_lines(
        &job.pages[0],
        start,
        model.line_bytes,
        options.compression == QlCompression::Tiff && model.protocol.supports_compression,
    )
}

fn encode_and_decode_ql2(
    model: &Ql2Model,
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    png: &[u8],
) -> Vec<Vec<u8>> {
    let job = brother_ql2::encode_job(model, &[png], media, options).unwrap();
    let start = ql2_raster_start(model, options);
    decode_mono_raster_lines(&job.pages[0], start, model.line_bytes, true)
}

#[test]
fn s08_ql_round_labels_clear_corners_at_300_and_600_dpi() {
    for (code, rgba) in [("12dia", false), ("12dia", true), ("24dia", false)] {
        let media = brother_ql::find_media(&QL_800, code).unwrap();
        let w = media.printable_length_dots_300.unwrap();
        let h = media.printable_pins;
        let png = if rgba {
            solid_black_rgba_png(w, h)
        } else {
            solid_black_luma_png(w, h)
        };
        let opts = QlPrintOptions::default();
        let lines = encode_and_decode_ql(&QL_800, media, &opts, &png);
        assert_eq!(lines.len(), w as usize);

        // All 4 corners outside the inscribed circle must be cleared to 0.
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert!(
                !bit_set(&lines, media.right_margin_pins, x, y),
                "{code} corner ({x},{y})"
            );
        }
        // Center and interior cardinal points remain printed.
        for (x, y) in [
            (w / 2, h / 2),
            (w / 2, 2),
            (w / 2, h - 3),
            (2, h / 2),
            (w - 3, h / 2),
        ] {
            assert!(
                bit_set(&lines, media.right_margin_pins, x, y),
                "{code} inside ({x},{y})"
            );
        }
    }

    // 300x600 high-resolution mode maintains a true physical circle across the 2:1 raster.
    let m12 = brother_ql::find_media(&QL_820NWB, "12dia").unwrap();
    let w = m12.printable_length_dots_300.unwrap() * 2; // 188 feed dots at 600 dpi
    let h = m12.printable_pins; // 94 cross dots at 300 dpi
    let png = solid_black_luma_png(w, h);
    let opts = QlPrintOptions {
        resolution: QlResolution::HighResolution,
        compression: QlCompression::Tiff,
        ..QlPrintOptions::default()
    };
    let lines = encode_and_decode_ql(&QL_820NWB, m12, &opts, &png);
    assert_eq!(lines.len(), w as usize);
    assert!(!bit_set(&lines, m12.right_margin_pins, 0, 0));
    assert!(!bit_set(&lines, m12.right_margin_pins, 20, 10)); // outside 2:1 ellipse
    assert!(bit_set(&lines, m12.right_margin_pins, w / 2, h / 2));
    assert!(bit_set(&lines, m12.right_margin_pins, 2, h / 2));
    assert!(bit_set(&lines, m12.right_margin_pins, w - 3, h / 2));
    assert!(bit_set(&lines, m12.right_margin_pins, w / 2, 1));
}

#[test]
fn s08_ql_58dia_clears_outer_corners_and_22mm_center_hole_in_300_and_600_dpi() {
    let media = brother_ql::find_media(&QL_820NWB, "58dia").unwrap();

    // 1. Standard 300x300 dpi (both Luma8 and Rgba8 + mirror).
    let w = media.printable_length_dots_300.unwrap(); // 618
    let h = media.printable_pins; // 618
    for (rgba, mirror) in [(false, false), (true, true)] {
        let png = if rgba {
            solid_black_rgba_png(w, h)
        } else {
            solid_black_luma_png(w, h)
        };
        let opts = QlPrintOptions {
            compression: QlCompression::Tiff,
            mirror,
            ..QlPrintOptions::default()
        };
        let lines = encode_and_decode_ql(&QL_820NWB, media, &opts, &png);
        assert_eq!(lines.len(), w as usize);

        // Outer corners cleared.
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert!(!bit_set(&lines, media.right_margin_pins, x, y));
        }
        // Center and inner 22 mm hole (radius ~129.9 dots) cleared.
        for (x, y) in [
            (w / 2, h / 2),
            (w / 2, h / 2 - 125),
            (w / 2, h / 2 + 125),
            (w / 2 - 125, h / 2),
            (w / 2 + 125, h / 2),
        ] {
            assert!(
                !bit_set(&lines, media.right_margin_pins, x, y),
                "58dia hole point ({x},{y}) should be cleared"
            );
        }
        // Printable ring between radius ~130 and 309 remains printed.
        for (x, y) in [
            (w / 2, h / 2 - 135),
            (w / 2, h / 2 + 135),
            (w / 2 - 135, h / 2),
            (w / 2 + 135, h / 2),
            (w / 2, 10),
            (10, h / 2),
        ] {
            assert!(
                bit_set(&lines, media.right_margin_pins, x, y),
                "58dia printable ring ({x},{y}) should remain set"
            );
        }
    }

    // 2. High-resolution 300x600 dpi (1236 x 618; 22 mm hole radius = 259.8 feed x 129.9 cross).
    let w600 = w * 2;
    let png600 = solid_black_luma_png(w600, h);
    let opts600 = QlPrintOptions {
        resolution: QlResolution::HighResolution,
        compression: QlCompression::Tiff,
        ..QlPrintOptions::default()
    };
    let lines600 = encode_and_decode_ql(&QL_820NWB, media, &opts600, &png600);
    assert_eq!(lines600.len(), w600 as usize);
    assert!(!bit_set(&lines600, media.right_margin_pins, 0, 0));
    assert!(!bit_set(
        &lines600,
        media.right_margin_pins,
        w600 / 2,
        h / 2
    ));
    assert!(!bit_set(
        &lines600,
        media.right_margin_pins,
        w600 / 2 - 250,
        h / 2
    ));
    assert!(bit_set(
        &lines600,
        media.right_margin_pins,
        w600 / 2 - 270,
        h / 2
    ));
    assert!(!bit_set(
        &lines600,
        media.right_margin_pins,
        w600 / 2,
        h / 2 - 125
    ));
    assert!(bit_set(
        &lines600,
        media.right_margin_pins,
        w600 / 2,
        h / 2 - 135
    ));
}

#[test]
fn s08_ql2_round_labels_mask_corners_and_non_round_labels_are_not_masked() {
    // QL2 round labels (12dia, 24dia) clear corners at 300 dpi and 600 dpi.
    for (code, res) in [
        ("12dia", Ql2Resolution::Standard),
        ("24dia", Ql2Resolution::Standard),
        ("12dia", Ql2Resolution::HighResolution),
    ] {
        let media = brother_ql2::find_media(&QL_2150NWB, code).unwrap();
        let scale = if res == Ql2Resolution::HighResolution {
            2
        } else {
            1
        };
        let w = media.printable_length_dots_300.unwrap() * scale;
        let h = media.printable_pins;
        let png = solid_black_rgba_png(w, h);
        let opts = Ql2PrintOptions {
            resolution: res,
            compression: Ql2Compression::Tiff,
            ..Ql2PrintOptions::default_for(&QL_2150NWB)
        };
        let lines = encode_and_decode_ql2(&QL_2150NWB, media, &opts, &png);
        assert_eq!(lines.len(), w as usize);
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            assert!(
                !bit_set(&lines, media.right_margin_pins, x, y),
                "ql2 {code} ({x},{y})"
            );
        }
        assert!(bit_set(&lines, media.right_margin_pins, w / 2, h / 2));
        assert!(bit_set(&lines, media.right_margin_pins, w / 2, 2));
        assert!(bit_set(&lines, media.right_margin_pins, 2, h / 2));

        // Mode 9 encoding on masked round label also succeeds cleanly.
        let m9_opts = Ql2PrintOptions {
            compression: Ql2Compression::Mode9,
            ..opts
        };
        assert!(brother_ql2::encode_job(&QL_2150NWB, &[&png], media, &m9_opts).is_ok());
    }

    // Non-round die-cut labels (QL rectangular + QL2 specialty shapes) are NOT masked,
    // matching official print-time behavior.
    let ql_rect = brother_ql::find_media(&QL_800, "23x23").unwrap();
    let w = ql_rect.printable_length_dots_300.unwrap();
    let h = ql_rect.printable_pins;
    let png = solid_black_luma_png(w, h);
    let ql_lines = encode_and_decode_ql(&QL_800, ql_rect, &QlPrintOptions::default(), &png);
    for (x, y) in [
        (0, 0),
        (w - 1, 0),
        (0, h - 1),
        (w - 1, h - 1),
        (w / 2, h / 2),
    ] {
        assert!(bit_set(&ql_lines, ql_rect.right_margin_pins, x, y));
    }

    for code in ["57x26pricetag", "30x18glasses", "47x71selfexpiring"] {
        let media = brother_ql2::find_media(&QL_2150NWB, code).unwrap();
        let w = media.printable_length_dots_300.unwrap();
        let h = media.printable_pins;
        let png = solid_black_luma_png(w, h);
        let opts = Ql2PrintOptions {
            compression: Ql2Compression::Tiff,
            ..Ql2PrintOptions::default_for(&QL_2150NWB)
        };
        let lines = encode_and_decode_ql2(&QL_2150NWB, media, &opts, &png);
        for (x, y) in [
            (0, 0),
            (w - 1, 0),
            (0, h - 1),
            (w - 1, h - 1),
            (w / 2, h / 2),
        ] {
            assert!(
                bit_set(&lines, media.right_margin_pins, x, y),
                "ql2 non-round {code} ({x},{y}) must remain unmasked"
            );
        }
    }
}
