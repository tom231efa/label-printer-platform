//! Verification tests for QR-family in-house encoders: Micro QR, rMQR, and QR Code Model 1.
//!
//! - Micro QR: ISO/IEC 18004:2015 Annex I.3 reference vector check + third-party `rxing` roundtrip.
//! - rMQR: all 32 ISO/IEC 23941:2022 sizes under M and H EC + charsets roundtrip via `rxing`.
//! - QR Code Model 1: single-block versions (V1–V7) roundtrip via `rxing`, plus all 14 versions
//!   and V14-L capacities verified via an independent ISO/IEC 18004:2000 Annex M test decoder
//!   (needed because `rxing 0.9.4` omits sequential non-interleaved block decoding for Model 1).

use super::{
    BarcodeInput, decode, generate_detailed,
    micro_qr::encode_micro_qr_matrix,
    qr_common::{bch_encode, qr_mask_bit},
    qr_model1::{encode_qr_model1_matrix, model1_ec_spec_for_test},
    rmqr::RMQR_VERSIONS,
};
use rxing::common::reedsolomon::{PredefinedGenericGF, ReedSolomonDecoder};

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
fn micro_qr_matches_iso_18004_annex_i3_example_and_roundtrips_via_rxing() {
    // ISO/IEC 18004:2015 Annex I.3 normative example: "01234567" in M2-L.
    // Expected data codewords: [0x40, 0x18, 0xAC, 0xC3, 0x00]
    // Expected EC codewords:   [0x86, 0x0D, 0x22, 0xAE, 0x30]
    let mat = encode_micro_qr_matrix("01234567", Some(2), Some("L")).unwrap();
    assert_eq!((mat.width, mat.height), (13, 13));

    // Independently read 15-bit format info from (1..=8, 8) and (8, 7..=1).
    let mut raw_fmt = 0u32;
    for x in 1..=8 {
        raw_fmt = (raw_fmt << 1) | u32::from(mat.get(x, 8));
    }
    for y in (1..=7).rev() {
        raw_fmt = (raw_fmt << 1) | u32::from(mat.get(8, y));
    }
    let unmasked_fmt = raw_fmt ^ 0x4445;
    let symbol_num = unmasked_fmt >> 12;
    let mask = ((unmasked_fmt >> 10) & 0x3) as u8;
    assert_eq!(symbol_num, 1, "expected M2-L symbol number 1");
    assert_eq!(
        bch_encode((symbol_num << 2) | u32::from(mask), 10, 0x537),
        unmasked_fmt,
        "Micro QR format BCH parity mismatch"
    );

    // Independently unmask and extract the 10 codewords (5 data + 5 EC).
    const MASK_MAP: [u8; 4] = [1, 4, 6, 7];
    let qr_mask = MASK_MAP[mask as usize];
    let mut bits = Vec::new();
    let mut upward = true;
    let mut x = mat.width - 1;
    while x > 0 {
        for row in 0..mat.height {
            let y = if upward { mat.height - 1 - row } else { row };
            for col in 0..2 {
                let xx = x - col;
                if !mat.is_func(xx, y) {
                    let b = mat.get(xx, y) ^ qr_mask_bit(qr_mask, xx, y);
                    bits.push(b);
                }
            }
        }
        upward = !upward;
        x = x.saturating_sub(2);
    }
    let cws: Vec<u8> = bits
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| chunk.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b)))
        .collect();
    assert_eq!(&cws[..5], &[0x40, 0x18, 0xAC, 0xC3, 0x00]);
    assert_eq!(&cws[5..], &[0x86, 0x0D, 0x22, 0xAE, 0x30]);

    // End-to-end third-party `rxing` roundtrip across M1..M4, final-nibble boundaries, and modes.
    let max_m4_digits = "9".repeat(35);
    let cases = [
        ("123", Some(1), None),
        ("12345", Some(1), None),
        ("01234567", Some(2), Some("L")),
        ("123456", Some(2), Some("M")),
        ("AB123", Some(2), Some("L")),
        ("HELLO WORLD", Some(3), Some("L")),
        ("12345678901234567890123", Some(3), Some("L")),
        ("abcdefghi", Some(3), Some("L")),
        ("MICRO-QR", Some(3), Some("M")),
        ("abcdefg", Some(3), Some("M")),
        ("Micro QR 2026!", Some(4), Some("L")),
        (max_m4_digits.as_str(), Some(4), Some("L")),
        ("12345678901234567890", Some(4), Some("M")),
        ("Q-LEVEL", Some(4), Some("Q")),
        ("漢字", Some(4), Some("L")),
        ("中文测试", Some(4), Some("L")),
        ("AUTO-TEST-99", None, None),
    ];
    for (text, version, ec) in cases {
        let generated = generate_detailed(&BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: text.into(),
            scale: Some(4),
            qr_version: version,
            qr_ec_level: ec.map(str::to_owned),
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("Micro QR failed for ({text:?}, {version:?}, {ec:?}): {e}"));
        decode_png_expect(&generated.png, "MICRO_QR_CODE", text);
    }

    // Reject invalid Micro QR options and overflow cleanly.
    for bad in [
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "123".into(),
            qr_version: Some(1),
            qr_ec_level: Some("L".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "123456".into(),
            qr_version: Some(1),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "ABC".into(),
            qr_version: Some(1),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "123".into(),
            qr_version: Some(2),
            qr_ec_level: Some("Q".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "123".into(),
            qr_ec_level: Some("H".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "123".into(),
            qr_version: Some(5),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "MICRO_QR_CODE".into(),
            text: "9".repeat(36),
            ..Default::default()
        },
    ] {
        assert!(generate_detailed(&bad).is_err(), "expected error");
    }
}

#[test]
fn rmqr_roundtrips_all_32_sizes_and_charsets_via_rxing() {
    // Verify all 32 normative ISO/IEC 23941 sizes under both M and H error correction.
    for spec in RMQR_VERSIONS {
        for (ec, text) in [("M", "RMQR-42"), ("H", "12345")] {
            let generated = generate_detailed(&BarcodeInput {
                symbology: "RMQR_CODE".into(),
                text: text.into(),
                scale: Some(4),
                qr_ec_level: Some(ec.into()),
                rmqr_size: Some(spec.name.into()),
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("rMQR {} ({ec}) failed: {e}", spec.name));
            assert_eq!(generated.width, (spec.width as u32 + 4) * 4);
            assert_eq!(generated.height, (spec.height as u32 + 4) * 4);
            decode_png_expect(&generated.png, "RMQR_CODE", text);
        }
    }

    // Verify auto size selection, Kanji, UTF-8 Chinese, GBK, GB18030, and Shift_JIS roundtrip.
    let charset_cases = [
        ("12345678901234567890", None, "M"),
        ("HELLO-RMQR-2026", Some("ISO-8859-1"), "M"),
        ("café", Some("ISO-8859-1"), "M"),
        ("标签打印测试-2026", Some("UTF-8"), "M"),
        ("标签测试", Some("GBK"), "H"),
        ("标签测试-GB18030", Some("GB18030"), "M"),
        ("日本語テスト", Some("Shift_JIS"), "M"),
        ("日本語ﾃｽﾄ", Some("Shift_JIS"), "M"),
    ];
    for (text, charset, ec) in charset_cases {
        let generated = generate_detailed(&BarcodeInput {
            symbology: "RMQR_CODE".into(),
            text: text.into(),
            scale: Some(4),
            qr_ec_level: Some(ec.into()),
            charset: charset.map(str::to_owned),
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("rMQR charset {charset:?} failed: {e}"));
        decode_png_expect(&generated.png, "RMQR_CODE", text);
    }

    // Reject invalid rMQR size / EC / unmappable charset.
    for bad in [
        BarcodeInput {
            symbology: "RMQR_CODE".into(),
            text: "123".into(),
            qr_ec_level: Some("L".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "RMQR_CODE".into(),
            text: "123".into(),
            rmqr_size: Some("R7x27".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "RMQR_CODE".into(),
            text: "中文".into(),
            charset: Some("ISO-8859-1".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "RMQR_CODE".into(),
            text: "THIS TEXT IS FAR TOO LONG FOR R7X43".into(),
            rmqr_size: Some("R7x43".into()),
            ..Default::default()
        },
    ] {
        assert!(generate_detailed(&bad).is_err());
    }
}

/// Independent minimal ISO/IEC 18004:2000 Annex M decoder for QR Code Model 1 (V1–V14).
fn decode_qr_model1_independent(mat: &super::qr_common::QrMatrix) -> (u32, &'static str, String) {
    let dim = mat.width;
    let version = ((dim - 17) / 4) as u32;
    assert_eq!(dim, 17 + 4 * version as usize);

    // 1. Read both format info copies and verify identical BCH(15,5) with Model 1 mask 0x2825.
    let mut raw1 = 0u32;
    for x in 0..=5 {
        raw1 = (raw1 << 1) | u32::from(mat.get(x, 8));
    }
    raw1 = (raw1 << 1) | u32::from(mat.get(7, 8));
    raw1 = (raw1 << 1) | u32::from(mat.get(8, 8));
    raw1 = (raw1 << 1) | u32::from(mat.get(8, 7));
    for y in (0..=5).rev() {
        raw1 = (raw1 << 1) | u32::from(mat.get(8, y));
    }
    let mut raw2 = 0u32;
    for y in ((dim - 7)..dim).rev() {
        raw2 = (raw2 << 1) | u32::from(mat.get(8, y));
    }
    for x in (dim - 8)..dim {
        raw2 = (raw2 << 1) | u32::from(mat.get(x, 8));
    }
    assert_eq!(raw1, raw2, "Model 1 format info copy mismatch");
    assert!(mat.get(8, dim - 8), "Model 1 fixed dark module missing");
    for i in 8..(dim - 8) {
        let dark = i.is_multiple_of(2);
        assert_eq!(mat.get(i, 6), dark, "horizontal timing mismatch at {i}");
        assert_eq!(mat.get(6, i), dark, "vertical timing mismatch at {i}");
    }

    let unmasked = raw1 ^ 0x2825;
    let data5 = unmasked >> 10;
    assert_eq!(
        bch_encode(data5, 10, 0x537),
        unmasked,
        "Model 1 format BCH mismatch"
    );
    let ec_bits = data5 >> 3;
    let mask = (data5 & 7) as u8;
    let (ec_idx, ec_name) = match ec_bits {
        0b01 => (0, "L"),
        0b00 => (1, "M"),
        0b11 => (2, "Q"),
        0b10 => (3, "H"),
        _ => unreachable!(),
    };

    // 2. Extract unmasked codewords in exact ISO/IEC 18004:2000 Annex M block layout
    // (vertical 2x4 on right 2 cols & left 4 cols, horizontal 4x2 in middle columns).
    let mut codewords = Vec::new();
    let columns = dim / 4 + 3;
    for j in 0..columns {
        if j <= 1 {
            let rows = (dim - 8) / 4;
            for i in 0..rows {
                if j == 0 && i.is_multiple_of(2) && i > 0 && i < rows - 1 {
                    continue; // Right-edge extension block
                }
                let x = (dim - 1) - j * 2;
                let y = (dim - 1) - i * 4;
                let mut byte = 0u8;
                for b in 0..8 {
                    let bx = x - (b % 2);
                    let by = y - (b / 2);
                    let bit = mat.get(bx, by) ^ qr_mask_bit(mask, bx, by);
                    byte = (byte << 1) | u8::from(bit);
                }
                codewords.push(byte);
            }
        } else if columns - j <= 4 {
            let rows = (dim - 16) / 4;
            for i in 0..rows {
                let x = (columns - j - 1) * 2 + 1 + usize::from(columns - j == 4);
                let y = (dim - 1) - 8 - i * 4;
                let mut byte = 0u8;
                for b in 0..8 {
                    let bx = x - (b % 2);
                    let by = y - (b / 2);
                    let bit = mat.get(bx, by) ^ qr_mask_bit(mask, bx, by);
                    byte = (byte << 1) | u8::from(bit);
                }
                codewords.push(byte);
            }
        } else {
            let rows = dim / 2;
            for i in 0..rows {
                if j == 2 && i >= rows - 4 {
                    continue; // Top-right finder & separator
                }
                if i == 0 && !j.is_multiple_of(2) && j + 1 != columns - 4 {
                    continue; // Bottom-edge extension block
                }
                let x = (dim - 1) - 4 - (j - 2) * 4;
                let y = (dim - 1) - i * 2 - usize::from(i >= rows - 3);
                let mut byte = 0u8;
                for b in 0..8 {
                    let bx = x - (b % 4);
                    let by = y - (b / 4);
                    let bit = mat.get(bx, by) ^ qr_mask_bit(mask, bx, by);
                    byte = (byte << 1) | u8::from(bit);
                }
                codewords.push(byte);
            }
        }
    }
    // Corner 2x2 extension pattern occupies the top 4 bits of codeword 0 (prefixed 0000 for RS).
    codewords[0] &= 0x0F;

    // 3. Verify zero-error RS syndromes on every non-interleaved block + zero remainders
    // (ISO/IEC 18004:2000 Annex M: Data block 1..n, then EC block 1..n, then Remainder codewords).
    let (blocks, data_per_block, ec_per_block, remainder) =
        model1_ec_spec_for_test(version, ec_idx);
    let total_data = blocks * data_per_block;
    let total_ec = blocks * ec_per_block;
    assert_eq!(
        codewords.len(),
        total_data + total_ec + remainder,
        "Model 1 V{version}-{ec_name} codeword count mismatch"
    );
    let rs = ReedSolomonDecoder::new(PredefinedGenericGF::QrCodeField256.into());
    let mut data_bytes = Vec::with_capacity(total_data);
    for b in 0..blocks {
        let d_start = b * data_per_block;
        let e_start = total_data + b * ec_per_block;
        let mut orig: Vec<i32> = Vec::with_capacity(data_per_block + ec_per_block);
        orig.extend(
            codewords[d_start..d_start + data_per_block]
                .iter()
                .map(|&v| i32::from(v)),
        );
        orig.extend(
            codewords[e_start..e_start + ec_per_block]
                .iter()
                .map(|&v| i32::from(v)),
        );
        let mut buf = orig.clone();
        rs.decode(&mut buf, ec_per_block as i32)
            .expect("Model 1 RS verification failed");
        assert_eq!(buf, orig, "Model 1 RS block had non-zero syndrome");
        data_bytes.extend(buf[..data_per_block].iter().map(|&v| v as u8));
    }
    for &rem in &codewords[total_data + total_ec..] {
        assert_eq!(rem, 0, "Model 1 remainder codeword must be 0");
    }

    // 5. Decode bitstream (4-bit 0000 leading prefix + Mode 1/2/4/8 segments).
    let mut bit_pos = 0usize;
    let read_bits = |pos: &mut usize, count: usize| -> u32 {
        let mut v = 0u32;
        for _ in 0..count {
            let b = (data_bytes[*pos / 8] >> (7 - (*pos % 8))) & 1;
            v = (v << 1) | u32::from(b);
            *pos += 1;
        }
        v
    };
    assert_eq!(read_bits(&mut bit_pos, 4), 0, "Model 1 0000 prefix missing");
    let cc_table = if version <= 9 {
        [10usize, 9, 8, 8]
    } else {
        [12, 11, 16, 10]
    };
    let mut out = String::new();
    const ALNUM: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    while bit_pos + 4 <= data_bytes.len() * 8 {
        let mode = read_bits(&mut bit_pos, 4);
        match mode {
            0 => break,
            1 => {
                let mut rem = read_bits(&mut bit_pos, cc_table[0]) as usize;
                while rem >= 3 {
                    let v = read_bits(&mut bit_pos, 10);
                    out.push_str(&format!("{v:03}"));
                    rem -= 3;
                }
                if rem == 2 {
                    let v = read_bits(&mut bit_pos, 7);
                    out.push_str(&format!("{v:02}"));
                } else if rem == 1 {
                    let v = read_bits(&mut bit_pos, 4);
                    out.push_str(&format!("{v}"));
                }
            }
            2 => {
                let mut rem = read_bits(&mut bit_pos, cc_table[1]) as usize;
                while rem >= 2 {
                    let v = read_bits(&mut bit_pos, 11) as usize;
                    out.push(ALNUM[v / 45] as char);
                    out.push(ALNUM[v % 45] as char);
                    rem -= 2;
                }
                if rem == 1 {
                    let v = read_bits(&mut bit_pos, 6) as usize;
                    out.push(ALNUM[v] as char);
                }
            }
            4 => {
                let count = read_bits(&mut bit_pos, cc_table[2]) as usize;
                for _ in 0..count {
                    out.push(read_bits(&mut bit_pos, 8) as u8 as char);
                }
            }
            8 => {
                let count = read_bits(&mut bit_pos, cc_table[3]) as usize;
                let mut sjis = Vec::with_capacity(count * 2);
                for _ in 0..count {
                    let v = read_bits(&mut bit_pos, 13);
                    let raw = ((v / 0xC0) << 8) | (v % 0xC0);
                    let assembled = if raw < 0x1F00 {
                        raw + 0x8140
                    } else {
                        raw + 0xC140
                    };
                    sjis.push((assembled >> 8) as u8);
                    sjis.push((assembled & 0xFF) as u8);
                }
                let (decoded, _, _) = encoding_rs::SHIFT_JIS.decode(&sjis);
                out.push_str(&decoded);
            }
            other => panic!("unexpected QR Model 1 mode {other}"),
        }
    }
    (version, ec_name, out)
}

#[test]
fn qr_model1_roundtrips_single_block_via_rxing_and_all_14_versions_via_iso_decoder() {
    // 1. Third-party `rxing` roundtrip across single-block Model 1 versions (V1-V7).
    let rxing_cases = [
        ("1234567890", Some(1), "L"),
        ("MODEL1-V2", Some(2), "M"),
        ("Hello Model 1!", Some(3), "Q"),
        ("QR-M1-H-CHECK", Some(4), "H"),
        ("V5-L-SINGLE-BLOCK-TEST", Some(5), "L"),
        ("V6-L-SINGLE-BLOCK-PAYLOAD-12345", Some(6), "L"),
        ("V7-L-SINGLE-BLOCK-PAYLOAD-ABCDE", Some(7), "L"),
        ("café-18004", Some(2), "L"),
        ("日本語漢字", Some(2), "L"),
    ];
    for (text, version, ec) in rxing_cases {
        let generated = generate_detailed(&BarcodeInput {
            symbology: "QR_CODE_MODEL_1".into(),
            text: text.into(),
            scale: Some(4),
            qr_version: version,
            qr_ec_level: Some(ec.into()),
            ..Default::default()
        })
        .unwrap_or_else(|e| panic!("Model 1 V{version:?}-{ec} failed: {e}"));
        decode_png_expect(&generated.png, "QR_CODE", text);
    }

    // 2. Independent ISO/IEC 18004:2000 Annex M decoder across ALL 14 versions & L/M/Q/H.
    for version in 1..=14u32 {
        for ec in ["L", "M", "Q", "H"] {
            let text = if version == 1 {
                format!("M1V{version}{ec}9")
            } else {
                format!("M1-V{version:02}-{ec}-12345-ok")
            };
            let mat = encode_qr_model1_matrix(&text, Some(version), Some(ec))
                .unwrap_or_else(|e| panic!("Model 1 V{version}-{ec} failed: {e}"));
            let (dv, dec, dtext) = decode_qr_model1_independent(&mat);
            assert_eq!((dv, dec, dtext.as_str()), (version, ec, text.as_str()));
        }
    }

    // 3. Exact ISO Table N.1 V14-L boundary capacities (1167 num / 707 alnum / 486 byte).
    let num_1167 = "9".repeat(1167);
    let mat_num = encode_qr_model1_matrix(&num_1167, Some(14), Some("L")).unwrap();
    assert_eq!(decode_qr_model1_independent(&mat_num).2, num_1167);
    assert!(encode_qr_model1_matrix(&"9".repeat(1168), Some(14), Some("L")).is_err());

    let alnum_707 = "A".repeat(707);
    let mat_alnum = encode_qr_model1_matrix(&alnum_707, Some(14), Some("L")).unwrap();
    assert_eq!(decode_qr_model1_independent(&mat_alnum).2, alnum_707);

    let byte_486 = "a".repeat(486);
    let mat_byte = encode_qr_model1_matrix(&byte_486, Some(14), Some("L")).unwrap();
    assert_eq!(decode_qr_model1_independent(&mat_byte).2, byte_486);

    // 4. Reject invalid options and unsupported non-ISO-8859-1/non-JIS characters.
    assert!(
        generate_detailed(&BarcodeInput {
            symbology: "QR_CODE_MODEL_1".into(),
            text: "ABC".into(),
            qr_version: Some(15),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        generate_detailed(&BarcodeInput {
            symbology: "QR_CODE_MODEL_1".into(),
            text: "ABC".into(),
            charset: Some("UTF-8".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        generate_detailed(&BarcodeInput {
            symbology: "QR_CODE_MODEL_1".into(),
            text: "标签".into(),
            ..Default::default()
        })
        .is_err()
    );
}
