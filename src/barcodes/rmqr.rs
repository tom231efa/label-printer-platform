//! Rectangular Micro QR Code (rMQR) encoder implementing ISO/IEC 23941:2022 (all 32 sizes).

use super::qr_common::{
    BitBuffer, QrCharset, QrEcLevel, QrMatrix, QrModeProfile, QrSegment, bch_encode,
    emit_qr_segments, optimize_qr_segments, qr_mask_bit, render_modules_image, rs_encode_gf256,
};
use anyhow::{Result, bail, ensure};
use image::GrayImage;

#[derive(Clone, Copy)]
struct EcGroup {
    ec_per_block: usize,
    b1_count: usize,
    b1_data: usize,
    b2_count: usize,
    b2_data: usize,
}

impl EcGroup {
    const fn total_data_codewords(self) -> usize {
        self.b1_count * self.b1_data + self.b2_count * self.b2_data
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RmqrVersionSpec {
    pub(crate) index: usize, // 0..32 (version number = index + 1)
    pub(crate) name: &'static str,
    pub(crate) height: usize,
    pub(crate) width: usize,
    alignments: &'static [usize],
    cc_bits: [usize; 4], // [Numeric, Alphanumeric, Byte, Kanji]
    ec_m: EcGroup,
    ec_h: EcGroup,
}

const ALIGN_27: &[usize] = &[];
const ALIGN_43: &[usize] = &[21];
const ALIGN_59: &[usize] = &[19, 39];
const ALIGN_77: &[usize] = &[25, 51];
const ALIGN_99: &[usize] = &[23, 49, 75];
const ALIGN_139: &[usize] = &[27, 55, 83, 111];

/// All 32 normative ISO/IEC 23941:2022 rMQR symbol versions (Tables 1, 3, 7, 8).
#[rustfmt::skip]
pub(crate) const RMQR_VERSIONS: [RmqrVersionSpec; 32] = [
    RmqrVersionSpec { index: 0, name: "R7x43", height: 7, width: 43, alignments: ALIGN_43, cc_bits: [4, 3, 3, 2], ec_m: EcGroup { ec_per_block: 7, b1_count: 1, b1_data: 6, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 10, b1_count: 1, b1_data: 3, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 1, name: "R7x59", height: 7, width: 59, alignments: ALIGN_59, cc_bits: [5, 5, 4, 3], ec_m: EcGroup { ec_per_block: 9, b1_count: 1, b1_data: 12, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 14, b1_count: 1, b1_data: 7, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 2, name: "R7x77", height: 7, width: 77, alignments: ALIGN_77, cc_bits: [6, 5, 5, 4], ec_m: EcGroup { ec_per_block: 12, b1_count: 1, b1_data: 20, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 1, b1_data: 10, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 3, name: "R7x99", height: 7, width: 99, alignments: ALIGN_99, cc_bits: [7, 6, 5, 5], ec_m: EcGroup { ec_per_block: 16, b1_count: 1, b1_data: 28, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 30, b1_count: 1, b1_data: 14, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 4, name: "R7x139", height: 7, width: 139, alignments: ALIGN_139, cc_bits: [7, 6, 6, 5], ec_m: EcGroup { ec_per_block: 24, b1_count: 1, b1_data: 44, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 2, b1_data: 12, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 5, name: "R9x43", height: 9, width: 43, alignments: ALIGN_43, cc_bits: [5, 5, 4, 3], ec_m: EcGroup { ec_per_block: 9, b1_count: 1, b1_data: 12, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 14, b1_count: 1, b1_data: 7, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 6, name: "R9x59", height: 9, width: 59, alignments: ALIGN_59, cc_bits: [6, 5, 5, 4], ec_m: EcGroup { ec_per_block: 12, b1_count: 1, b1_data: 21, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 1, b1_data: 11, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 7, name: "R9x77", height: 9, width: 77, alignments: ALIGN_77, cc_bits: [7, 6, 5, 5], ec_m: EcGroup { ec_per_block: 18, b1_count: 1, b1_data: 31, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 16, b1_count: 1, b1_data: 8, b2_count: 1, b2_data: 9 } },
    RmqrVersionSpec { index: 8, name: "R9x99", height: 9, width: 99, alignments: ALIGN_99, cc_bits: [7, 6, 6, 5], ec_m: EcGroup { ec_per_block: 24, b1_count: 1, b1_data: 42, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 2, b1_data: 11, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 9, name: "R9x139", height: 9, width: 139, alignments: ALIGN_139, cc_bits: [8, 7, 6, 6], ec_m: EcGroup { ec_per_block: 18, b1_count: 1, b1_data: 31, b2_count: 1, b2_data: 32 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 3, b1_data: 11, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 10, name: "R11x27", height: 11, width: 27, alignments: ALIGN_27, cc_bits: [4, 4, 3, 2], ec_m: EcGroup { ec_per_block: 8, b1_count: 1, b1_data: 7, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 10, b1_count: 1, b1_data: 5, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 11, name: "R11x43", height: 11, width: 43, alignments: ALIGN_43, cc_bits: [6, 5, 5, 4], ec_m: EcGroup { ec_per_block: 12, b1_count: 1, b1_data: 19, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 20, b1_count: 1, b1_data: 11, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 12, name: "R11x59", height: 11, width: 59, alignments: ALIGN_59, cc_bits: [7, 6, 5, 5], ec_m: EcGroup { ec_per_block: 16, b1_count: 1, b1_data: 31, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 16, b1_count: 1, b1_data: 7, b2_count: 1, b2_data: 8 } },
    RmqrVersionSpec { index: 13, name: "R11x77", height: 11, width: 77, alignments: ALIGN_77, cc_bits: [7, 6, 6, 5], ec_m: EcGroup { ec_per_block: 24, b1_count: 1, b1_data: 43, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 1, b1_data: 11, b2_count: 1, b2_data: 12 } },
    RmqrVersionSpec { index: 14, name: "R11x99", height: 11, width: 99, alignments: ALIGN_99, cc_bits: [8, 7, 6, 6], ec_m: EcGroup { ec_per_block: 16, b1_count: 1, b1_data: 28, b2_count: 1, b2_data: 29 }, ec_h: EcGroup { ec_per_block: 30, b1_count: 1, b1_data: 14, b2_count: 1, b2_data: 15 } },
    RmqrVersionSpec { index: 15, name: "R11x139", height: 11, width: 139, alignments: ALIGN_139, cc_bits: [8, 7, 7, 6], ec_m: EcGroup { ec_per_block: 24, b1_count: 2, b1_data: 42, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 30, b1_count: 3, b1_data: 14, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 16, name: "R13x27", height: 13, width: 27, alignments: ALIGN_27, cc_bits: [5, 5, 4, 3], ec_m: EcGroup { ec_per_block: 9, b1_count: 1, b1_data: 12, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 14, b1_count: 1, b1_data: 7, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 17, name: "R13x43", height: 13, width: 43, alignments: ALIGN_43, cc_bits: [6, 6, 5, 5], ec_m: EcGroup { ec_per_block: 14, b1_count: 1, b1_data: 27, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 28, b1_count: 1, b1_data: 13, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 18, name: "R13x59", height: 13, width: 59, alignments: ALIGN_59, cc_bits: [7, 6, 6, 5], ec_m: EcGroup { ec_per_block: 22, b1_count: 1, b1_data: 38, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 20, b1_count: 2, b1_data: 10, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 19, name: "R13x77", height: 13, width: 77, alignments: ALIGN_77, cc_bits: [7, 7, 6, 6], ec_m: EcGroup { ec_per_block: 16, b1_count: 1, b1_data: 26, b2_count: 1, b2_data: 27 }, ec_h: EcGroup { ec_per_block: 28, b1_count: 1, b1_data: 14, b2_count: 1, b2_data: 15 } },
    RmqrVersionSpec { index: 20, name: "R13x99", height: 13, width: 99, alignments: ALIGN_99, cc_bits: [8, 7, 7, 6], ec_m: EcGroup { ec_per_block: 20, b1_count: 1, b1_data: 36, b2_count: 1, b2_data: 37 }, ec_h: EcGroup { ec_per_block: 26, b1_count: 1, b1_data: 11, b2_count: 2, b2_data: 12 } },
    RmqrVersionSpec { index: 21, name: "R13x139", height: 13, width: 139, alignments: ALIGN_139, cc_bits: [8, 8, 7, 7], ec_m: EcGroup { ec_per_block: 20, b1_count: 2, b1_data: 35, b2_count: 1, b2_data: 36 }, ec_h: EcGroup { ec_per_block: 28, b1_count: 2, b1_data: 13, b2_count: 2, b2_data: 14 } },
    RmqrVersionSpec { index: 22, name: "R15x43", height: 15, width: 43, alignments: ALIGN_43, cc_bits: [7, 6, 6, 5], ec_m: EcGroup { ec_per_block: 18, b1_count: 1, b1_data: 33, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 18, b1_count: 1, b1_data: 7, b2_count: 1, b2_data: 8 } },
    RmqrVersionSpec { index: 23, name: "R15x59", height: 15, width: 59, alignments: ALIGN_59, cc_bits: [7, 7, 6, 6], ec_m: EcGroup { ec_per_block: 26, b1_count: 1, b1_data: 48, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 24, b1_count: 2, b1_data: 13, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 24, name: "R15x77", height: 15, width: 77, alignments: ALIGN_77, cc_bits: [8, 7, 7, 6], ec_m: EcGroup { ec_per_block: 18, b1_count: 1, b1_data: 33, b2_count: 1, b2_data: 34 }, ec_h: EcGroup { ec_per_block: 24, b1_count: 2, b1_data: 10, b2_count: 1, b2_data: 11 } },
    RmqrVersionSpec { index: 25, name: "R15x99", height: 15, width: 99, alignments: ALIGN_99, cc_bits: [8, 7, 7, 6], ec_m: EcGroup { ec_per_block: 24, b1_count: 2, b1_data: 44, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 22, b1_count: 4, b1_data: 12, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 26, name: "R15x139", height: 15, width: 139, alignments: ALIGN_139, cc_bits: [9, 8, 7, 7], ec_m: EcGroup { ec_per_block: 24, b1_count: 2, b1_data: 42, b2_count: 1, b2_data: 43 }, ec_h: EcGroup { ec_per_block: 26, b1_count: 1, b1_data: 13, b2_count: 4, b2_data: 14 } },
    RmqrVersionSpec { index: 27, name: "R17x43", height: 17, width: 43, alignments: ALIGN_43, cc_bits: [7, 6, 6, 5], ec_m: EcGroup { ec_per_block: 22, b1_count: 1, b1_data: 39, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 20, b1_count: 1, b1_data: 10, b2_count: 1, b2_data: 11 } },
    RmqrVersionSpec { index: 28, name: "R17x59", height: 17, width: 59, alignments: ALIGN_59, cc_bits: [8, 7, 6, 6], ec_m: EcGroup { ec_per_block: 16, b1_count: 2, b1_data: 28, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 30, b1_count: 2, b1_data: 14, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 29, name: "R17x77", height: 17, width: 77, alignments: ALIGN_77, cc_bits: [8, 7, 7, 6], ec_m: EcGroup { ec_per_block: 22, b1_count: 2, b1_data: 39, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 28, b1_count: 1, b1_data: 12, b2_count: 2, b2_data: 13 } },
    RmqrVersionSpec { index: 30, name: "R17x99", height: 17, width: 99, alignments: ALIGN_99, cc_bits: [8, 8, 7, 6], ec_m: EcGroup { ec_per_block: 20, b1_count: 2, b1_data: 33, b2_count: 1, b2_data: 34 }, ec_h: EcGroup { ec_per_block: 26, b1_count: 4, b1_data: 14, b2_count: 0, b2_data: 0 } },
    RmqrVersionSpec { index: 31, name: "R17x139", height: 17, width: 139, alignments: ALIGN_139, cc_bits: [9, 8, 8, 7], ec_m: EcGroup { ec_per_block: 20, b1_count: 4, b1_data: 38, b2_count: 0, b2_data: 0 }, ec_h: EcGroup { ec_per_block: 26, b1_count: 2, b1_data: 12, b2_count: 4, b2_data: 13 } },
];

/// ISO/IEC 23941:2022 §7.9 BCH(18,6) generator polynomial `x^12 + x^11 + x^10 + x^9 + x^8 + x^5 + x^2 + 1`.
const RMQR_BCH_POLY: u32 = 0x1F25;
const RMQR_FORMAT_MASK_TOP: u32 = 0x1FAB2;
const RMQR_FORMAT_MASK_SUB: u32 = 0x20A7B;

pub(crate) fn find_rmqr_size(name: &str) -> Option<&'static RmqrVersionSpec> {
    RMQR_VERSIONS
        .iter()
        .find(|v| v.name.eq_ignore_ascii_case(name))
}

fn parse_ec(raw: Option<&str>) -> Result<QrEcLevel> {
    match raw {
        None | Some("") | Some("M") => Ok(QrEcLevel::M),
        Some("H") => Ok(QrEcLevel::H),
        Some(_) => bail!("rMQR 纠错级别仅支持 M 或 H"),
    }
}

fn try_encode_rmqr_data(
    text: &str,
    spec: &RmqrVersionSpec,
    ec_level: QrEcLevel,
    charset: QrCharset,
) -> Result<Vec<u8>> {
    let ec_group = if ec_level == QrEcLevel::H {
        spec.ec_h
    } else {
        spec.ec_m
    };
    let profile = QrModeProfile {
        mode_bits: 3,
        indicators: [1, 2, 3, 4], // Numeric=001, Alnum=010, Byte=011, Kanji=100
        cc_bits: spec.cc_bits,
        allowed: [true, true, true, true],
    };

    let needs_eci = !text.is_ascii() && charset != QrCharset::Iso8859_1;
    // Do not mix raw Kanji mode under a non-Shift_JIS ECI (decoder keeps active ECI).
    let allow_kanji = !needs_eci || charset == QrCharset::ShiftJis;
    let segments = optimize_qr_segments(text, &profile, charset, allow_kanji)?;

    let mut bits = BitBuffer::default();
    if needs_eci && segments.iter().any(|s| matches!(s, QrSegment::Byte(_))) {
        bits.push_eci_header(0b111, 3, charset.eci_value());
    }
    emit_qr_segments(&mut bits, &segments, &profile);
    bits.into_codewords(ec_group.total_data_codewords() * 8, 3, false)
}

fn interleave_blocks(data_cw: &[u8], ec_group: EcGroup) -> Vec<u8> {
    let total_blocks = ec_group.b1_count + ec_group.b2_count;
    let mut data_blocks = Vec::with_capacity(total_blocks);
    let mut ec_blocks = Vec::with_capacity(total_blocks);
    let mut offset = 0usize;

    for i in 0..total_blocks {
        let len = if i < ec_group.b1_count {
            ec_group.b1_data
        } else {
            ec_group.b2_data
        };
        let slice = &data_cw[offset..offset + len];
        offset += len;
        data_blocks.push(slice);
        ec_blocks.push(rs_encode_gf256(slice, ec_group.ec_per_block));
    }

    let max_data_len = ec_group.b1_data.max(ec_group.b2_data);
    let mut out = Vec::with_capacity(data_cw.len() + total_blocks * ec_group.ec_per_block);
    for col in 0..max_data_len {
        for blk in &data_blocks {
            if col < blk.len() {
                out.push(blk[col]);
            }
        }
    }
    for col in 0..ec_group.ec_per_block {
        for ec in &ec_blocks {
            out.push(ec[col]);
        }
    }
    out
}

fn build_rmqr_function_matrix(spec: &RmqrVersionSpec) -> QrMatrix {
    let (w, h) = (spec.width, spec.height);
    let mut mat = QrMatrix::new(w, h);

    // 1. Edge timing patterns (outer frame; later overwritten by finder/alignment/corner patterns).
    for x in 0..w {
        let dark = x.is_multiple_of(2);
        mat.set_func(x, 0, dark);
        mat.set_func(x, h - 1, dark);
    }
    for y in 1..h - 1 {
        let dark = y.is_multiple_of(2);
        mat.set_func(0, y, dark);
        mat.set_func(w - 1, y, dark);
    }

    // 2. Alignment patterns (3x3 dark border, 1x1 light center) and vertical timing columns.
    for &cx in spec.alignments {
        for dy in 0..3 {
            for dx in 0..3 {
                let dark = !(dx == 1 && dy == 1);
                mat.set_func(cx - 1 + dx, dy, dark);
                mat.set_func(cx - 1 + dx, h - 3 + dy, dark);
            }
        }
        for y in 3..h - 3 {
            mat.set_func(cx, y, y.is_multiple_of(2));
        }
    }

    // 3. Top-left 7x7 finder pattern + separator.
    mat.place_finder_7x7(0, 0);
    for y in 0..7 {
        mat.set_func(7, y, false);
    }
    if h > 7 {
        for x in 0..8 {
            mat.set_func(x, 7, false);
        }
    }

    // 4. Bottom-right 5x5 finder sub-pattern.
    for dy in 0..5 {
        for dx in 0..5 {
            let dark = dx == 0 || dx == 4 || dy == 0 || dy == 4 || (dx == 2 && dy == 2);
            mat.set_func(w - 5 + dx, h - 5 + dy, dark);
        }
    }

    // 5. Top-right corner finder pattern (3 dark on row 0, 1 dark + 1 light on row 1).
    for dx in 0..3 {
        mat.set_func(w - 3 + dx, 0, true);
    }
    mat.set_func(w - 2, 1, false);
    mat.set_func(w - 1, 1, true);

    // 6. Bottom-left corner finder pattern (for height >= 9).
    if h >= 9 {
        for dx in 0..3 {
            mat.set_func(dx, h - 1, true);
        }
        if h > 9 {
            mat.set_func(0, h - 2, true);
            mat.set_func(1, h - 2, false);
        }
    }

    // 7. Reserve top-left and bottom-right 18-bit format information regions.
    for y in 1..=5 {
        for x in 8..=10 {
            mat.set_func(x, y, false);
        }
    }
    for y in 1..=3 {
        mat.set_func(11, y, false);
    }
    for x in (w - 8)..=(w - 6) {
        for y in (h - 6)..=(h - 2) {
            mat.set_func(x, y, false);
        }
    }
    for x in (w - 5)..=(w - 3) {
        mat.set_func(x, h - 6, false);
    }

    mat
}

fn place_rmqr_codewords_and_mask(mat: &mut QrMatrix, codewords: &[u8]) -> Result<()> {
    let (w, h) = (mat.width, mat.height);
    let total_bits = codewords.len() * 8;
    let mut bit_idx = 0usize;
    let mut upward = true;
    let mut x = w as isize - 2; // Skip right edge column (w - 1)
    while x > 0 {
        for row in 0..h {
            let y = if upward { h - 1 - row } else { row };
            for col in 0..2 {
                let xx = (x - col) as usize;
                if !mat.is_func(xx, y) {
                    let raw = if bit_idx < total_bits {
                        ((codewords[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0
                    } else {
                        false // Remainder zero bits
                    };
                    let masked = raw ^ qr_mask_bit(4, xx, y);
                    mat.set_data(xx, y, masked);
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        x -= 2;
    }
    ensure!(bit_idx >= total_bits, "rMQR 矩阵可用位数不足");
    Ok(())
}

fn write_rmqr_format_info(mat: &mut QrMatrix, spec: &RmqrVersionSpec, ec_level: QrEcLevel) {
    let (w, h) = (mat.width, mat.height);
    let fi_data = (if ec_level == QrEcLevel::H { 32 } else { 0 }) | (spec.index as u32);
    let bch = bch_encode(fi_data, 12, RMQR_BCH_POLY);
    let top_bits = bch ^ RMQR_FORMAT_MASK_TOP;
    let sub_bits = bch ^ RMQR_FORMAT_MASK_SUB;

    // Top-left format info: MSB bit 17 -> (11,3)..(11,1), then x=10..=8, y=5..=1.
    let mut bit_pos = 17usize;
    for y in (1..=3).rev() {
        mat.set_func(11, y, ((top_bits >> bit_pos) & 1) != 0);
        bit_pos -= 1;
    }
    for x in (8..=10).rev() {
        for y in (1..=5).rev() {
            mat.set_func(x, y, ((top_bits >> bit_pos) & 1) != 0);
            bit_pos = bit_pos.saturating_sub(1);
        }
    }

    // Bottom-right format info: MSB bit 17 -> (w-3,h-6)..(w-5,h-6), then dx=6..=8, dy=2..=6.
    let mut bit_pos = 17usize;
    for dx in 3..=5 {
        mat.set_func(w - dx, h - 6, ((sub_bits >> bit_pos) & 1) != 0);
        bit_pos -= 1;
    }
    for dx in 6..=8 {
        for dy in 2..=6 {
            mat.set_func(w - dx, h - dy, ((sub_bits >> bit_pos) & 1) != 0);
            bit_pos = bit_pos.saturating_sub(1);
        }
    }
}

pub(crate) fn encode_rmqr_matrix(
    text: &str,
    size_name: Option<&str>,
    ec_level: Option<&str>,
    charset: Option<&str>,
) -> Result<QrMatrix> {
    ensure!(!text.is_empty(), "条码内容不能为空");
    let ec = parse_ec(ec_level)?;
    let cs = QrCharset::parse(charset)?;
    // Validate charset mapping up front so invalid charset errors are always reported clearly.
    let _ = cs.encode_text(text)?;

    let (spec, data_cw) = if let Some(name) = size_name.filter(|s| !s.is_empty()) {
        let spec = find_rmqr_size(name).ok_or_else(|| anyhow::anyhow!("不支持的 rMQR 尺寸"))?;
        let data = try_encode_rmqr_data(text, spec, ec, cs)
            .map_err(|_| anyhow::anyhow!("所选 rMQR 尺寸容量不足"))?;
        (*spec, data)
    } else {
        // Auto-select smallest symbol area (width * height), breaking ties by smaller height.
        let mut order: Vec<&RmqrVersionSpec> = RMQR_VERSIONS.iter().collect();
        order.sort_by_key(|v| (v.width * v.height, v.height, v.width));
        let mut found = None;
        for spec in order {
            if let Ok(data) = try_encode_rmqr_data(text, spec, ec, cs) {
                found = Some((*spec, data));
                break;
            }
        }
        found.ok_or_else(|| anyhow::anyhow!("内容超出 rMQR 容量上限"))?
    };

    let ec_group = if ec == QrEcLevel::H {
        spec.ec_h
    } else {
        spec.ec_m
    };
    let final_codewords = interleave_blocks(&data_cw, ec_group);
    let mut mat = build_rmqr_function_matrix(&spec);
    place_rmqr_codewords_and_mask(&mut mat, &final_codewords)?;
    write_rmqr_format_info(&mut mat, &spec, ec);
    Ok(mat)
}

pub(crate) fn encode_rmqr(
    text: &str,
    size_name: Option<&str>,
    ec_level: Option<&str>,
    charset: Option<&str>,
    scale: u32,
) -> Result<(GrayImage, u32)> {
    let mat = encode_rmqr_matrix(text, size_name, ec_level, charset)?;
    let img = render_modules_image(mat.width, mat.height, &mat.modules, scale, scale, 2, 2)?;
    Ok((img, mat.height as u32 * scale))
}
