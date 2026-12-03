//! QR Code Model 1 encoder implementing AIM ITS 97-001 / ISO/IEC 18004:2000 Annex M (Versions 1–14).

use super::qr_common::{
    BitBuffer, QrCharset, QrEcLevel, QrMatrix, QrModeProfile, bch_encode, emit_qr_segments,
    kanji_value, optimize_qr_segments, qr_mask_bit, qr_penalty_score, render_modules_image,
    rs_encode_gf256,
};
use anyhow::{Result, bail, ensure};
use image::GrayImage;

#[derive(Clone, Copy)]
struct Model1BlockSpec {
    ec_per_block: usize,
    num_blocks: usize,
    data_per_block: usize,
}

#[derive(Clone, Copy)]
struct Model1VersionSpec {
    version: u32, // 1..=14
    total_codewords: usize,
    levels: [Model1BlockSpec; 4], // [L, M, Q, H]
}

/// ISO/IEC 18004:2000 Annex M / ISO/IEC 18004:2015 Table N.1 capacities and EC blocks (V1–V14).
#[rustfmt::skip]
const MODEL1_VERSIONS: [Model1VersionSpec; 14] = [
    Model1VersionSpec { version: 1, total_codewords: 26, levels: [
        Model1BlockSpec { ec_per_block: 7, num_blocks: 1, data_per_block: 19 },
        Model1BlockSpec { ec_per_block: 10, num_blocks: 1, data_per_block: 16 },
        Model1BlockSpec { ec_per_block: 13, num_blocks: 1, data_per_block: 13 },
        Model1BlockSpec { ec_per_block: 17, num_blocks: 1, data_per_block: 9 },
    ]},
    Model1VersionSpec { version: 2, total_codewords: 46, levels: [
        Model1BlockSpec { ec_per_block: 10, num_blocks: 1, data_per_block: 36 },
        Model1BlockSpec { ec_per_block: 16, num_blocks: 1, data_per_block: 30 },
        Model1BlockSpec { ec_per_block: 22, num_blocks: 1, data_per_block: 24 },
        Model1BlockSpec { ec_per_block: 30, num_blocks: 1, data_per_block: 16 },
    ]},
    Model1VersionSpec { version: 3, total_codewords: 72, levels: [
        Model1BlockSpec { ec_per_block: 15, num_blocks: 1, data_per_block: 57 },
        Model1BlockSpec { ec_per_block: 28, num_blocks: 1, data_per_block: 44 },
        Model1BlockSpec { ec_per_block: 36, num_blocks: 1, data_per_block: 36 },
        Model1BlockSpec { ec_per_block: 48, num_blocks: 1, data_per_block: 24 },
    ]},
    Model1VersionSpec { version: 4, total_codewords: 100, levels: [
        Model1BlockSpec { ec_per_block: 20, num_blocks: 1, data_per_block: 80 },
        Model1BlockSpec { ec_per_block: 40, num_blocks: 1, data_per_block: 60 },
        Model1BlockSpec { ec_per_block: 50, num_blocks: 1, data_per_block: 50 },
        Model1BlockSpec { ec_per_block: 66, num_blocks: 1, data_per_block: 34 },
    ]},
    Model1VersionSpec { version: 5, total_codewords: 134, levels: [
        Model1BlockSpec { ec_per_block: 26, num_blocks: 1, data_per_block: 108 },
        Model1BlockSpec { ec_per_block: 52, num_blocks: 1, data_per_block: 82 },
        Model1BlockSpec { ec_per_block: 66, num_blocks: 1, data_per_block: 68 },
        Model1BlockSpec { ec_per_block: 44, num_blocks: 2, data_per_block: 23 },
    ]},
    Model1VersionSpec { version: 6, total_codewords: 170, levels: [
        Model1BlockSpec { ec_per_block: 34, num_blocks: 1, data_per_block: 136 },
        Model1BlockSpec { ec_per_block: 32, num_blocks: 2, data_per_block: 53 },
        Model1BlockSpec { ec_per_block: 42, num_blocks: 2, data_per_block: 43 },
        Model1BlockSpec { ec_per_block: 56, num_blocks: 2, data_per_block: 29 },
    ]},
    Model1VersionSpec { version: 7, total_codewords: 212, levels: [
        Model1BlockSpec { ec_per_block: 42, num_blocks: 1, data_per_block: 170 },
        Model1BlockSpec { ec_per_block: 40, num_blocks: 2, data_per_block: 66 },
        Model1BlockSpec { ec_per_block: 52, num_blocks: 2, data_per_block: 54 },
        Model1BlockSpec { ec_per_block: 46, num_blocks: 3, data_per_block: 24 },
    ]},
    Model1VersionSpec { version: 8, total_codewords: 256, levels: [
        Model1BlockSpec { ec_per_block: 24, num_blocks: 2, data_per_block: 104 },
        Model1BlockSpec { ec_per_block: 48, num_blocks: 2, data_per_block: 80 },
        Model1BlockSpec { ec_per_block: 64, num_blocks: 2, data_per_block: 64 },
        Model1BlockSpec { ec_per_block: 56, num_blocks: 3, data_per_block: 29 },
    ]},
    Model1VersionSpec { version: 9, total_codewords: 306, levels: [
        Model1BlockSpec { ec_per_block: 30, num_blocks: 2, data_per_block: 123 },
        Model1BlockSpec { ec_per_block: 60, num_blocks: 2, data_per_block: 93 },
        Model1BlockSpec { ec_per_block: 50, num_blocks: 3, data_per_block: 52 },
        Model1BlockSpec { ec_per_block: 68, num_blocks: 3, data_per_block: 34 },
    ]},
    Model1VersionSpec { version: 10, total_codewords: 358, levels: [
        Model1BlockSpec { ec_per_block: 34, num_blocks: 2, data_per_block: 145 },
        Model1BlockSpec { ec_per_block: 68, num_blocks: 2, data_per_block: 111 },
        Model1BlockSpec { ec_per_block: 58, num_blocks: 3, data_per_block: 61 },
        Model1BlockSpec { ec_per_block: 58, num_blocks: 4, data_per_block: 31 },
    ]},
    Model1VersionSpec { version: 11, total_codewords: 416, levels: [
        Model1BlockSpec { ec_per_block: 40, num_blocks: 2, data_per_block: 168 },
        Model1BlockSpec { ec_per_block: 40, num_blocks: 4, data_per_block: 64 },
        Model1BlockSpec { ec_per_block: 52, num_blocks: 4, data_per_block: 52 },
        Model1BlockSpec { ec_per_block: 54, num_blocks: 5, data_per_block: 29 },
    ]},
    Model1VersionSpec { version: 12, total_codewords: 476, levels: [
        Model1BlockSpec { ec_per_block: 46, num_blocks: 2, data_per_block: 192 },
        Model1BlockSpec { ec_per_block: 46, num_blocks: 4, data_per_block: 73 },
        Model1BlockSpec { ec_per_block: 58, num_blocks: 4, data_per_block: 61 },
        Model1BlockSpec { ec_per_block: 62, num_blocks: 5, data_per_block: 33 },
    ]},
    Model1VersionSpec { version: 13, total_codewords: 542, levels: [
        Model1BlockSpec { ec_per_block: 36, num_blocks: 3, data_per_block: 144 },
        Model1BlockSpec { ec_per_block: 52, num_blocks: 4, data_per_block: 83 },
        Model1BlockSpec { ec_per_block: 66, num_blocks: 4, data_per_block: 69 },
        Model1BlockSpec { ec_per_block: 58, num_blocks: 6, data_per_block: 32 },
    ]},
    Model1VersionSpec { version: 14, total_codewords: 610, levels: [
        Model1BlockSpec { ec_per_block: 40, num_blocks: 3, data_per_block: 163 },
        Model1BlockSpec { ec_per_block: 60, num_blocks: 4, data_per_block: 92 },
        Model1BlockSpec { ec_per_block: 60, num_blocks: 5, data_per_block: 62 },
        Model1BlockSpec { ec_per_block: 66, num_blocks: 6, data_per_block: 35 },
    ]},
];

