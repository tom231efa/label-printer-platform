//! Pure-Rust MicroPDF417 encoder implementing ISO/IEC 24728:2006 (all 34 symbol sizes).

use anyhow::{Result, bail, ensure};
use image::{GrayImage, Luma};
use rxing::pdf417::pdf_417_common::{CODEWORD_TABLE, SYMBOL_TABLE};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MicroPdfVariant {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) ec_cw: usize,
    pub(crate) left_rap: usize,
    pub(crate) center_rap: usize,
    pub(crate) right_rap: usize,
}

impl MicroPdfVariant {
    pub(crate) const fn data_capacity(self) -> usize {
        self.cols * self.rows - self.ec_cw
    }

    pub(crate) const fn row_modules(self) -> usize {
        match self.cols {
            1 => 38,
            2 => 55,
            3 => 82,
            4 => 99,
            _ => 0,
        }
    }
}

/// All 34 ISO/IEC 24728:2006 Table 1 predefined MicroPDF417 symbol sizes.
#[rustfmt::skip]
pub(crate) const VARIANTS: [MicroPdfVariant; 34] = [
    // 1 column (6 variants)
    MicroPdfVariant { cols: 1, rows: 11, ec_cw: 7, left_rap: 1, center_rap: 0, right_rap: 9 },
    MicroPdfVariant { cols: 1, rows: 14, ec_cw: 7, left_rap: 8, center_rap: 0, right_rap: 8 },
    MicroPdfVariant { cols: 1, rows: 17, ec_cw: 7, left_rap: 36, center_rap: 0, right_rap: 36 },
    MicroPdfVariant { cols: 1, rows: 20, ec_cw: 8, left_rap: 19, center_rap: 0, right_rap: 19 },
    MicroPdfVariant { cols: 1, rows: 24, ec_cw: 8, left_rap: 9, center_rap: 0, right_rap: 17 },
    MicroPdfVariant { cols: 1, rows: 28, ec_cw: 8, left_rap: 25, center_rap: 0, right_rap: 33 },
    // 2 columns (7 variants)
    MicroPdfVariant { cols: 2, rows: 8, ec_cw: 8, left_rap: 1, center_rap: 0, right_rap: 1 },
    MicroPdfVariant { cols: 2, rows: 11, ec_cw: 9, left_rap: 1, center_rap: 0, right_rap: 9 },
    MicroPdfVariant { cols: 2, rows: 14, ec_cw: 9, left_rap: 8, center_rap: 0, right_rap: 8 },
    MicroPdfVariant { cols: 2, rows: 17, ec_cw: 10, left_rap: 36, center_rap: 0, right_rap: 36 },
    MicroPdfVariant { cols: 2, rows: 20, ec_cw: 11, left_rap: 19, center_rap: 0, right_rap: 19 },
    MicroPdfVariant { cols: 2, rows: 23, ec_cw: 13, left_rap: 9, center_rap: 0, right_rap: 17 },
    MicroPdfVariant { cols: 2, rows: 26, ec_cw: 15, left_rap: 27, center_rap: 0, right_rap: 35 },
    // 3 columns (10 variants)
    MicroPdfVariant { cols: 3, rows: 6, ec_cw: 12, left_rap: 1, center_rap: 1, right_rap: 1 },
    MicroPdfVariant { cols: 3, rows: 8, ec_cw: 14, left_rap: 7, center_rap: 7, right_rap: 7 },
    MicroPdfVariant { cols: 3, rows: 10, ec_cw: 16, left_rap: 15, center_rap: 15, right_rap: 15 },
    MicroPdfVariant { cols: 3, rows: 12, ec_cw: 18, left_rap: 25, center_rap: 25, right_rap: 25 },
    MicroPdfVariant { cols: 3, rows: 15, ec_cw: 21, left_rap: 37, center_rap: 37, right_rap: 37 },
    MicroPdfVariant { cols: 3, rows: 20, ec_cw: 26, left_rap: 1, center_rap: 17, right_rap: 33 },
    MicroPdfVariant { cols: 3, rows: 26, ec_cw: 32, left_rap: 1, center_rap: 9, right_rap: 17 },
    MicroPdfVariant { cols: 3, rows: 32, ec_cw: 38, left_rap: 21, center_rap: 29, right_rap: 37 },
    MicroPdfVariant { cols: 3, rows: 38, ec_cw: 44, left_rap: 15, center_rap: 31, right_rap: 47 },
    MicroPdfVariant { cols: 3, rows: 44, ec_cw: 50, left_rap: 1, center_rap: 25, right_rap: 49 },
    // 4 columns (11 variants)
    MicroPdfVariant { cols: 4, rows: 4, ec_cw: 8, left_rap: 47, center_rap: 19, right_rap: 43 },
    MicroPdfVariant { cols: 4, rows: 6, ec_cw: 12, left_rap: 1, center_rap: 1, right_rap: 1 },
    MicroPdfVariant { cols: 4, rows: 8, ec_cw: 14, left_rap: 7, center_rap: 7, right_rap: 7 },
    MicroPdfVariant { cols: 4, rows: 10, ec_cw: 16, left_rap: 15, center_rap: 15, right_rap: 15 },
    MicroPdfVariant { cols: 4, rows: 12, ec_cw: 18, left_rap: 25, center_rap: 25, right_rap: 25 },
    MicroPdfVariant { cols: 4, rows: 15, ec_cw: 21, left_rap: 37, center_rap: 37, right_rap: 37 },
    MicroPdfVariant { cols: 4, rows: 20, ec_cw: 26, left_rap: 1, center_rap: 17, right_rap: 33 },
    MicroPdfVariant { cols: 4, rows: 26, ec_cw: 32, left_rap: 1, center_rap: 9, right_rap: 17 },
    MicroPdfVariant { cols: 4, rows: 32, ec_cw: 38, left_rap: 21, center_rap: 29, right_rap: 37 },
    MicroPdfVariant { cols: 4, rows: 38, ec_cw: 44, left_rap: 15, center_rap: 31, right_rap: 47 },
    MicroPdfVariant { cols: 4, rows: 44, ec_cw: 50, left_rap: 1, center_rap: 25, right_rap: 49 },
];

