//! Verification tests for MaxiCode (ISO/IEC 16023) and MicroPDF417 (ISO/IEC 24728:2006).
//!
//! - MaxiCode is verified end-to-end against third-party `rxing` (`MaxiCodeReader` with
//!   `TryHarder=true` geometric bullseye detector and platform `decode()`).
//! - MicroPDF417 has no third-party decoder in this workspace (`无第三方读码器验证`) and is
//!   verified across all 34 ISO/IEC 24728 variants using an independent test decoder checking RAPs,
//!   codeword clusters, GF(929) Reed-Solomon syndromes, and high-level compaction decoding.

use super::{
    BarcodeInput, decode, generate_detailed,
    maxicode::encode_maxicode_codewords_for_test,
    micropdf417::{CENTER_RAP, SIDE_RAP, VARIANTS, encode_micropdf417},
};
use image::ImageReader;
use rxing::{
    BinaryBitmap, DecodeHints, Luma8LuminanceSource, Reader,
    common::HybridBinarizer,
    maxicode::MaxiCodeReader,
    pdf417::pdf_417_common::{CODEWORD_TABLE, SYMBOL_TABLE, getCodeword},
};
use std::io::Cursor;

fn decode_png_expect(png: &[u8], expected_symbology: &str, expected_text: &str) {
    let res = decode(png).expect("decode should succeed");
    let list = res["results"].as_array().expect("results array");
    assert!(
        list.iter()
            .any(|r| r["symbology"] == expected_symbology && r["text"] == expected_text),
        "expected ({expected_symbology}, {expected_text:?}), got {res}"
    );
}