const MODEL1_FORMAT_MASK: u32 = 0x2825;

fn parse_ec(raw: Option<&str>) -> Result<(QrEcLevel, usize)> {
    match raw {
        None | Some("") | Some("L") => Ok((QrEcLevel::L, 0)),
        Some("M") => Ok((QrEcLevel::M, 1)),
        Some("Q") => Ok((QrEcLevel::Q, 2)),
        Some("H") => Ok((QrEcLevel::H, 3)),
        Some(_) => bail!("纠错级别仅支持 L、M、Q、H"),
    }
}

fn model1_profile(version: u32) -> QrModeProfile {
    let cc_bits = if version <= 9 {
        [10, 9, 8, 8]
    } else {
        [12, 11, 16, 10]
    };
    QrModeProfile {
        mode_bits: 4,
        indicators: [0x1, 0x2, 0x4, 0x8],
        cc_bits,
        allowed: [true, true, true, true],
    }
}

fn try_encode_model1_data(text: &str, spec: Model1VersionSpec, ec_idx: usize) -> Result<Vec<u8>> {
    let blk = spec.levels[ec_idx];
    let total_data_cw = blk.num_blocks * blk.data_per_block;
    let profile = model1_profile(spec.version);
    let segments = optimize_qr_segments(text, &profile, QrCharset::Iso8859_1, true)?;

    // ISO/IEC 18004 Annex N Table N.1 Note:
    // The first data codeword is 4 bits prefixed with 0000 to form an 8-bit codeword for RS.
    let mut bits = BitBuffer::default();
    bits.push_bits(0, 4);
    emit_qr_segments(&mut bits, &segments, &profile);
    bits.into_codewords(total_data_cw * 8, 4, false)
}