/// ISO/IEC 24728 Table 2: 52 Side Row Address Patterns (10-bit masks, MSB left, 1=bar).
#[rustfmt::skip]
pub(crate) const SIDE_RAP: [u16; 52] = [
    802, 930, 946, 818, 882, 890, 826, 954, 922, 986, 970, 906, 778,
    794, 786, 914, 978, 982, 980, 916, 948, 932, 934, 942, 940, 936,
    808, 812, 814, 806, 822, 950, 918, 790, 788, 820, 884, 868, 870,
    878, 876, 872, 840, 856, 860, 862, 846, 844, 836, 838, 834, 866,
];

/// ISO/IEC 24728 Table 3: 52 Center Row Address Patterns (10-bit masks, MSB left, 1=bar).
#[rustfmt::skip]
pub(crate) const CENTER_RAP: [u16; 52] = [
    718, 590, 622, 558, 550, 566, 534, 530, 538, 570, 562, 546, 610,
    626, 634, 762, 754, 758, 630, 628, 612, 614, 582, 578, 706, 738,
    742, 740, 748, 620, 556, 552, 616, 744, 712, 716, 708, 710, 646,
    654, 652, 668, 664, 696, 688, 656, 720, 592, 600, 604, 732, 734,
];

const LATCH_TEXT: u16 = 900;
const LATCH_BYTE: u16 = 901;
const LATCH_NUMERIC: u16 = 902;
const LATCH_BYTE_6: u16 = 924;
const ECI_CHARSET: u16 = 927;
const ECI_UTF8: u16 = 26;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextSubmode {
    Alpha,
    Lower,
    Mixed,
    Punct,
}

