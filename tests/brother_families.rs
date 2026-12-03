//! Byte-level wire verification across all five Brother P-touch protocol families, plus proof
//! that the seven existing networked models remain byte-for-byte identical through the untouched
//! baseline encoder (`src/protocol/brother_encoding.rs`).
//!
//! Expected byte sequences are built independently from the official Brother Raster Command
//! References:
//! - PT-P900 / PT-P900W / PT-P950NW / PT-P910BT Raster Command Reference v1.02
//! - PT-E550W / PT-P750W / PT-P710BT Raster Command Reference v1.02
//! - PT-E310BT / PT-E510 / PT-E560BT Raster Command Reference v1.00
//! - PT-H500 / PT-P700 / PT-E500 Raster Command Reference v1.11
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    models,
    protocol::brother::{
        self, codec_e3e5, codec_h500, codec_p710bt, codec_p910bt,
        options::{PrintOptions, Resolution},
        packbits::{self, Compression},
    },
};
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

/// Proof that all 7 existing networked models (`pt-G-core`) and the 3 new table-rows-only models
/// (`PT-P900`, `PT-E800T`, `PT-E800TK`) produce byte-identical wire streams through the untouched
/// baseline encoder.
#[test]
fn existing_seven_and_new_pt_g_core_models_produce_byte_identical_output() {
    // 560-pin 360 dpi models (PT-P950NW, PT-P900W, PT-P900, PT-D800W, PT-E800W, PT-E850TKW,
    // PT-E800T, PT-E800TK): 12 mm tape = 150 printable pins after 213 skipped pins, 57 lines.
    let img_360 = png(57, 150, &[(0, 0), (56, 149)]);
    let mut expected_360 = vec![0u8; 200];
    expected_360.extend_from_slice(&[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
    expected_360.extend_from_slice(&[0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00]);
    expected_360.extend_from_slice(&57u32.to_le_bytes());
    expected_360.extend_from_slice(&[2, 0]); // Single page on marks_last_page=true -> n9=2.
    expected_360.extend_from_slice(&[0x1b, 0x69, 0x4d, 0x40]);
    expected_360.extend_from_slice(&[0x1b, 0x69, 0x41, 0x01]);
    expected_360.extend_from_slice(&[0x1b, 0x69, 0x4b, 0x0c]); // half_cut=true, chain=false
    expected_360.extend_from_slice(&[0x1b, 0x69, 0x64, 0x0e, 0x00]);
    expected_360.extend_from_slice(&[0x4d, 0x00]);
    for x in 0..57u32 {
        expected_360.extend_from_slice(&[0x47, 70, 0]);
        let line = match x {
            0 => pin_line(70, &[213]),
            56 => pin_line(70, &[213 + 149]),
            _ => vec![0u8; 70],
        };
        expected_360.extend_from_slice(&line);
    }
    expected_360.push(0x1a);

    for model in [
        "PT-P950NW",
        "PT-P900W",
        "PT-P900",
        "PT-D800W",
        "PT-E800W",
        "PT-E850TKW",
        "PT-E800T",
        "PT-E800TK",
    ] {
        let opts = PrintOptions {
            half_cut: true,
            ..opts_for(model)
        };
        let encoded = brother::encode_job(&[&img_360], 12, &opts).unwrap();
        assert_eq!(encoded.pages.len(), 1, "{model}");
        assert_eq!(encoded.pages[0], expected_360, "{model}");
        assert_eq!(encoded.encoded_bytes, expected_360.len(), "{model}");
    }

    // 128-pin 180 dpi models (PT-P750W, PT-E550W) use dedicated `pt-G-e550` with TIFF PackBits
    // (`M 02` + `Z`), matching official Brother apps without touching `brother_encoding.rs`.
    // 12 mm tape = 70 pins after 29 skipped, 31 lines: line 0 has pin 29 (byte 3 bit 2 = 0x04),
    // lines 1..29 are all zero (`0x5A`), line 30 has pin 98 (byte 12 bit 5 = 0x20).
    let img_180 = png(31, 70, &[(0, 0), (30, 69)]);
    let mut expected_180 = vec![0u8; 100];
    expected_180.extend_from_slice(&[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
    expected_180.extend_from_slice(&[0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00]);
    expected_180.extend_from_slice(&31u32.to_le_bytes());
    expected_180.extend_from_slice(&[0, 0]); // marks_last_page=false -> single page n9=0.
    expected_180.extend_from_slice(&[0x1b, 0x69, 0x4d, 0x40]);
    expected_180.extend_from_slice(&[0x1b, 0x69, 0x41, 0x01]);
    expected_180.extend_from_slice(&[0x1b, 0x69, 0x4b, 0x08]);
    expected_180.extend_from_slice(&[0x1b, 0x69, 0x64, 0x0e, 0x00]);
    expected_180.extend_from_slice(&[0x4d, 0x02]);
    // Independent PackBits for line 0 (3x 0x00, 1x 0x04, 12x 0x00):
    // [0xFE, 0x00, 0x00, 0x04, 0xF5, 0x00] (6 bytes).
    expected_180.extend_from_slice(&[0x47, 6, 0, 0xfe, 0x00, 0x00, 0x04, 0xf5, 0x00]);
    // 29 zero lines -> 29x `Z` (0x5A).
    expected_180.extend_from_slice(&[0x5a; 29]);
    // Independent PackBits for line 30 (12x 0x00, 1x 0x20, 3x 0x00):
    // [0xF5, 0x00, 0x00, 0x20, 0xFE, 0x00] (6 bytes).
    expected_180.extend_from_slice(&[0x47, 6, 0, 0xf5, 0x00, 0x00, 0x20, 0xfe, 0x00]);
    expected_180.push(0x1a);

    for model in ["PT-P750W", "PT-E550W"] {
        let encoded = brother::encode_job(&[&img_180], 12, &opts_for(model)).unwrap();
        assert_eq!(encoded.pages.len(), 1, "{model}");
        assert_eq!(encoded.pages[0], expected_180, "{model}");
        assert_eq!(encoded.encoded_bytes, expected_180.len(), "{model}");
    }

    // PT-E800T / PT-E800TK / PT-E850TKW accept PVC tube (12h) with dedicated no-auto-cut rules and
    // reject HighQuality; PT-D800W / PT-E800W reject PVC tube.
    for model in ["PT-E800T", "PT-E800TK", "PT-E850TKW"] {
        let pvc = PrintOptions {
            expected_media_type: Some(0x12),
            auto_cut: false,
            cut_every: 0,
            margin_dots: 28,
            ..opts_for(model)
        };
        assert!(pvc.validate().is_ok(), "{model} must accept valid PVC");
        let hq = PrintOptions {
            resolution: Resolution::HighQuality,
            ..opts_for(model)
        };
        assert!(hq.validate().is_err(), "{model} must reject HighQuality");
    }
    for model in ["PT-D800W", "PT-E800W"] {
        let pvc = PrintOptions {
            expected_media_type: Some(0x12),
            auto_cut: false,
            cut_every: 0,
            margin_dots: 28,
            ..opts_for(model)
        };
        assert!(pvc.validate().is_err(), "{model} must reject PVC");
    }
    // PT-P900 shares PT-P950NW/P900W high-quality and special media support.
    let p900_hq = PrintOptions {
        resolution: Resolution::HighQuality,
        ..opts_for("PT-P900")
    };
    let p950_hq = PrintOptions {
        resolution: Resolution::HighQuality,
        ..opts_for("PT-P950NW")
    };
    let hq_png = png(57, 150, &[(0, 0)]);
    let p900_wire = brother::encode_job(&[&hq_png], 12, &p900_hq).unwrap().pages;
    let p950_wire = brother::encode_job(&[&hq_png], 12, &p950_hq).unwrap().pages;
    assert_eq!(p900_wire, p950_wire);
    assert!(
        p900_wire[0]
            .windows(5)
            .any(|w| w == [0x1b, 0x69, 0x7a, 0xc4, 0x00])
    );
}

/// Verifies TIFF PackBits (`M 02`) against the official Raster Command Reference examples
/// (PT-H500 / PT-P700 / PT-E500 v1.11 p.39) plus zero-line (`Z`) and overflow fallback rules.
#[test]
fn tiff_packbits_matches_official_manual_examples_and_fallback_rules() {
    // All-zero line -> None (caller emits single byte 0x5A).
    assert_eq!(packbits::encode_line(&[0u8; 16]), None);
    assert_eq!(packbits::encode_line(&[0u8; 70]), None);

    // Official manual p.39 example: 20x 0x00, 2x 0x22, then 6 distinct bytes.
    let mut manual_28 = vec![0x00u8; 20];
    manual_28.extend_from_slice(&[0x22, 0x22, 0x23, 0xba, 0xbf, 0xa2, 0x22, 0x2b]);
    assert_eq!(
        packbits::encode_line(&manual_28).unwrap(),
        vec![
            0xed, 0x00, 0xff, 0x22, 0x05, 0x23, 0xba, 0xbf, 0xa2, 0x22, 0x2b
        ]
    );

    // 16-byte line with 8x 0x00 + 2x 0x22 + 6 distinct bytes.
    let mut line_16 = vec![0x00u8; 8];
    line_16.extend_from_slice(&[0x22, 0x22, 0x23, 0xba, 0xbf, 0xa2, 0x22, 0x2b]);
    assert_eq!(
        packbits::encode_line(&line_16).unwrap(),
        vec![
            0xf9, 0x00, 0xff, 0x22, 0x05, 0x23, 0xba, 0xbf, 0xa2, 0x22, 0x2b
        ]
    );

    // Incompressible 16-byte line falls back to 17-byte literal block [15, raw...].
    let distinct_16: Vec<u8> = (1u8..=16).collect();
    let mut expected_17 = vec![15u8];
    expected_17.extend_from_slice(&distinct_16);
    assert_eq!(packbits::encode_line(&distinct_16).unwrap(), expected_17);

    // Incompressible >128-byte line splits cleanly into <=128-byte literal blocks.
    let distinct_162: Vec<u8> = (0..162u16).map(|i| ((i * 3 + 1) & 0xff) as u8).collect();
    let packed_162 = packbits::encode_line(&distinct_162).unwrap();
    assert_eq!(packed_162.len(), 164);
    assert_eq!(packed_162[0], 127);
    assert_eq!(packed_162[129], 33);
}

/// `pt-G-p910bt` (`PT-P910BT`): 200B invalidate + `ESC @`, per-page `ESC i a 01` + `ESC i !`,
/// `n9` 0/1/2, `ESC i A`, `ESC i K` bits 0/6/7 cleared, `M 00` / `M 02` + `Z`, `G 46 00`.
#[test]
fn pt_g_p910bt_wire_bytes_and_option_restrictions() {
    let img = png(57, 150, &[(0, 0)]);
    let opts = PrintOptions {
        half_cut: true,
        cut_every: 2,
        ..opts_for("PT-P910BT")
    };
    let job = brother::encode_job(&[&img, &img, &img], 12, &opts).unwrap();
    assert_eq!(job.pages.len(), 3);
    assert_eq!(job.cut_after, vec![false, true, true]);
    assert_eq!(job.half_cut_after, vec![true, true, true]);

    // Page 0: 200B 0x00 + 1B 40 + 40B page control + 57 * 73B raster + 0x0C.
    let p0 = &job.pages[0];
    assert!(p0[..200].iter().all(|&b| b == 0));
    assert_eq!(&p0[200..202], &[0x1b, 0x40]);
    let mut expected_hdr = Vec::new();
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x61, 0x01]);
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x21, 0x00]); // Notify ON
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x7a, 0x84, 0x00, 12, 0x00]);
    expected_hdr.extend_from_slice(&57u32.to_le_bytes());
    expected_hdr.extend_from_slice(&[0x00, 0x00]); // Page 0 -> n9=0
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x4d, 0x40]);
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x41, 0x02]);
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x4b, 0x0c]);
    expected_hdr.extend_from_slice(&[0x1b, 0x69, 0x64, 0x0e, 0x00]);
    expected_hdr.extend_from_slice(&[0x4d, 0x00]);
    assert_eq!(&p0[202..242], expected_hdr.as_slice());
    assert_eq!(&p0[242..245], &[0x47, 70, 0]);
    assert_eq!(&p0[245..315], pin_line(70, &[213]).as_slice());
    assert_eq!(*p0.last().unwrap(), 0x0c);

    // Page 1 (middle): repeats ESC i a 01 + ESC i ! 00, n9=1, ends 0x0C.
    assert_eq!(
        &job.pages[1][..8],
        &[0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x21, 0x00]
    );
    assert_eq!(job.pages[1][19], 1);
    assert_eq!(*job.pages[1].last().unwrap(), 0x0c);
    // Page 2 (last): n9=2, ends 0x1A.
    assert_eq!(job.pages[2][19], 2);
    assert_eq!(*job.pages[2].last().unwrap(), 0x1a);

    // TIFF PackBits + notify_status=false emits 1B 69 21 01, 4D 02, compressed line 0, and 56x 0x5A.
    let single = codec_p910bt::encode_job_with_config(
        &[&img],
        12,
        &opts_for("PT-P910BT"),
        codec_p910bt::WireConfig {
            compression: Compression::Tiff,
            notify_status: false,
        },
    )
    .unwrap();
    let s0 = &single.pages[0];
    assert_eq!(&s0[206..210], &[0x1b, 0x69, 0x21, 0x01]);
    assert_eq!(s0[202 + 19], 2, "single page must set n9=2");
    assert_eq!(&s0[240..242], &[0x4d, 0x02]);
    let packed_first = packbits::encode_line(&pin_line(70, &[213])).unwrap();
    let line0_end = 242 + 3 + packed_first.len();
    assert_eq!(s0[242], 0x47);
    assert_eq!(
        u16::from_le_bytes([s0[243], s0[244]]) as usize,
        packed_first.len()
    );
    assert_eq!(&s0[245..line0_end], packed_first.as_slice());
    assert_eq!(&s0[line0_end..line0_end + 56], &[0x5au8; 56]);
    assert_eq!(s0[line0_end + 56], 0x1a);

    // Continuation cut_first_group splits into 2 initialized sequences and patches cut_every.
    let resumed = brother::encode_job(
        &[&img, &img, &img],
        12,
        &PrintOptions {
            cut_every: 3,
            cut_first_group: Some(1),
            chain: true,
            ..opts_for("PT-P910BT")
        },
    )
    .unwrap();
    assert_eq!(resumed.pages[0][202 + 28], 1);
    assert_eq!(resumed.pages[0][202 + 32], 0x08);
    assert_eq!(*resumed.pages[0].last().unwrap(), 0x1a);
    assert_eq!(&resumed.pages[1][200..202], &[0x1b, 0x40]);
    assert_eq!(resumed.pages[1][202 + 28], 3);
    assert_eq!(resumed.pages[1][202 + 32], 0x00);

    // Unsupported modes and media are refused (Raster Reference v1.02 pp.22, 31, 40).
    for res in [
        Resolution::HighResolution,
        Resolution::HighSpeed,
        Resolution::HighQuality,
    ] {
        let bad = PrintOptions {
            resolution: res,
            ..opts_for("PT-P910BT")
        };
        assert!(bad.validate().is_err(), "{res:?}");
    }
    for kind in [0x11, 0x13, 0x17] {
        let bad = PrintOptions {
            expected_media_type: Some(kind),
            special_tape_no_cut: true,
            auto_cut: false,
            cut_every: 0,
            ..opts_for("PT-P910BT")
        };
        assert!(bad.validate().is_err(), "media 0x{kind:02x}");
    }
}

