//! ISO/IEC 24724 §7.2.5.5 General-purpose field compaction & GS1 Expanded input validation.

use super::databar::gs1_gtin_check_digit;
use anyhow::{Result, ensure};

const GF_ALPHANUM_PUNCS: &[u8] = b"*,-./";
const GF_ISOIEC_PUNCS: &[u8] = b"!\"%&'()*+,-./:;<=>?_ ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GfMode {
    Numeric,
    Alphanumeric,
    IsoIec,
}

pub(crate) fn gf_char_type(b: u8) -> Option<GfMode> {
    if b == 0x1d || b.is_ascii_digit() {
        Some(GfMode::Numeric)
    } else if b.is_ascii_uppercase() || GF_ALPHANUM_PUNCS.contains(&b) {
        Some(GfMode::Alphanumeric)
    } else if b.is_ascii_lowercase() || GF_ISOIEC_PUNCS.contains(&b) {
        Some(GfMode::IsoIec)
    } else {
        None
    }
}

fn gf_next(data: &[u8], start: usize, count: usize, t1: GfMode, t2: Option<GfMode>) -> bool {
    if start + count > data.len() {
        return false;
    }
    data[start..start + count].iter().all(|&b| {
        let Some(t) = gf_char_type(b) else {
            return false;
        };
        t == t1 || t2 == Some(t)
    })
}

fn gf_next_terminate(data: &[u8], start: usize, min: usize, max: usize, t: GfMode) -> bool {
    let rem = data.len().saturating_sub(start);
    rem >= min && rem <= max && data[start..].iter().all(|&b| gf_char_type(b) == Some(t))
}

fn gf_next_none(data: &[u8], start: usize, count: usize, forbidden: GfMode) -> bool {
    let end = (start + count).min(data.len());
    data[start..end]
        .iter()
        .all(|&b| gf_char_type(b) != Some(forbidden))
}

pub(crate) fn push_bits(bits: &mut Vec<bool>, value: u32, width: usize) {
    for shift in (0..width).rev() {
        bits.push(((value >> shift) & 1) != 0);
    }
}

/// ISO/IEC 24724 §7.2.5.5 General-purpose data compaction.
pub(crate) fn encode_general_field(
    data: &[u8],
    bits: &mut Vec<bool>,
) -> Result<(GfMode, Option<u8>)> {
    let mut mode = GfMode::Numeric;
    let mut last_digit = None;
    let mut i = 0;

    while i < data.len() {
        let ch = data[i];
        let Some(ch_type) = gf_char_type(ch) else {
            anyhow::bail!("内容包含不支持的字符 '{}'", ch as char);
        };
        match mode {
            GfMode::Numeric => {
                if i + 1 < data.len() {
                    if ch_type != GfMode::Numeric
                        || gf_char_type(data[i + 1]) != Some(GfMode::Numeric)
                    {
                        push_bits(bits, 0, 4); // Alphanumeric latch "0000"
                        mode = GfMode::Alphanumeric;
                    } else {
                        let d1 = if ch == 0x1d { 10 } else { u32::from(ch - b'0') };
                        let d2 = if data[i + 1] == 0x1d {
                            10
                        } else {
                            u32::from(data[i + 1] - b'0')
                        };
                        push_bits(bits, 11 * d1 + d2 + 8, 7);
                        i += 2;
                    }
                } else if ch_type != GfMode::Numeric {
                    push_bits(bits, 0, 4);
                    mode = GfMode::Alphanumeric;
                } else {
                    last_digit = Some(ch);
                    i += 1;
                }
            }
            GfMode::Alphanumeric => {
                if ch == 0x1d {
                    push_bits(bits, 15, 5); // FNC1 + numeric latch "01111"
                    mode = GfMode::Numeric;
                    i += 1;
                } else if ch_type == GfMode::IsoIec {
                    push_bits(bits, 4, 5); // ISO/IEC 646 latch "00100"
                    mode = GfMode::IsoIec;
                } else if gf_next(data, i, 6, GfMode::Numeric, None)
                    || gf_next_terminate(data, i, 4, 5, GfMode::Numeric)
                {
                    push_bits(bits, 0, 3); // Numeric latch "000"
                    mode = GfMode::Numeric;
                } else if ch.is_ascii_digit() {
                    push_bits(bits, u32::from(ch - 43), 5);
                    i += 1;
                } else if ch.is_ascii_uppercase() {
                    push_bits(bits, u32::from(ch - 33), 6);
                    i += 1;
                } else {
                    let pos = GF_ALPHANUM_PUNCS
                        .iter()
                        .position(|&p| p == ch)
                        .expect("alphanumeric punctuation checked");
                    push_bits(bits, (pos as u32) + 58, 6);
                    i += 1;
                }
            }
            GfMode::IsoIec => {
                if ch == 0x1d {
                    push_bits(bits, 15, 5); // FNC1 + numeric latch "01111"
                    mode = GfMode::Numeric;
                    i += 1;
                } else {
                    let next_10_not_iso = gf_next_none(data, i, 10, GfMode::IsoIec);
                    if next_10_not_iso && gf_next(data, i, 4, GfMode::Numeric, None) {
                        push_bits(bits, 0, 3); // Numeric latch "000"
                        mode = GfMode::Numeric;
                    } else if next_10_not_iso
                        && gf_next(data, i, 5, GfMode::Alphanumeric, Some(GfMode::Numeric))
                    {
                        push_bits(bits, 4, 5); // Alphanumeric latch "00100"
                        mode = GfMode::Alphanumeric;
                    } else if ch.is_ascii_digit() {
                        push_bits(bits, u32::from(ch - 43), 5);
                        i += 1;
                    } else if ch.is_ascii_uppercase() {
                        push_bits(bits, u32::from(ch - 1), 7);
                        i += 1;
                    } else if ch.is_ascii_lowercase() {
                        push_bits(bits, u32::from(ch - 7), 7);
                        i += 1;
                    } else {
                        let pos = GF_ISOIEC_PUNCS
                            .iter()
                            .position(|&p| p == ch)
                            .expect("iso646 punctuation checked");
                        push_bits(bits, (pos as u32) + 232, 8);
                        i += 1;
                    }
                }
            }
        }
    }
    Ok((mode, last_digit))
}