fn codeword_patterns() -> &'static [[u32; 929]; 3] {
    static TABLE: OnceLock<[[u32; 929]; 3]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [[0u32; 929]; 3];
        for i in 0..SYMBOL_TABLE.len() {
            let entry = (CODEWORD_TABLE[i] - 1) as usize;
            let cluster = entry / 929;
            let cw = entry % 929;
            table[cluster][cw] = SYMBOL_TABLE[i];
        }
        table
    })
}

fn is_text_byte(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\r' | 32..=126)
}

fn text_submode_value(sub: TextSubmode, b: u8) -> Option<u16> {
    match sub {
        TextSubmode::Alpha => match b {
            b'A'..=b'Z' => Some(u16::from(b - b'A')),
            b' ' => Some(26),
            _ => None,
        },
        TextSubmode::Lower => match b {
            b'a'..=b'z' => Some(u16::from(b - b'a')),
            b' ' => Some(26),
            _ => None,
        },
        TextSubmode::Mixed => {
            const MIXED: &[u8; 25] = b"0123456789&\r\t,:#-.$/+%*=^";
            if b == b' ' {
                Some(26)
            } else {
                MIXED.iter().position(|&c| c == b).map(|i| i as u16)
            }
        }
        TextSubmode::Punct => {
            const PUNCT: &[u8; 29] = b";<>@[\\]_`~!\r\t,:\n-.$/\"|*()?{}'";
            PUNCT.iter().position(|&c| c == b).map(|i| i as u16)
        }
    }
}

fn encode_text_segment(bytes: &[u8], out: &mut Vec<u16>) {
    let mut sub = TextSubmode::Alpha;
    let mut vals: Vec<u16> = Vec::with_capacity(bytes.len() * 2);

    for (i, &b) in bytes.iter().enumerate() {
        if let Some(v) = text_submode_value(sub, b) {
            vals.push(v);
            continue;
        }
        let next = bytes.get(i + 1).copied();
        match sub {
            TextSubmode::Alpha => {
                if let Some(v) = text_submode_value(TextSubmode::Lower, b) {
                    vals.push(27); // LL
                    sub = TextSubmode::Lower;
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Mixed, b) {
                    vals.push(28); // ML
                    sub = TextSubmode::Mixed;
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Punct, b) {
                    if next.is_some_and(|n| text_submode_value(TextSubmode::Punct, n).is_some()) {
                        vals.push(28); // ML
                        vals.push(25); // PL
                        sub = TextSubmode::Punct;
                    } else {
                        vals.push(29); // PS
                    }
                    vals.push(v);
                }
            }
            TextSubmode::Lower => {
                if let Some(v) = text_submode_value(TextSubmode::Alpha, b) {
                    if next.is_some_and(|n| text_submode_value(TextSubmode::Alpha, n).is_some()) {
                        vals.push(28); // ML
                        vals.push(28); // AL
                        sub = TextSubmode::Alpha;
                    } else {
                        vals.push(27); // AS
                    }
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Mixed, b) {
                    vals.push(28); // ML
                    sub = TextSubmode::Mixed;
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Punct, b) {
                    if next.is_some_and(|n| text_submode_value(TextSubmode::Punct, n).is_some()) {
                        vals.push(28); // ML
                        vals.push(25); // PL
                        sub = TextSubmode::Punct;
                    } else {
                        vals.push(29); // PS
                    }
                    vals.push(v);
                }
            }
            TextSubmode::Mixed => {
                if let Some(v) = text_submode_value(TextSubmode::Alpha, b) {
                    vals.push(28); // AL
                    sub = TextSubmode::Alpha;
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Lower, b) {
                    vals.push(27); // LL
                    sub = TextSubmode::Lower;
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Punct, b) {
                    if next.is_some_and(|n| text_submode_value(TextSubmode::Punct, n).is_some()) {
                        vals.push(25); // PL
                        sub = TextSubmode::Punct;
                    } else {
                        vals.push(29); // PS
                    }
                    vals.push(v);
                }
            }
            TextSubmode::Punct => {
                vals.push(29); // AL
                sub = TextSubmode::Alpha;
                if let Some(v) = text_submode_value(TextSubmode::Alpha, b) {
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Lower, b) {
                    vals.push(27);
                    sub = TextSubmode::Lower;
                    vals.push(v);
                } else if let Some(v) = text_submode_value(TextSubmode::Mixed, b) {
                    vals.push(28);
                    sub = TextSubmode::Mixed;
                    vals.push(v);
                }
            }
        }
    }

    let mut idx = 0;
    while idx < vals.len() {
        let hi = vals[idx];
        let lo = vals.get(idx + 1).copied().unwrap_or(29);
        out.push(hi * 30 + lo);
        idx += 2;
    }
}

