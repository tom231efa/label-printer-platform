//! Micro QR Code encoder implementing ISO/IEC 18004:2015 (Versions M1–M4).

use super::qr_common::{
    BitBuffer, QrCharset, QrEcLevel, QrMatrix, QrModeProfile, bch_encode, emit_qr_segments,
    optimize_qr_segments, qr_mask_bit, render_modules_image, rs_encode_gf256,
};
use anyhow::{Result, bail, ensure};
use image::GrayImage;

#[derive(Clone, Copy)]
struct MicroQrVariant {
    symbol_num: u32,
    version: u8, // 1..=4
    ec_level: QrEcLevel,
    dim: usize,
    data_bits: usize,
    ec_codewords: usize,
    final_nibble: bool,
    terminator_bits: usize,
    profile: QrModeProfile,
}

const MICRO_QR_VARIANTS: [MicroQrVariant; 8] = [
    // M1: 11x11, 20 data bits (2x8 + 1x4), 2 EC codewords (error detection only), Numeric only.
    MicroQrVariant {
        symbol_num: 0,
        version: 1,
        ec_level: QrEcLevel::DetectionOnly,
        dim: 11,
        data_bits: 20,
        ec_codewords: 2,
        final_nibble: true,
        terminator_bits: 3,
        profile: QrModeProfile {
            mode_bits: 0,
            indicators: [0, 0, 0, 0],
            cc_bits: [3, 0, 0, 0],
            allowed: [true, false, false, false],
        },
    },
    // M2-L: 13x13, 40 data bits (5 bytes), 5 EC codewords, Numeric + Alphanumeric.
    MicroQrVariant {
        symbol_num: 1,
        version: 2,
        ec_level: QrEcLevel::L,
        dim: 13,
        data_bits: 40,
        ec_codewords: 5,
        final_nibble: false,
        terminator_bits: 5,
        profile: QrModeProfile {
            mode_bits: 1,
            indicators: [0, 1, 0, 0],
            cc_bits: [4, 3, 0, 0],
            allowed: [true, true, false, false],
        },
    },
    // M2-M: 13x13, 32 data bits (4 bytes), 6 EC codewords.
    MicroQrVariant {
        symbol_num: 2,
        version: 2,
        ec_level: QrEcLevel::M,
        dim: 13,
        data_bits: 32,
        ec_codewords: 6,
        final_nibble: false,
        terminator_bits: 5,
        profile: QrModeProfile {
            mode_bits: 1,
            indicators: [0, 1, 0, 0],
            cc_bits: [4, 3, 0, 0],
            allowed: [true, true, false, false],
        },
    },
    // M3-L: 15x15, 84 data bits (10x8 + 1x4), 6 EC codewords, all 4 modes.
    MicroQrVariant {
        symbol_num: 3,
        version: 3,
        ec_level: QrEcLevel::L,
        dim: 15,
        data_bits: 84,
        ec_codewords: 6,
        final_nibble: true,
        terminator_bits: 7,
        profile: QrModeProfile {
            mode_bits: 2,
            indicators: [0, 1, 2, 3],
            cc_bits: [5, 4, 4, 3],
            allowed: [true, true, true, true],
        },
    },
    // M3-M: 15x15, 68 data bits (8x8 + 1x4), 8 EC codewords.
    MicroQrVariant {
        symbol_num: 4,
        version: 3,
        ec_level: QrEcLevel::M,
        dim: 15,
        data_bits: 68,
        ec_codewords: 8,
        final_nibble: true,
        terminator_bits: 7,
        profile: QrModeProfile {
            mode_bits: 2,
            indicators: [0, 1, 2, 3],
            cc_bits: [5, 4, 4, 3],
            allowed: [true, true, true, true],
        },
    },
    // M4-L: 17x17, 128 data bits (16 bytes), 8 EC codewords.
    MicroQrVariant {
        symbol_num: 5,
        version: 4,
        ec_level: QrEcLevel::L,
        dim: 17,
        data_bits: 128,
        ec_codewords: 8,
        final_nibble: false,
        terminator_bits: 9,
        profile: QrModeProfile {
            mode_bits: 3,
            indicators: [0, 1, 2, 3],
            cc_bits: [6, 5, 5, 4],
            allowed: [true, true, true, true],
        },
    },
    // M4-M: 17x17, 112 data bits (14 bytes), 10 EC codewords.
    MicroQrVariant {
        symbol_num: 6,
        version: 4,
        ec_level: QrEcLevel::M,
        dim: 17,
        data_bits: 112,
        ec_codewords: 10,
        final_nibble: false,
        terminator_bits: 9,
        profile: QrModeProfile {
            mode_bits: 3,
            indicators: [0, 1, 2, 3],
            cc_bits: [6, 5, 5, 4],
            allowed: [true, true, true, true],
        },
    },
    // M4-Q: 17x17, 80 data bits (10 bytes), 14 EC codewords.
    MicroQrVariant {
        symbol_num: 7,
        version: 4,
        ec_level: QrEcLevel::Q,
        dim: 17,
        data_bits: 80,
        ec_codewords: 14,
        final_nibble: false,
        terminator_bits: 9,
        profile: QrModeProfile {
            mode_bits: 3,
            indicators: [0, 1, 2, 3],
            cc_bits: [6, 5, 5, 4],
            allowed: [true, true, true, true],
        },
    },
];