/// Concatenates data blocks back-to-back, followed by EC blocks back-to-back (no interleaving,
/// per ISO/IEC 18004:2000 Annex M / ISO/IEC 18004:2015 Annex N.1.1(d)), plus zero remainder CWs.
fn assemble_model1_codewords(data_cw: &[u8], spec: Model1VersionSpec, ec_idx: usize) -> Vec<u8> {
    let blk = spec.levels[ec_idx];
    let mut out = Vec::with_capacity(spec.total_codewords);
    out.extend_from_slice(data_cw);
    for b in 0..blk.num_blocks {
        let start = b * blk.data_per_block;
        let ec = rs_encode_gf256(
            &data_cw[start..start + blk.data_per_block],
            blk.ec_per_block,
        );
        out.extend_from_slice(&ec);
    }
    while out.len() < spec.total_codewords {
        out.push(0x00);
    }
    out
}

fn build_model1_function_matrix(dim: usize) -> QrMatrix {
    let mut mat = QrMatrix::new(dim, dim);

    // 1. Three 7x7 finder patterns + 1-module light separators.
    mat.place_finder_7x7(0, 0);
    mat.place_finder_7x7(dim - 7, 0);
    mat.place_finder_7x7(0, dim - 7);
    for i in 0..8 {
        mat.set_func(7, i, false);
        mat.set_func(i, 7, false);
        mat.set_func(dim - 8, i, false);
        mat.set_func(dim - 8 + i, 7, false);
        mat.set_func(7, dim - 8 + i, false);
        mat.set_func(i, dim - 8, false);
    }

    // 2. Horizontal (row 6) & vertical (col 6) timing patterns.
    for i in 8..dim - 8 {
        let dark = i.is_multiple_of(2);
        mat.set_func(i, 6, dark);
        mat.set_func(6, i, dark);
    }

    // 3. Reserve format information cells + fixed dark module at (8, dim - 8).
    for x in 0..=8 {
        if x != 6 {
            mat.set_func(x, 8, false);
        }
    }
    for y in 0..=7 {
        if y != 6 {
            mat.set_func(8, y, false);
        }
    }
    for y in (dim - 7)..dim {
        mat.set_func(8, y, false);
    }
    mat.set_func(8, dim - 8, true);
    for x in (dim - 8)..dim {
        mat.set_func(x, 8, false);
    }

    // 4. Extension patterns (ISO/IEC 18004:2000 Annex M.3.2):
    // 2x2 corner block at bottom-right (dim-2..dim, dim-2..dim).
    mat.set_func(dim - 2, dim - 2, false);
    mat.set_func(dim - 1, dim - 2, false);
    mat.set_func(dim - 2, dim - 1, false);
    mat.set_func(dim - 1, dim - 1, true);

    // 8-module extension blocks along right edge & bottom edge (2 * (version / 2) blocks).
    let columns = dim / 4 + 3;
    let right_rows = (dim - 8) / 4;
    for i in 1..right_rows.saturating_sub(1) {
        if i.is_multiple_of(2) {
            let x = dim - 1;
            let y = dim - 1 - i * 4;
            for b in 0..8 {
                let bx = x - (b % 2);
                let by = y - (b / 2);
                mat.set_func(bx, by, b == 0 || b == 6);
            }
        }
    }
    for j in 2..(columns - 4) {
        if !j.is_multiple_of(2) && j + 1 != columns - 4 {
            let x = (dim - 1) - 4 - (j - 2) * 4;
            let y = dim - 1;
            for b in 0..8 {
                let bx = x - (b % 4);
                let by = y - (b / 4);
                mat.set_func(bx, by, b == 0 || b == 3);
            }
        }
    }

    mat
}