fn encode_numeric_segment(digits: &[u8], out: &mut Vec<u16>) {
    for chunk in digits.chunks(44) {
        // Compute base-900 representation of decimal number `1 || chunk`.
        let mut dec: Vec<u32> = Vec::with_capacity(chunk.len() + 1);
        dec.push(1);
        for &d in chunk {
            dec.push(u32::from(d - b'0'));
        }
        let mut cws = Vec::new();
        while !(dec.len() == 1 && dec[0] == 0) {
            let mut rem = 0u32;
            let mut quot = Vec::with_capacity(dec.len());
            for &digit in &dec {
                let cur = rem * 10 + digit;
                let q = cur / 900;
                rem = cur % 900;
                if !quot.is_empty() || q != 0 {
                    quot.push(q);
                }
            }
            cws.push(rem as u16);
            if quot.is_empty() {
                break;
            }
            dec = quot;
        }
        cws.reverse();
        out.extend(cws);
    }
}

fn encode_byte_segment(bytes: &[u8], out: &mut Vec<u16>) {
    let mut i = 0;
    while i + 6 <= bytes.len() {
        let mut val = 0u64;
        for &b in &bytes[i..i + 6] {
            val = (val << 8) | u64::from(b);
        }
        let mut group = [0u16; 5];
        for slot in group.iter_mut().rev() {
            *slot = (val % 900) as u16;
            val /= 900;
        }
        out.extend(group);
        i += 6;
    }
    for &b in &bytes[i..] {
        out.push(u16::from(b));
    }
}

fn count_consecutive_digits(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count()
}

fn count_text_run(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        if !is_text_byte(bytes[i]) {
            break;
        }
        if count_consecutive_digits(bytes, i) >= 13 {
            break;
        }
        i += 1;
    }
    i - start
}

fn count_byte_run(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len() {
        if count_consecutive_digits(bytes, i) >= 13 {
            break;
        }
        let text_len = count_text_run(bytes, i);
        if text_len >= 5 {
            break;
        }
        i += 1;
    }
    i - start
}

/// High-level MicroPDF417 compaction (ISO/IEC 24728 §5.4).
/// Initial mode is Text Compaction (Alpha submode); no Symbol Length Descriptor is emitted.
fn encode_high_level(text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    let needs_utf8 = text.chars().any(|c| u32::from(c) > 0xFF);
    let bytes: Vec<u8> = if needs_utf8 {
        out.push(ECI_CHARSET);
        out.push(ECI_UTF8);
        text.as_bytes().to_vec()
    } else {
        text.chars().map(|c| c as u8).collect()
    };

    let mut active_mode = LATCH_TEXT;
    let mut i = 0;
    while i < bytes.len() {
        let dig = count_consecutive_digits(&bytes, i);
        if dig >= 13 {
            out.push(LATCH_NUMERIC);
            encode_numeric_segment(&bytes[i..i + dig], &mut out);
            active_mode = LATCH_NUMERIC;
            i += dig;
            continue;
        }
        let txt = count_text_run(&bytes, i);
        if txt >= 5 || (txt > 0 && active_mode == LATCH_TEXT) {
            if active_mode != LATCH_TEXT {
                out.push(LATCH_TEXT);
            }
            encode_text_segment(&bytes[i..i + txt], &mut out);
            active_mode = LATCH_TEXT;
            i += txt;
            continue;
        }
        let bin = count_byte_run(&bytes, i).max(1);
        let latch = if bin.is_multiple_of(6) {
            LATCH_BYTE_6
        } else {
            LATCH_BYTE
        };
        out.push(latch);
        encode_byte_segment(&bytes[i..i + bin], &mut out);
        active_mode = LATCH_BYTE;
        i += bin;
    }
    out
}