/// Maps Micro QR mask reference `0..=3` to the corresponding ISO/IEC 18004 Table 10 mask index.
const MICRO_QR_MASK_MAP: [u8; 4] = [1, 4, 6, 7];
const MICRO_QR_FORMAT_MASK: u32 = 0x4445;

fn parse_ec_level(raw: Option<&str>) -> Result<Option<QrEcLevel>> {
    match raw {
        None | Some("") => Ok(None),
        Some("L") => Ok(Some(QrEcLevel::L)),
        Some("M") => Ok(Some(QrEcLevel::M)),
        Some("Q") => Ok(Some(QrEcLevel::Q)),
        Some("H") => bail!("Micro QR 不支持纠错级别 H"),
        Some(_) => bail!("纠错级别仅支持 L、M、Q"),
    }
}

fn select_candidates(version: Option<u32>, ec: Option<QrEcLevel>) -> Result<Vec<MicroQrVariant>> {
    if let Some(v) = version {
        ensure!((1..=4).contains(&v), "Micro QR 版本须为 1–4");
    }
    match (version, ec) {
        (Some(1), Some(_)) => bail!("M1 版本不支持纠错级别"),
        (Some(v), Some(QrEcLevel::Q)) if v < 4 => bail!("纠错级别 Q 仅支持 M4 版本"),
        _ => {}
    }

    let candidates: Vec<MicroQrVariant> = match (version, ec) {
        (Some(v), Some(level)) => MICRO_QR_VARIANTS
            .iter()
            .copied()
            .filter(|m| u32::from(m.version) == v && m.ec_level == level)
            .collect(),
        (Some(1), None) => vec![MICRO_QR_VARIANTS[0]],
        (Some(v), None) => MICRO_QR_VARIANTS
            .iter()
            .copied()
            .filter(|m| u32::from(m.version) == v && m.ec_level == QrEcLevel::L)
            .collect(),
        (None, Some(level)) => MICRO_QR_VARIANTS
            .iter()
            .copied()
            .filter(|m| m.ec_level == level)
            .collect(),
        (None, None) => vec![
            MICRO_QR_VARIANTS[0], // M1 (detection only)
            MICRO_QR_VARIANTS[1], // M2-L
            MICRO_QR_VARIANTS[3], // M3-L
            MICRO_QR_VARIANTS[5], // M4-L
        ],
    };
    Ok(candidates)
}

fn try_encode_data(text: &str, variant: MicroQrVariant) -> Result<Vec<u8>> {
    let segments = optimize_qr_segments(text, &variant.profile, QrCharset::Utf8, true)?;
    let mut bits = BitBuffer::default();
    emit_qr_segments(&mut bits, &segments, &variant.profile);
    bits.into_codewords(
        variant.data_bits,
        variant.terminator_bits,
        variant.final_nibble,
    )
}

fn build_function_matrix(dim: usize) -> QrMatrix {
    let mut mat = QrMatrix::new(dim, dim);
    // Top-left 7x7 finder pattern.
    mat.place_finder_7x7(0, 0);
    // Separator (1-module light strip along x=7 and y=7).
    for i in 0..8 {
        mat.set_func(7, i, false);
        mat.set_func(i, 7, false);
    }
    // Timing patterns along row 0 and col 0 from index 8..dim (even indices dark).
    for i in 8..dim {
        let dark = i.is_multiple_of(2);
        mat.set_func(i, 0, dark);
        mat.set_func(0, i, dark);
    }
    // Reserve format information cells: (1..=8, 8) and (8, 1..=7).
    for x in 1..=8 {
        mat.set_func(x, 8, false);
    }
    for y in 1..=7 {
        mat.set_func(8, y, false);
    }
    mat
}