/// Places Model 1 codewords into the matrix in exact ISO/IEC 18004:2000 Annex M block layout.
fn place_model1_codewords(mat: &mut QrMatrix, codewords: &[u8]) -> Result<()> {
    let dim = mat.width;
    let columns = dim / 4 + 3;
    let mut cw_idx = 0usize;

    for j in 0..columns {
        if j <= 1 {
            // Vertical 2x4 blocks on the right side.
            let rows = (dim - 8) / 4;
            for i in 0..rows {
                if j == 0 && i.is_multiple_of(2) && i > 0 && i < rows - 1 {
                    continue; // Right-edge extension block
                }
                let cw = *codewords
                    .get(cw_idx)
                    .ok_or_else(|| anyhow::anyhow!("QR Model 1 码字数量不足"))?;
                cw_idx += 1;
                let x = (dim - 1) - j * 2;
                let y = (dim - 1) - i * 4;
                for b in 0..8 {
                    let bx = x - (b % 2);
                    let by = y - (b / 2);
                    if mat.is_func(bx, by) {
                        // Corner 2x2 extension pattern occupies b=0..4 of codeword 0.
                        continue;
                    }
                    let bit = ((cw >> (7 - b)) & 1) != 0;
                    mat.set_data(bx, by, bit);
                }
            }
        } else if columns - j <= 4 {
            // Vertical 2x4 blocks on the left side.
            let rows = (dim - 16) / 4;
            for i in 0..rows {
                let cw = *codewords
                    .get(cw_idx)
                    .ok_or_else(|| anyhow::anyhow!("QR Model 1 码字数量不足"))?;
                cw_idx += 1;
                let x = (columns - j - 1) * 2 + 1 + usize::from(columns - j == 4);
                let y = (dim - 1) - 8 - i * 4;
                for b in 0..8 {
                    let bx = x - (b % 2);
                    let by = y - (b / 2);
                    let bit = ((cw >> (7 - b)) & 1) != 0;
                    mat.set_data(bx, by, bit);
                }
            }
        } else {
            // Horizontal 4x2 blocks in the middle region.
            let rows = dim / 2;
            for i in 0..rows {
                if j == 2 && i >= rows - 4 {
                    continue; // Top-right finder & separator
                }
                if i == 0 && !j.is_multiple_of(2) && j + 1 != columns - 4 {
                    continue; // Bottom-edge extension block
                }
                let cw = *codewords
                    .get(cw_idx)
                    .ok_or_else(|| anyhow::anyhow!("QR Model 1 码字数量不足"))?;
                cw_idx += 1;
                let x = (dim - 1) - 4 - (j - 2) * 4;
                let y = (dim - 1) - i * 2 - usize::from(i >= rows - 3);
                for b in 0..8 {
                    let bx = x - (b % 4);
                    let by = y - (b / 4);
                    let bit = ((cw >> (7 - b)) & 1) != 0;
                    mat.set_data(bx, by, bit);
                }
            }
        }
    }

    ensure!(cw_idx == codewords.len(), "QR Model 1 码字排布未完整写入");
    Ok(())
}