/// Computes `ec_count` Reed-Solomon error-correction codewords over GF(929) for MicroPDF417.
fn rs_encode_gf929(data: &[u16], ec_count: usize) -> Vec<u16> {
    // Build generator g(x) = prod_{i=1..=ec_count} (x - 3^i) mod 929 in ascending degree order.
    let mut g = vec![0u32; ec_count + 1];
    g[0] = 1;
    let mut factor = 1u32;
    for deg in 1..=ec_count {
        factor = (factor * 3) % 929;
        for j in (1..=deg).rev() {
            let neg_term = (929 - (g[j] * factor) % 929) % 929;
            g[j] = (g[j - 1] + neg_term) % 929;
        }
        g[0] = (929 - (g[0] * factor) % 929) % 929;
    }

    let mut rem = vec![0u32; ec_count];
    for &d in data {
        let t = (u32::from(d) + rem[ec_count - 1]) % 929;
        for j in (1..ec_count).rev() {
            rem[j] = (rem[j - 1] + 929 - (t * g[j]) % 929) % 929;
        }
        rem[0] = (929 - (t * g[0]) % 929) % 929;
    }

    let mut ec = Vec::with_capacity(ec_count);
    for j in (0..ec_count).rev() {
        ec.push(((929 - rem[j]) % 929) as u16);
    }
    ec
}

fn select_variant(
    data_len: usize,
    req_cols: Option<usize>,
    req_rows: Option<usize>,
) -> Result<MicroPdfVariant> {
    match (req_cols, req_rows) {
        (Some(c), Some(r)) => {
            let v = VARIANTS
                .iter()
                .copied()
                .find(|v| v.cols == c && v.rows == r)
                .ok_or_else(|| anyhow::anyhow!("不支持 {c} 列 × {r} 行"))?;
            ensure!(data_len <= v.data_capacity(), "内容超出所选尺寸容量");
            Ok(v)
        }
        (Some(c), None) => VARIANTS
            .iter()
            .copied()
            .filter(|v| v.cols == c && v.data_capacity() >= data_len)
            .min_by_key(|v| v.rows)
            .ok_or_else(|| anyhow::anyhow!("内容超出 {c} 列的容量")),
        (None, Some(r)) => {
            let valid_row = VARIANTS.iter().any(|v| v.rows == r);
            ensure!(valid_row, "不支持 {r} 行");
            VARIANTS
                .iter()
                .copied()
                .filter(|v| v.rows == r && v.data_capacity() >= data_len)
                .min_by_key(|v| v.cols)
                .ok_or_else(|| anyhow::anyhow!("内容超出 {r} 行的容量"))
        }
        (None, None) => VARIANTS
            .iter()
            .copied()
            .filter(|v| v.data_capacity() >= data_len)
            .min_by_key(|v| (v.row_modules() * v.rows, v.cols, v.rows))
            .ok_or_else(|| anyhow::anyhow!("内容超出最大容量")),
    }
}

fn push_bits_msb(row: &mut Vec<bool>, pattern: u32, width: usize) {
    for shift in (0..width).rev() {
        row.push(((pattern >> shift) & 1) != 0);
    }
}