fn place_codewords(
    mat: &mut QrMatrix,
    data_cw: &[u8],
    ec_cw: &[u8],
    final_nibble: bool,
) -> Result<()> {
    let mut bits = Vec::with_capacity((data_cw.len() + ec_cw.len()) * 8);
    let last_data_idx = data_cw.len().saturating_sub(1);
    for (idx, &cw) in data_cw.iter().enumerate() {
        let range = if final_nibble && idx == last_data_idx {
            4..8
        } else {
            0..8
        };
        for shift in range.rev() {
            bits.push(((cw >> shift) & 1) != 0);
        }
    }
    for &cw in ec_cw {
        for shift in (0..8).rev() {
            bits.push(((cw >> shift) & 1) != 0);
        }
    }

    let dim = mat.width;
    let mut bit_idx = 0usize;
    let mut upward = true;
    let mut x = dim - 1;
    while x > 0 {
        for row in 0..dim {
            let y = if upward { dim - 1 - row } else { row };
            for col in 0..2 {
                let xx = x - col;
                if !mat.is_func(xx, y) {
                    let dark = bits.get(bit_idx).copied().unwrap_or(false);
                    mat.set_data(xx, y, dark);
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        x = x.saturating_sub(2);
    }
    ensure!(bit_idx == bits.len(), "Micro QR 位流长度与矩阵不匹配");
    Ok(())
}

/// ISO/IEC 18004 §7.8.3.2 Micro QR mask evaluation (higher score is better).
fn micro_qr_mask_score(mat: &QrMatrix) -> u32 {
    let dim = mat.width;
    let mut sum1 = 0u32;
    let mut sum2 = 0u32;
    for i in 1..dim {
        if mat.get(dim - 1, i) {
            sum1 += 1;
        }
        if mat.get(i, dim - 1) {
            sum2 += 1;
        }
    }
    if sum1 <= sum2 {
        sum1 * 16 + sum2
    } else {
        sum2 * 16 + sum1
    }
}

fn write_format_info(mat: &mut QrMatrix, symbol_num: u32, mask: u8) {
    let format_data = (symbol_num << 2) | u32::from(mask);
    let encoded = bch_encode(format_data, 10, 0x537) ^ MICRO_QR_FORMAT_MASK;
    // MSB (bit 14) at (1, 8) .. bit 7 at (8, 8); bit 6 at (8, 7) .. LSB (bit 0) at (8, 1).
    for (i, x) in (1..=8).enumerate() {
        let bit = ((encoded >> (14 - i)) & 1) != 0;
        mat.set_func(x, 8, bit);
    }
    for (i, y) in (1..=7).rev().enumerate() {
        let bit = ((encoded >> (6 - i)) & 1) != 0;
        mat.set_func(8, y, bit);
    }
}

pub(crate) fn encode_micro_qr_matrix(
    text: &str,
    version: Option<u32>,
    ec_level: Option<&str>,
) -> Result<QrMatrix> {
    ensure!(!text.is_empty(), "条码内容不能为空");
    let ec = parse_ec_level(ec_level)?;
    let candidates = select_candidates(version, ec)?;

    let mut chosen = None;
    let mut last_err = None;
    for variant in candidates {
        match try_encode_data(text, variant) {
            Ok(data_cw) => {
                chosen = Some((variant, data_cw));
                break;
            }
            Err(err) => last_err = Some(err),
        }
    }

    let (variant, data_cw) = match chosen {
        Some(v) => v,
        None => {
            if version.is_some() {
                bail!("超出版本容量或含不支持的字符");
            }
            return Err(last_err.unwrap_or_else(|| anyhow::anyhow!("内容超出 Micro QR 容量上限")));
        }
    };

    let ec_cw = rs_encode_gf256(&data_cw, variant.ec_codewords);
    let mut base = build_function_matrix(variant.dim);
    place_codewords(&mut base, &data_cw, &ec_cw, variant.final_nibble)?;

    let mut best_mask = 0u8;
    let mut best_score = 0u32;
    let mut best_mat = None;
    for mask in 0u8..4 {
        let mut trial = base.clone();
        let qr_mask = MICRO_QR_MASK_MAP[mask as usize];
        for y in 0..variant.dim {
            for x in 0..variant.dim {
                if !trial.is_func(x, y) && qr_mask_bit(qr_mask, x, y) {
                    let cur = trial.get(x, y);
                    trial.set_data(x, y, !cur);
                }
            }
        }
        let score = micro_qr_mask_score(&trial);
        if best_mat.is_none() || score > best_score {
            best_score = score;
            best_mask = mask;
            best_mat = Some(trial);
        }
    }

    let mut final_mat = best_mat.unwrap();
    write_format_info(&mut final_mat, variant.symbol_num, best_mask);
    Ok(final_mat)
}

pub(crate) fn encode_micro_qr(
    text: &str,
    version: Option<u32>,
    ec_level: Option<&str>,
    scale: u32,
) -> Result<(GrayImage, u32)> {
    let mat = encode_micro_qr_matrix(text, version, ec_level)?;
    let img = render_modules_image(mat.width, mat.height, &mat.modules, scale, scale, 2, 2)?;
    Ok((img, mat.height as u32 * scale))
}