fn write_model1_format_info(mat: &mut QrMatrix, ec_level: QrEcLevel, mask: u8) {
    let dim = mat.width;
    let data = (ec_level.qr_format_bits() << 3) | u32::from(mask);
    let encoded = bch_encode(data, 10, 0x537) ^ MODEL1_FORMAT_MASK;
    let bit = |pos: usize| ((encoded >> pos) & 1) != 0;

    // Copy 1 (around top-left finder): MSB bit 14 -> (0,8)..(5,8),(7,8),(8,8),(8,7),(8,5)..(8,0).
    let coords1 = [
        (0, 8),
        (1, 8),
        (2, 8),
        (3, 8),
        (4, 8),
        (5, 8),
        (7, 8),
        (8, 8),
        (8, 7),
        (8, 5),
        (8, 4),
        (8, 3),
        (8, 2),
        (8, 1),
        (8, 0),
    ];
    for (i, (x, y)) in coords1.into_iter().enumerate() {
        mat.set_func(x, y, bit(14 - i));
    }

    // Copy 2 (bottom-left vertical MSB 14..=8, top-right horizontal 7..=0).
    for (i, y) in ((dim - 7)..dim).rev().enumerate() {
        mat.set_func(8, y, bit(14 - i));
    }
    for (i, x) in ((dim - 8)..dim).enumerate() {
        mat.set_func(x, 8, bit(7 - i));
    }
}

pub(crate) fn encode_qr_model1_matrix(
    text: &str,
    version: Option<u32>,
    ec_level: Option<&str>,
) -> Result<QrMatrix> {
    ensure!(!text.is_empty(), "条码内容不能为空");
    let (ec, ec_idx) = parse_ec(ec_level)?;
    if let Some(v) = version {
        ensure!((1..=14).contains(&v), "QR Model 1 版本须为 1–14");
    }
    ensure!(
        text.chars()
            .all(|ch| u32::from(ch) <= 0xFF || kanji_value(ch).is_some()),
        "内容含不支持的字符"
    );

    let (spec, data_cw) = if let Some(v) = version {
        let spec = MODEL1_VERSIONS[(v - 1) as usize];
        let data = try_encode_model1_data(text, spec, ec_idx)
            .map_err(|_| anyhow::anyhow!("QR Model 1 版本容量不足"))?;
        (spec, data)
    } else {
        let mut found = None;
        for spec in MODEL1_VERSIONS {
            if let Ok(data) = try_encode_model1_data(text, spec, ec_idx) {
                found = Some((spec, data));
                break;
            }
        }
        found.ok_or_else(|| anyhow::anyhow!("内容超出 QR Model 1 容量上限"))?
    };

    let codewords = assemble_model1_codewords(&data_cw, spec, ec_idx);
    let dim = (17 + 4 * spec.version) as usize;
    let mut base = build_model1_function_matrix(dim);
    place_model1_codewords(&mut base, &codewords)?;

    let mut best_mask = 0u8;
    let mut best_penalty = u32::MAX;
    let mut best_mat = None;
    for mask in 0u8..8 {
        let mut trial = base.clone();
        for y in 0..dim {
            for x in 0..dim {
                if !trial.is_func(x, y) && qr_mask_bit(mask, x, y) {
                    let cur = trial.get(x, y);
                    trial.set_data(x, y, !cur);
                }
            }
        }
        write_model1_format_info(&mut trial, ec, mask);
        let penalty = qr_penalty_score(&trial);
        if penalty < best_penalty {
            best_penalty = penalty;
            best_mask = mask;
            best_mat = Some(trial);
        }
    }

    let mut final_mat = best_mat.unwrap();
    write_model1_format_info(&mut final_mat, ec, best_mask);
    Ok(final_mat)
}

pub(crate) fn encode_qr_model1(
    text: &str,
    version: Option<u32>,
    ec_level: Option<&str>,
    scale: u32,
) -> Result<(GrayImage, u32)> {
    let mat = encode_qr_model1_matrix(text, version, ec_level)?;
    let img = render_modules_image(mat.width, mat.height, &mat.modules, scale, scale, 4, 4)?;
    Ok((img, mat.height as u32 * scale))
}

#[cfg(test)]
pub(crate) fn model1_ec_spec_for_test(version: u32, ec_idx: usize) -> (usize, usize, usize, usize) {
    let spec = MODEL1_VERSIONS[(version - 1) as usize];
    let block = spec.levels[ec_idx];
    let used = block.num_blocks * (block.data_per_block + block.ec_per_block);
    (
        block.num_blocks,
        block.data_per_block,
        block.ec_per_block,
        spec.total_codewords - used,
    )
}