/// `pt-G-p710bt` (`PT-P710BT`): 100B invalidate + `ESC @`, `ESC i a 01` + `ESC i !`, official
/// manual p.9 `ESC i z` sample bytes, omits `ESC i A` completely, refuses half-cut and `cut_every > 1`.
#[test]
fn pt_g_p710bt_wire_bytes_match_manual_and_omit_esc_i_a() {
    // Official manual p.9 sample: 24 mm tape, 682 (0x02AA) raster lines, 180 dpi.
    let img = png(682, 128, &[(0, 0)]);
    let job = codec_p710bt::encode_job_with_config(
        &[&img],
        24,
        &opts_for("PT-P710BT"),
        codec_p710bt::WireConfig {
            compression: Compression::Tiff,
            notify_status: true,
        },
    )
    .unwrap();
    let p0 = &job.pages[0];
    assert!(p0[..100].iter().all(|&b| b == 0));
    assert_eq!(&p0[100..102], &[0x1b, 0x40]);
    let expected_ctrl: &[u8] = &[
        0x1b, 0x69, 0x61, 0x01, // ESC i a 01
        0x1b, 0x69, 0x21, 0x00, // ESC i ! 00 (Notify)
        0x1b, 0x69, 0x7a, 0x84, 0x00, 0x18, 0x00, 0xaa, 0x02, 0x00, 0x00, 0x00,
        0x00, // Official Ref p.9 ESC i z sample
        0x1b, 0x69, 0x4d, 0x40, // ESC i M 40 (auto cut)
        // NO ESC i A!
        0x1b, 0x69, 0x4b, 0x08, // ESC i K 08 (no chain, bit 2 half-cut=0)
        0x1b, 0x69, 0x64, 0x0e, 0x00, // ESC i d 0E 00 (14 dots)
        0x4d, 0x02, // M 02 (TIFF)
    ];
    assert_eq!(&p0[102..102 + expected_ctrl.len()], expected_ctrl);
    assert!(
        !p0.windows(3).any(|w| w == [0x1b, 0x69, 0x41]),
        "PT-P710BT must never emit ESC i A"
    );

    // Multi-page positions are 0, 1, 1 (marks_last_page=false).
    let small = png(31, 70, &[(0, 0)]);
    let multi = brother::encode_job(&[&small, &small, &small], 12, &opts_for("PT-P710BT")).unwrap();
    assert_eq!(
        [
            multi.pages[0][102 + 19],
            multi.pages[1][19],
            multi.pages[2][19]
        ],
        [0, 1, 1]
    );
    assert_eq!(
        [
            *multi.pages[0].last().unwrap(),
            *multi.pages[1].last().unwrap(),
            *multi.pages[2].last().unwrap()
        ],
        [0x0c, 0x0c, 0x1a]
    );

    // High-resolution 180x360 uses n1=0x84, n2=0x00, ESC i K=0x48 (no 0x09 fine_feed_kind).
    let hi_img = png(60, 70, &[]);
    let hi = brother::encode_job(
        &[&hi_img],
        12,
        &PrintOptions {
            resolution: Resolution::HighResolution,
            margin_dots: 28,
            ..opts_for("PT-P710BT")
        },
    )
    .unwrap();
    assert_eq!(&hi.pages[0][110..115], &[0x1b, 0x69, 0x7a, 0x84, 0x00]);
    assert_eq!(&hi.pages[0][127..131], &[0x1b, 0x69, 0x4b, 0x48]);

    // Refuses half-cut, cut_every > 1, HighSpeed, HighQuality.
    assert!(
        PrintOptions {
            half_cut: true,
            ..opts_for("PT-P710BT")
        }
        .validate()
        .is_err()
    );
    assert!(
        PrintOptions {
            cut_every: 2,
            ..opts_for("PT-P710BT")
        }
        .validate()
        .is_err()
    );
    for res in [Resolution::HighSpeed, Resolution::HighQuality] {
        assert!(
            PrintOptions {
                resolution: res,
                ..opts_for("PT-P710BT")
            }
            .validate()
            .is_err()
        );
    }
}