pub(crate) fn parse_digits(slice: &[u8]) -> Option<u32> {
    if slice.is_empty() || !slice.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut val = 0_u32;
    for &b in slice {
        val = val * 10 + u32::from(b - b'0');
    }
    Some(val)
}

pub(crate) fn parse_exp_date(source: &[u8], pos: usize) -> Option<u32> {
    if pos + 6 > source.len() {
        return None;
    }
    let yy = parse_digits(&source[pos..pos + 2])?;
    let mm = parse_digits(&source[pos + 2..pos + 4])?;
    let dd = parse_digits(&source[pos + 4..pos + 6])?;
    if mm == 0 || mm > 12 || dd > 31 {
        return None;
    }
    Some(yy * 384 + (mm - 1) * 32 + dd)
}

/// Normalizes GS1 Expanded element string using the platform's existing GS1 input convention
/// (no parentheses; `<GS>` or ASCII 29 field separator).
pub(crate) fn normalize_expanded_input(
    text: &str,
    check_digit: bool,
    prepend_ai01: bool,
) -> Result<(Vec<u8>, String)> {
    let raw = text.replace("<GS>", "\u{1d}");
    ensure!(!raw.is_empty(), "条码内容不能为空");
    ensure!(
        !raw.contains('(') && !raw.contains(')'),
        "请输入不含括号的 GS1 内容，分隔用 <GS>"
    );
    ensure!(
        raw.bytes().all(|b| gf_char_type(b).is_some()),
        "内容包含不支持的字符"
    );

    let full = if prepend_ai01 {
        let bytes = raw.as_bytes();
        if bytes.len() == 13 && bytes.iter().all(u8::is_ascii_digit) {
            ensure!(check_digit, "关闭校验位时须输入完整 14 位数字");
            let cd = gs1_gtin_check_digit(bytes);
            format!("01{raw}{}", cd as char)
        } else {
            ensure!(
                bytes.len() >= 14 && bytes[..14].iter().all(u8::is_ascii_digit),
                "已勾选加 (01)，须以 13 或 14 位数字开头"
            );
            format!("01{raw}")
        }
    } else {
        raw
    };

    for part in full.split('\u{1d}') {
        ensure!(
            part.len() >= 2 && part.as_bytes()[..2].iter().all(u8::is_ascii_digit),
            "每段须以两位 AI 数字开头"
        );
    }

    let bytes = full.as_bytes();
    ensure!(bytes.len() <= 77, "条码内容超出 77 字符上限");

    if bytes.starts_with(b"01") {
        ensure!(
            bytes.len() >= 16 && bytes[2..16].iter().all(u8::is_ascii_digit),
            "01 后须紧跟 14 位数字"
        );
        let expected = gs1_gtin_check_digit(&bytes[2..15]);
        ensure!(
            bytes[15] == expected,
            "第 14 位校验码错误，应为 {}",
            expected as char
        );
    }

    let hri = full.replace('\u{1d}', " ");
    Ok((bytes.to_vec(), hri))
}