/// Builds the module matrix `(row_modules, rows, modules)` for MicroPDF417.
pub(crate) fn encode_micropdf417_matrix(
    text: &str,
    req_cols: Option<usize>,
    req_rows: Option<usize>,
) -> Result<(usize, usize, Vec<bool>, MicroPdfVariant)> {
    ensure!(!text.is_empty(), "条码内容不能为空");
    let mut data = encode_high_level(text);
    let variant = select_variant(data.len(), req_cols, req_rows)?;
    let cap = variant.data_capacity();
    data.resize(cap, LATCH_TEXT);
    let ec = rs_encode_gf929(&data, variant.ec_cw);
    let mut all_cw = data;
    all_cw.extend(ec);
    debug_assert_eq!(all_cw.len(), variant.cols * variant.rows);

    let patterns = codeword_patterns();
    let row_w = variant.row_modules();
    let mut modules = Vec::with_capacity(row_w * variant.rows);

    for r in 0..variant.rows {
        let left_rap = ((variant.left_rap - 1 + r) % 52) + 1;
        let right_rap = ((variant.right_rap - 1 + r) % 52) + 1;
        let cluster = (left_rap - 1) % 3;
        let base = r * variant.cols;

        push_bits_msb(&mut modules, u32::from(SIDE_RAP[left_rap - 1]), 10);
        match variant.cols {
            1 => {
                push_bits_msb(&mut modules, patterns[cluster][all_cw[base] as usize], 17);
            }
            2 => {
                push_bits_msb(&mut modules, patterns[cluster][all_cw[base] as usize], 17);
                push_bits_msb(
                    &mut modules,
                    patterns[cluster][all_cw[base + 1] as usize],
                    17,
                );
            }
            3 => {
                let center_rap = ((variant.center_rap - 1 + r) % 52) + 1;
                push_bits_msb(&mut modules, patterns[cluster][all_cw[base] as usize], 17);
                push_bits_msb(&mut modules, u32::from(CENTER_RAP[center_rap - 1]), 10);
                push_bits_msb(
                    &mut modules,
                    patterns[cluster][all_cw[base + 1] as usize],
                    17,
                );
                push_bits_msb(
                    &mut modules,
                    patterns[cluster][all_cw[base + 2] as usize],
                    17,
                );
            }
            4 => {
                let center_rap = ((variant.center_rap - 1 + r) % 52) + 1;
                push_bits_msb(&mut modules, patterns[cluster][all_cw[base] as usize], 17);
                push_bits_msb(
                    &mut modules,
                    patterns[cluster][all_cw[base + 1] as usize],
                    17,
                );
                push_bits_msb(&mut modules, u32::from(CENTER_RAP[center_rap - 1]), 10);
                push_bits_msb(
                    &mut modules,
                    patterns[cluster][all_cw[base + 2] as usize],
                    17,
                );
                push_bits_msb(
                    &mut modules,
                    patterns[cluster][all_cw[base + 3] as usize],
                    17,
                );
            }
            _ => bail!("MicroPDF417 列数须为 1–4"),
        }
        push_bits_msb(&mut modules, u32::from(SIDE_RAP[right_rap - 1]), 10);
        modules.push(true); // Final stop bar (1X)
    }

    Ok((row_w, variant.rows, modules, variant))
}

/// Encodes MicroPDF417 to a `GrayImage` with 1X quiet zone and 2X row height (ISO/IEC 24728 §5.8.2).
/// Returns `(image, symbol_height_px)`.
pub(crate) fn encode_micropdf417(
    text: &str,
    req_cols: Option<usize>,
    req_rows: Option<usize>,
    scale: u32,
) -> Result<(GrayImage, u32)> {
    let (row_w, rows, modules, _) = encode_micropdf417_matrix(text, req_cols, req_rows)?;
    let row_h = scale * 2;
    let quiet = scale;
    let sym_w = (row_w as u32) * scale;
    let sym_h = (rows as u32) * row_h;
    let img_w = sym_w + 2 * quiet;
    let img_h = sym_h + 2 * quiet;
    ensure!(
        u64::from(img_w) * u64::from(img_h) <= 4_000_000,
        "条码图像过大"
    );

    let mut image = GrayImage::from_pixel(img_w, img_h, Luma([255]));
    for r in 0..rows {
        let py0 = quiet + (r as u32) * row_h;
        for c in 0..row_w {
            if modules[r * row_w + c] {
                let px0 = quiet + (c as u32) * scale;
                for dy in 0..row_h {
                    for dx in 0..scale {
                        image.put_pixel(px0 + dx, py0 + dy, Luma([0]));
                    }
                }
            }
        }
    }
    Ok((image, sym_h))
}