/// `pt-G-e3e5` (`PT-E310BT`, `PT-E510`, `PT-E560BT`): asserts the exact 57-byte control block from
/// *Raster Command Reference: PT-E310BT / PT-E510 / PT-E560BT* v1.00 pp. 10–11, plus high-res
/// `n2=09h`, HS tubes (including BCD status codes `11h`/`21h`), and PT-E310BT manual-cutter limits.
#[test]
fn pt_g_e3e5_matches_official_manual_sample_bytes_and_enforces_e310bt_limits() {
    // Official manual pp.10–11 verbatim example: 24 mm tape, 682 (0x02AA) lines, single page (n9=2),
    // auto cut=1, half cut ON, chain OFF (0Ch), buffered (ESC i p 01), mono L/C, margin 14, M 02.
    let img = png(682, 128, &[(0, 0)]);
    let opts = PrintOptions {
        half_cut: true,
        ..opts_for("PT-E510")
    };
    let expected_ctrl: &[u8] = &[
        0x1b, 0x69, 0x61, 0x01, // 1. ESC i a 01
        0x1b, 0x69, 0x21, 0x00, // 2. ESC i ! 00 (Notify)
        0x1b, 0x69, 0x7a, 0x84, 0x00, 0x18, 0x00, 0xaa, 0x02, 0x00, 0x00, 0x02,
        0x00, // 3. ESC i z (single page -> n9=02)
        0x1b, 0x69, 0x4d, 0x40, // 4. ESC i M 40 (auto cut)
        0x1b, 0x69, 0x41, 0x01, // 5. ESC i A 01 (cut every 1)
        0x1b, 0x69, 0x4b, 0x0c, // 6. ESC i K 0C (half cut + no chain)
        0x1b, 0x69, 0x70, 0x01, // 7. ESC i p 01 (buffered)
        0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01, // 8. ESC i L 00 01 01
        0x1b, 0x69, 0x43, 0x01, 0xff, 0xff, 0xff, // 9. ESC i C 01 FF FF FF
        0x1b, 0x69, 0x64, 0x0e, 0x00, // 10. ESC i d 0E 00
        0x4d, 0x02, // 11. M 02
    ];
    for model in ["PT-E510", "PT-E560BT"] {
        let model_opts = PrintOptions {
            half_cut: true,
            ..opts_for(model)
        };
        let job = codec_e3e5::encode_job_with_config(
            &[&img],
            24,
            &model_opts,
            codec_e3e5::WireConfig {
                compression: Compression::Tiff,
                notify_status: true,
                concurrent_print: false,
            },
        )
        .unwrap();
        let p0 = &job.pages[0];
        assert!(p0[..200].iter().all(|&b| b == 0), "{model}");
        assert_eq!(&p0[200..202], &[0x1b, 0x40], "{model}");
        assert_eq!(&p0[202..202 + 57], expected_ctrl, "{model}");
    }

    // Concurrent print + Do Not Notify wire switches.
    let small = png(34, 70, &[(0, 0)]);
    let conc = codec_e3e5::encode_job_with_config(
        &[&small],
        12,
        &opts,
        codec_e3e5::WireConfig {
            compression: Compression::None,
            notify_status: false,
            concurrent_print: true,
        },
    )
    .unwrap();
    assert_eq!(&conc.pages[0][206..210], &[0x1b, 0x69, 0x21, 0x01]);
    assert_eq!(&conc.pages[0][235..239], &[0x1b, 0x69, 0x70, 0x00]);
    assert_eq!(&conc.pages[0][257..259], &[0x4d, 0x00]);
    assert_eq!(&conc.pages[0][259..262], &[0x47, 16, 0]);

    // PT-E510 / E560BT high-res 180x360 sets n1=0x86, n2=0x09 and ESC i K bit 6 (0x48).
    let hi_img = png(68, 70, &[]);
    let hi = brother::encode_job(
        &[&hi_img],
        12,
        &PrintOptions {
            resolution: Resolution::HighResolution,
            margin_dots: 28,
            ..opts_for("PT-E560BT")
        },
    )
    .unwrap();
    assert_eq!(&hi.pages[0][210..215], &[0x1b, 0x69, 0x7a, 0x86, 0x09]);
    assert_eq!(&hi.pages[0][231..235], &[0x1b, 0x69, 0x4b, 0x48]);
    // 67 lines is below the 68-dot minimum for 180x360 (Ref p.25).
    assert!(
        brother::encode_job(
            &[&png(67, 70, &[])],
            12,
            &PrintOptions {
                resolution: Resolution::HighResolution,
                margin_dots: 28,
                ..opts_for("PT-E560BT")
            },
        )
        .is_err()
    );

    // HS 3:1 with BCD status code 0x11 (11.2 mm -> 50 pins, 39 skipped) on PT-E310BT & PT-E510.
    let hs_img = png(34, 50, &[(0, 0)]);
    let hs_opts = PrintOptions {
        expected_media_type: Some(0x17),
        special_tape_no_cut: true,
        auto_cut: false,
        cut_every: 0,
        margin_dots: 14,
        ..opts_for("PT-E310BT")
    };
    let hs_job = brother::encode_job(&[&hs_img], 0x11, &hs_opts).unwrap();
    assert_eq!(
        &hs_job.pages[0][210..217],
        &[0x1b, 0x69, 0x7a, 0x86, 0x17, 0x11, 0x00]
    );
    assert_eq!(hs_job.cut_after, vec![false]);

    // PT-E310BT: max 18 mm, no auto-cut, no half-cut, no high-resolution.
    let e310_job = brother::encode_job(&[&small], 12, &opts_for("PT-E310BT")).unwrap();
    assert_eq!(
        &e310_job.pages[0][223..235],
        &[
            0x1b, 0x69, 0x4d, 0x00, // auto cut OFF
            0x1b, 0x69, 0x41, 0x00, // cut every 0
            0x1b, 0x69, 0x4b, 0x08, // half cut OFF, high-res OFF, no chain
        ]
    );
    assert_eq!(e310_job.cut_after, vec![false]);
    assert!(brother::encode_job(&[&png(34, 128, &[])], 24, &opts_for("PT-E310BT")).is_err());
    assert!(
        PrintOptions {
            auto_cut: true,
            cut_every: 1,
            ..opts_for("PT-E310BT")
        }
        .validate()
        .is_err()
    );
    assert!(
        PrintOptions {
            half_cut: true,
            ..opts_for("PT-E310BT")
        }
        .validate()
        .is_err()
    );
    assert!(
        PrintOptions {
            resolution: Resolution::HighResolution,
            margin_dots: 28,
            ..opts_for("PT-E310BT")
        }
        .validate()
        .is_err()
    );

    // Leading short group split on PT-E510 patches ESC i A and ESC i K in sequence 1.
    let split = brother::encode_job(
        &[&small, &small, &small],
        12,
        &PrintOptions {
            cut_every: 3,
            cut_first_group: Some(1),
            chain: true,
            ..opts_for("PT-E510")
        },
    )
    .unwrap();
    assert_eq!(split.pages[0][202 + 28], 1);
    assert_eq!(split.pages[0][202 + 32], 0x08);
    assert_eq!(*split.pages[0].last().unwrap(), 0x1a);
    assert_eq!(&split.pages[1][200..202], &[0x1b, 0x40]);
    assert_eq!(split.pages[1][202 + 28], 3);
}