#[test]
fn maxicode_roundtrips_modes_2_3_4_5_via_rxing_detector() {
    let carrier_sec = "[)><RS>01<GS>961Z12345678<GS>UPSN<GS>06X610<GS>159<GS>1234567<GS>1/1<GS><GS>Y<GS>634 ALPHA DR<GS>PITTSBURGH<GS>PA<RS><EOT>";
    let expected_mode2 = "[)>\x1e01\x1d9699999\x1d840\x1d001\x1d1Z12345678\x1dUPSN\x1d06X610\x1d159\x1d1234567\x1d1/1\x1d\x1dY\x1d634 ALPHA DR\x1dPITTSBURGH\x1dPA\x1e\x04";
    let expected_mode3 = "[)>\x1e01\x1d96M5V3L9\x1d124\x1d002\x1d1Z12345678\x1dUPSN\x1d06X610\x1d159\x1d1234567\x1d1/1\x1d\x1dY\x1d634 ALPHA DR\x1dPITTSBURGH\x1dPA\x1e\x04";
    // Mode 4 exercises Sets A, B, C, D, E, 9-digit NS compaction, and trailing Set D char (LATCHA + PAD).
    let mode4_text = "ORDER-123456789-mix_Case!Äöü\nEND-ÿ";
    let mode5_text = "MODE5-ENHANCED-EC-987654321-TEST";

    let expected_mode2_zero = "[)>\x1e01\x1d9600123\x1d840\x1d001\x1d1Z12345678\x1dUPSN\x1d06X610\x1d159\x1d1234567\x1d1/1\x1d\x1dY\x1d634 ALPHA DR\x1dPITTSBURGH\x1dPA\x1e\x04";
    let expected_mode3_short = "[)>\x1e01\x1d96M5V   \x1d124\x1d002\x1d1Z12345678\x1dUPSN\x1d06X610\x1d159\x1d1234567\x1d1/1\x1d\x1dY\x1d634 ALPHA DR\x1dPITTSBURGH\x1dPA\x1e\x04";

    let cases = [
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: carrier_sec.into(),
                scale: Some(3),
                maxicode_mode: Some(2),
                maxicode_postal: Some("99999".into()),
                maxicode_country: Some("840".into()),
                maxicode_service: Some("001".into()),
                ..Default::default()
            },
            expected_mode2,
        ),
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: carrier_sec.into(),
                scale: Some(3),
                maxicode_mode: Some(2),
                maxicode_postal: Some("00123".into()),
                maxicode_country: Some("840".into()),
                maxicode_service: Some("001".into()),
                ..Default::default()
            },
            expected_mode2_zero,
        ),
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: expected_mode2.into(),
                scale: Some(3),
                maxicode_mode: Some(2),
                ..Default::default()
            },
            expected_mode2,
        ),
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: carrier_sec.into(),
                scale: Some(3),
                maxicode_mode: Some(3),
                maxicode_postal: Some("M5V3L9".into()),
                maxicode_country: Some("124".into()),
                maxicode_service: Some("002".into()),
                ..Default::default()
            },
            expected_mode3,
        ),
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: carrier_sec.into(),
                scale: Some(3),
                maxicode_mode: Some(3),
                maxicode_postal: Some("M5V".into()),
                maxicode_country: Some("124".into()),
                maxicode_service: Some("002".into()),
                ..Default::default()
            },
            expected_mode3_short,
        ),
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: mode4_text.into(),
                scale: Some(3),
                maxicode_mode: Some(4),
                ..Default::default()
            },
            mode4_text,
        ),
        (
            BarcodeInput {
                symbology: "MAXICODE".into(),
                text: mode5_text.into(),
                dpi: Some(300),
                narrow_bar_mm: Some(0.88),
                maxicode_mode: Some(5),
                ..Default::default()
            },
            mode5_text,
        ),
    ];

    for (input, expected) in cases {
        let generated = generate_detailed(&input).expect("MaxiCode generation failed");
        decode_png_expect(&generated.png, "MAXICODE", expected);

        let gray = ImageReader::new(Cursor::new(&generated.png))
            .with_guessed_format()
            .unwrap()
            .decode()
            .unwrap()
            .to_luma8();
        let (w, h) = gray.dimensions();
        let src = Luma8LuminanceSource::new(gray.into_raw(), w, h).unwrap();
        let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(src));
        let hard_hints = DecodeHints {
            TryHarder: Some(true),
            ..Default::default()
        };
        let detected = MaxiCodeReader::default()
            .decode_with_hints(&mut bitmap, &hard_hints)
            .expect("MaxiCode TryHarder detector failed");
        assert_eq!(detected.getText(), expected);
    }

    // Verify ISO/IEC 16023 codeword structure & max capacities directly (Mode 4: 93, Mode 5: 77).
    let cw4_max = encode_maxicode_codewords_for_test(&"A".repeat(93), 4, None, None, None).unwrap();
    assert_eq!(cw4_max[0], 4);
    assert!(encode_maxicode_codewords_for_test(&"A".repeat(94), 4, None, None, None).is_err());
    let cw5_max = encode_maxicode_codewords_for_test(&"A".repeat(77), 5, None, None, None).unwrap();
    assert_eq!(cw5_max[0], 5);
    assert!(encode_maxicode_codewords_for_test(&"A".repeat(78), 5, None, None, None).is_err());

    for bad in [
        BarcodeInput {
            symbology: "MAXICODE".into(),
            text: "PLAIN".into(),
            maxicode_mode: Some(2),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MAXICODE".into(),
            text: "PLAIN".into(),
            maxicode_mode: Some(2),
            maxicode_postal: Some("ABC12".into()),
            maxicode_country: Some("840".into()),
            maxicode_service: Some("001".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MAXICODE".into(),
            text: "PLAIN".into(),
            maxicode_mode: Some(4),
            maxicode_postal: Some("99999".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MAXICODE".into(),
            text: "中文不可编码".into(),
            maxicode_mode: Some(4),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MAXICODE".into(),
            text: "ABC".into(),
            dpi: Some(300),
            narrow_bar_mm: Some(0.3),
            ..Default::default()
        },
    ] {
        assert!(generate_detailed(&bad).is_err());
    }
}

/// Independent minimal MicroPDF417 test decoder (ISO/IEC 24728:2006).
fn decode_micropdf417_image(img: &image::GrayImage, scale: u32) -> (usize, usize, String) {
    let (w, h) = img.dimensions();
    let quiet = scale;
    let row_h = scale * 2;
    let row_w = ((w - 2 * quiet) / scale) as usize;
    let rows = ((h - 2 * quiet) / row_h) as usize;
    let cols = match row_w {
        38 => 1,
        55 => 2,
        82 => 3,
        99 => 4,
        other => panic!("unexpected MicroPDF417 row width {other}"),
    };
    let read_bits = |r: usize, start_mod: usize, count: usize| -> u32 {
        let py = quiet + (r as u32) * row_h + row_h / 2;
        let mut val = 0u32;
        for m in 0..count {
            let px = quiet + ((start_mod + m) as u32) * scale + scale / 2;
            let dark = img.get_pixel(px, py).0[0] < 128;
            val = (val << 1) | u32::from(dark);
        }
        val
    };

    let l0 = SIDE_RAP
        .iter()
        .position(|&p| u32::from(p) == read_bits(0, 0, 10))
        .unwrap()
        + 1;
    let r0 = SIDE_RAP
        .iter()
        .position(|&p| u32::from(p) == read_bits(0, row_w - 11, 10))
        .unwrap()
        + 1;
    let c0 = if cols >= 3 {
        let c_off = if cols == 3 { 10 + 17 } else { 10 + 34 };
        CENTER_RAP
            .iter()
            .position(|&p| u32::from(p) == read_bits(0, c_off, 10))
            .unwrap()
            + 1
    } else {
        0
    };
    let variant = VARIANTS
        .iter()
        .copied()
        .find(|v| {
            v.cols == cols
                && v.rows == rows
                && v.left_rap == l0
                && v.center_rap == c0
                && v.right_rap == r0
        })
        .expect("RAPs must uniquely identify an ISO MicroPDF417 variant");

    let mut all_cw = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let exp_l = ((variant.left_rap - 1 + r) % 52) + 1;
        let exp_r = ((variant.right_rap - 1 + r) % 52) + 1;
        assert_eq!(read_bits(r, 0, 10), u32::from(SIDE_RAP[exp_l - 1]));
        assert_eq!(read_bits(r, row_w - 11, 10), u32::from(SIDE_RAP[exp_r - 1]));
        assert_eq!(read_bits(r, row_w - 1, 1), 1, "missing final stop bar");

        let exp_cluster = (exp_l - 1) % 3;
        let offsets: &[usize] = match cols {
            1 => &[10],
            2 => &[10, 27],
            3 => {
                let exp_c = ((variant.center_rap - 1 + r) % 52) + 1;
                assert_eq!(read_bits(r, 27, 10), u32::from(CENTER_RAP[exp_c - 1]));
                &[10, 37, 54]
            }
            4 => {
                let exp_c = ((variant.center_rap - 1 + r) % 52) + 1;
                assert_eq!(read_bits(r, 44, 10), u32::from(CENTER_RAP[exp_c - 1]));
                &[10, 27, 54, 71]
            }
            _ => unreachable!(),
        };
        for &off in offsets {
            let pat = read_bits(r, off, 17);
            let pos = SYMBOL_TABLE
                .binary_search(&pat)
                .expect("valid 17-bit PDF417 pattern");
            let entry = (CODEWORD_TABLE[pos] - 1) as usize;
            assert_eq!(entry / 929, exp_cluster, "cluster mismatch on row {r}");
            let cw = getCodeword(pat);
            assert!(cw >= 0);
            all_cw.push(cw as u16);
        }
    }

    // Verify all GF(929) Reed-Solomon syndromes: C(3^i) == 0 (mod 929) for i = 1..=ec_cw.
    let mut root = 1u32;
    for i in 1..=variant.ec_cw {
        root = (root * 3) % 929;
        let mut eval = 0u32;
        for &cw in &all_cw {
            eval = (eval * root + u32::from(cw)) % 929;
        }
        assert_eq!(eval, 0, "GF(929) syndrome S_{i} non-zero");
    }

    // Decode high-level compaction back to text.
    let data = &all_cw[..variant.data_capacity()];
    let mut utf8 = false;
    let mut raw_bytes: Vec<u8> = Vec::new();
    let mut mode = 900u16;
    let mut idx = 0usize;
    while idx < data.len() {
        let cw = data[idx];
        idx += 1;
        match cw {
            927 => {
                if data[idx] == 26 {
                    utf8 = true;
                }
                idx += 1;
            }
            900 | 901 | 902 | 924 => mode = cw,
            _ => {
                idx -= 1;
                match mode {
                    900 => {
                        let start = idx;
                        while idx < data.len() && data[idx] < 900 {
                            idx += 1;
                        }
                        decode_pdf_text(&data[start..idx], &mut raw_bytes);
                    }
                    901 | 924 => {
                        let start = idx;
                        while idx < data.len() && data[idx] < 900 {
                            idx += 1;
                        }
                        let seg = &data[start..idx];
                        let mut k = 0;
                        // ISO/IEC 15438 §5.4.3: 924 encodes exact multiples of 6 bytes (5-cw blocks
                        // until end); 901 encodes non-multiples of 6 (only unpack a 5-cw block when
                        // at least 1 codeword remains after it, so trailing 1..5 codewords decode as
                        // literal bytes).
                        while (mode == 924 && k + 5 <= seg.len())
                            || (mode == 901 && k + 6 <= seg.len())
                        {
                            let mut val = 0u64;
                            for &c in &seg[k..k + 5] {
                                val = val * 900 + u64::from(c);
                            }
                            let mut six = [0u8; 6];
                            for slot in six.iter_mut().rev() {
                                *slot = (val & 0xFF) as u8;
                                val >>= 8;
                            }
                            raw_bytes.extend(six);
                            k += 5;
                        }
                        for &c in &seg[k..] {
                            raw_bytes.push(c as u8);
                        }
                    }
                    902 => {
                        let start = idx;
                        while idx < data.len() && data[idx] < 900 {
                            idx += 1;
                        }
                        for chunk in data[start..idx].chunks(15) {
                            let mut dec = vec![0u32];
                            for &c in chunk {
                                let mut carry = u32::from(c);
                                for d in dec.iter_mut() {
                                    let v = *d * 900 + carry;
                                    *d = v % 10;
                                    carry = v / 10;
                                }
                                while carry > 0 {
                                    dec.push(carry % 10);
                                    carry /= 10;
                                }
                            }
                            dec.reverse();
                            assert_eq!(dec[0], 1);
                            for &d in &dec[1..] {
                                raw_bytes.push(b'0' + d as u8);
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
    let decoded = if utf8 {
        String::from_utf8(raw_bytes).expect("valid UTF-8")
    } else {
        raw_bytes.into_iter().map(char::from).collect()
    };
    (cols, rows, decoded)
}

fn decode_pdf_text(cws: &[u16], out: &mut Vec<u8>) {
    const MIXED: &[u8; 25] = b"0123456789&\r\t,:#-.$/+%*=^";
    const PUNCT: &[u8; 29] = b";<>@[\\]_`~!\r\t,:\n-.$/\"|*()?{}'";
    let mut sub = 0u8;
    let mut shift: Option<u8> = None;
    for &cw in cws {
        for v in [cw / 30, cw % 30] {
            let active = shift.take().unwrap_or(sub);
            match active {
                0 => match v {
                    0..=25 => out.push(b'A' + v as u8),
                    26 => out.push(b' '),
                    27 => sub = 1,
                    28 => sub = 2,
                    29 => shift = Some(3),
                    _ => {}
                },
                1 => match v {
                    0..=25 => out.push(b'a' + v as u8),
                    26 => out.push(b' '),
                    27 => shift = Some(0),
                    28 => sub = 2,
                    29 => shift = Some(3),
                    _ => {}
                },
                2 => match v {
                    0..=24 => out.push(MIXED[v as usize]),
                    25 => sub = 3,
                    26 => out.push(b' '),
                    27 => sub = 1,
                    28 => sub = 0,
                    29 => shift = Some(3),
                    _ => {}
                },
                3 => match v {
                    0..=28 => out.push(PUNCT[v as usize]),
                    29 => sub = 0,
                    _ => {}
                },
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn micropdf417_verifies_all_34_variants_and_compaction_modes() {
    for v in VARIANTS {
        let text = if v.data_capacity() <= 8 {
            "AB12"
        } else {
            "MicroPDF-417"
        };
        let (img, sym_h) = encode_micropdf417(text, Some(v.cols), Some(v.rows), 2)
            .unwrap_or_else(|e| panic!("MicroPDF417 {}x{} failed: {e}", v.cols, v.rows));
        assert_eq!(sym_h, v.rows as u32 * 4);
        let (dc, dr, decoded) = decode_micropdf417_image(&img, 2);
        assert_eq!((dc, dr, decoded.as_str()), (v.cols, v.rows, text));
    }

    // Cover Text, Numeric (>=13 digits), mixed Text+Numeric, Byte 901 (5 & 11 bytes),
    // Byte 924 (6 & 12 bytes), UTF-8 ECI, and ISO/IEC 24728 max capacities (4x44).
    let bin5 = "\u{00e9}\u{00fc}\u{00f1}\u{00df}\u{00e0}";
    let bin6 = "\u{00e9}\u{00fc}\u{00f1}\u{00df}\u{00e0}\u{00e1}";
    let bin11 = format!("{bin6}{bin5}");
    let bin12 = format!("{bin6}{bin6}");
    let max_alpha = "A".repeat(250);
    let max_digits = "9".repeat(366);
    let max_bytes = "\u{00e9}".repeat(150);

    for text in [
        "Hello, MicroPDF417! [test@2026]",
        "AB1234567890123",
        "0123456789012345678901234567890123456789012345",
        "标签管理-MicroPDF417-中文",
        "A\u{00e9}\u{00fc}B\u{00f1}C\u{00df}D",
        bin5,
        bin6,
        bin11.as_str(),
        bin12.as_str(),
        max_alpha.as_str(),
        max_digits.as_str(),
        max_bytes.as_str(),
    ] {
        let (img, _) = encode_micropdf417(text, None, None, 2)
            .unwrap_or_else(|e| panic!("MicroPDF417 auto failed for len {}: {e}", text.len()));
        let (_, _, decoded) = decode_micropdf417_image(&img, 2);
        assert_eq!(decoded, text);
    }
    assert!(encode_micropdf417(&"A".repeat(253), None, None, 2).is_err());

    for bad in [
        BarcodeInput {
            symbology: "MICRO_PDF_417".into(),
            text: "ABC".into(),
            pdf417_cols: Some(2),
            pdf417_rows: Some(10),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_PDF_417".into(),
            text: "ABC".into(),
            pdf417_cols: Some(5),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_PDF_417".into(),
            text: "ABC".into(),
            pdf417_ec_level: Some(2),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_PDF_417".into(),
            text: "ABC".into(),
            pdf417_compact: Some(true),
            ..Default::default()
        },
    ] {
        assert!(generate_detailed(&bad).is_err());
    }
}