/// `pt-g-h500` (`PT-H500`, `PT-E500`, `PT-P700`): asserts official manual p.9 `ESC i z` sample
/// bytes, lowercase `g` (`67h`) + 2-byte LE length raster lines, omits `ESC i A` and `ESC i !`.
#[test]
fn pt_g_h500_uses_lowercase_g_matches_manual_sample_and_omits_esc_i_a_and_bang() {
    // Official manual v1.11 p.9 sample: 24 mm tape, 668 (0x029C) lines, auto cut, no chain, M 02.
    let img = png(668, 128, &[(0, 0)]);
    let expected_ctrl: &[u8] = &[
        0x1b, 0x69, 0x61, 0x01, // 1. ESC i a 01
        0x1b, 0x69, 0x7a, 0x84, 0x00, 0x18, 0x00, 0x9c, 0x02, 0x00, 0x00, 0x00,
        0x00, // 2. Official Ref p.9 ESC i z sample
        0x1b, 0x69, 0x4d, 0x40, // 3. ESC i M 40 (auto cut)
        // NO ESC i A, NO ESC i !
        0x1b, 0x69, 0x4b, 0x08, // 4. ESC i K 08 (no chain)
        0x1b, 0x69, 0x64, 0x0e, 0x00, // 5. ESC i d 0E 00
        0x4d, 0x02, // 6. M 02
    ];
    for model in ["PT-H500", "PT-E500", "PT-P700"] {
        let compressed = codec_h500::encode_job_with_config(
            &[&img],
            24,
            &opts_for(model),
            codec_h500::WireConfig {
                compression: Compression::Tiff,
            },
        )
        .unwrap();
        let p0 = &compressed.pages[0];
        assert!(p0[..100].iter().all(|&b| b == 0), "{model}");
        assert_eq!(&p0[100..102], &[0x1b, 0x40], "{model}");
        assert_eq!(&p0[102..102 + 32], expected_ctrl, "{model}");
        // Raster line 0 uses lowercase 'g' (0x67) + 2-byte LE compressed length; remaining 667 are 0x5A.
        let packed = packbits::encode_line(&pin_line(16, &[0])).unwrap();
        let l0 = 134;
        assert_eq!(p0[l0], 0x67, "{model} must emit lowercase g");
        assert_eq!(
            u16::from_le_bytes([p0[l0 + 1], p0[l0 + 2]]) as usize,
            packed.len()
        );
        assert_eq!(&p0[l0 + 3..l0 + 3 + packed.len()], packed.as_slice());
        assert_eq!(
            &p0[l0 + 3 + packed.len()..l0 + 3 + packed.len() + 667],
            &[0x5au8; 667]
        );
        assert_eq!(*p0.last().unwrap(), 0x1a);
        assert!(!p0.windows(3).any(|w| w == [0x1b, 0x69, 0x41]), "{model}");
        assert!(!p0.windows(3).any(|w| w == [0x1b, 0x69, 0x21]), "{model}");

        // Uncompressed emits 67 10 00 <16B> on every raster line.
        let small = png(31, 70, &[(0, 0)]);
        let raw = brother::encode_job(&[&small, &small], 12, &opts_for(model)).unwrap();
        assert_eq!(&raw.pages[0][132..134], &[0x4d, 0x00]);
        assert_eq!(&raw.pages[0][134..137], &[0x67, 16, 0]);
        assert_eq!(&raw.pages[0][137..153], pin_line(16, &[29]).as_slice());
        assert_eq!((raw.pages[0][102 + 15], raw.pages[1][15]), (0, 1));
        assert_eq!(
            (*raw.pages[0].last().unwrap(), *raw.pages[1].last().unwrap()),
            (0x0c, 0x1a)
        );

        // Refuses half-cut, cut_every > 1, HighResolution, HighSpeed, HighQuality.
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
                cut_every: 2,
                ..opts_for(model)
            }
            .validate()
            .is_err()
        );
        for res in [
            Resolution::HighResolution,
            Resolution::HighSpeed,
            Resolution::HighQuality,
        ] {
            assert!(
                PrintOptions {
                    resolution: res,
                    ..opts_for(model)
                }
                .validate()
                .is_err()
            );
        }
    }
}
