//! Custom 1D barcode encoders (supporting optional check digits, wide/narrow bar ratios,
//! and NW-7/Codabar start/stop codes) plus monochrome 5×7 ASCII bitmap HRI rendering.

use anyhow::{Result, ensure};
use image::{GrayImage, Luma};

/// Converts a validated wide/narrow ratio (`2.0`, `2.5`, or `3.0`) and narrow bar pixel width
/// into exact integer `(narrow_px, wide_px)` pixel widths without silent scaling distortion.
pub(crate) fn resolve_bar_widths(narrow_px: u32, wide_ratio: f64) -> Result<(usize, usize)> {
    let narrow = narrow_px as usize;
    if (wide_ratio - 2.0).abs() < 1e-9 {
        Ok((narrow, narrow * 2))
    } else if (wide_ratio - 3.0).abs() < 1e-9 {
        Ok((narrow, narrow * 3))
    } else if (wide_ratio - 2.5).abs() < 1e-9 {
        ensure!(
            narrow_px.is_multiple_of(2),
            "宽/窄条比 2.5 时窄条像素数须为偶数"
        );
        Ok((narrow, (narrow / 2) * 5))
    } else {
        anyhow::bail!("宽/窄条比仅支持 2.0、2.5 或 3.0")
    }
}

/// Encoded 1D pixel row (exact pixel widths already applied) + HRI string.
pub(crate) struct OneDRow {
    pub(crate) pixels: Vec<bool>,
    pub(crate) hri_text: String,
}

// ISO/IEC 16388 Code 39 standard alphabet and 9-bit bar/space encodings (1 = wide, 0 = narrow).
const CODE39_ALPHABET: &[u8; 43] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%";
const CODE39_ENCODINGS: [u16; 43] = [
    0x034, 0x121, 0x061, 0x160, 0x031, 0x130, 0x070, 0x025, 0x124, 0x064, // 0-9
    0x109, 0x049, 0x148, 0x019, 0x118, 0x058, 0x00D, 0x10C, 0x04C, 0x01C, // A-J
    0x103, 0x043, 0x142, 0x013, 0x112, 0x052, 0x007, 0x106, 0x046, 0x016, // K-T
    0x181, 0x0C1, 0x1C0, 0x091, 0x190, 0x0D0, 0x085, 0x184, 0x0C4, 0x0A8, // U-$
    0x0A2, 0x08A, 0x02A, // /+%
];
const CODE39_ASTERISK: u16 = 0x094;

fn code39_to_extended(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        let code = ch as u32;
        ensure!(code <= 127, "Code 39 不支持字符 '{ch}'");
        match ch {
            '\u{0000}' => out.push_str("%U"),
            ' ' | '-' | '.' => out.push(ch),
            '@' => out.push_str("%V"),
            '`' => out.push_str("%W"),
            _ if code <= 26 => {
                out.push('$');
                out.push(char::from_u32(b'A' as u32 + (code - 1)).unwrap());
            }
            _ if code < 32 => {
                out.push('%');
                out.push(char::from_u32(b'A' as u32 + (code - 27)).unwrap());
            }
            _ if ch <= ',' || ch == '/' || ch == ':' => {
                out.push('/');
                out.push(char::from_u32(b'A' as u32 + (code - 33)).unwrap());
            }
            '0'..='9' | 'A'..='Z' => out.push(ch),
            _ if ch <= '?' => {
                out.push('%');
                out.push(char::from_u32(b'F' as u32 + (code - 59)).unwrap());
            }
            _ if ch <= '_' => {
                out.push('%');
                out.push(char::from_u32(b'K' as u32 + (code - 91)).unwrap());
            }
            'a'..='z' => {
                out.push('+');
                out.push(char::from_u32(b'A' as u32 + (code - 97)).unwrap());
            }
            _ => {
                out.push('%');
                out.push(char::from_u32(b'P' as u32 + (code - 123)).unwrap());
            }
        }
    }
    Ok(out)
}

fn push_code39_char(pixels: &mut Vec<bool>, pattern: u16, narrow: usize, wide: usize) {
    for bit in 0..9 {
        let is_bar = bit % 2 == 0;
        let is_wide = (pattern & (1 << (8 - bit))) != 0;
        let w = if is_wide { wide } else { narrow };
        pixels.extend(std::iter::repeat_n(is_bar, w));
    }
}

pub(crate) fn encode_code39(
    text: &str,
    narrow_px: u32,
    wide_ratio: f64,
    check_digit: bool,
) -> Result<OneDRow> {
    let (narrow, wide) = resolve_bar_widths(narrow_px, wide_ratio)?;
    ensure!(!text.contains('*'), "Code 39 内容不能包含 '*'");
    let mut encoded = if text.bytes().all(|b| CODE39_ALPHABET.contains(&b)) {
        text.to_owned()
    } else {
        code39_to_extended(text)?
    };
    ensure!(encoded.len() <= 80, "Code 39 编码超过 80 字符");

    let mut check_char = None;
    if check_digit {
        let sum: usize = encoded
            .bytes()
            .map(|b| CODE39_ALPHABET.iter().position(|&c| c == b).unwrap())
            .sum();
        let ch = CODE39_ALPHABET[sum % 43] as char;
        encoded.push(ch);
        check_char = Some(ch);
    }

    let mut pixels = Vec::new();
    push_code39_char(&mut pixels, CODE39_ASTERISK, narrow, wide);
    pixels.extend(std::iter::repeat_n(false, narrow));
    for b in encoded.bytes() {
        let idx = CODE39_ALPHABET.iter().position(|&c| c == b).unwrap();
        push_code39_char(&mut pixels, CODE39_ENCODINGS[idx], narrow, wide);
        pixels.extend(std::iter::repeat_n(false, narrow));
    }
    push_code39_char(&mut pixels, CODE39_ASTERISK, narrow, wide);

    let hri_text = match check_char {
        Some(c) => format!("*{text}{c}*"),
        None => format!("*{text}*"),
    };
    Ok(OneDRow { pixels, hri_text })
}

// ISO/IEC 16390 Interleaved 2 of 5 patterns (`true` = wide, `false` = narrow).
const ITF_PATTERNS: [[bool; 5]; 10] = [
    [false, false, true, true, false], // 0
    [true, false, false, false, true], // 1
    [false, true, false, false, true], // 2
    [true, true, false, false, false], // 3
    [false, false, true, false, true], // 4
    [true, false, true, false, false], // 5
    [false, true, true, false, false], // 6
    [false, false, false, true, true], // 7
    [true, false, false, true, false], // 8
    [false, true, false, true, false], // 9
];

fn itf_mod10_check_digit(digits: &[u8]) -> u8 {
    // From right to left, digit adjacent to check digit gets weight 3, then 1, 3, 1...
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(idx, &b)| {
            let d = u32::from(b - b'0');
            if idx % 2 == 0 { d * 3 } else { d }
        })
        .sum();
    b'0' + ((10 - (sum % 10)) % 10) as u8
}

pub(crate) fn encode_itf(
    text: &str,
    narrow_px: u32,
    wide_ratio: f64,
    check_digit: bool,
) -> Result<OneDRow> {
    let (narrow, wide) = resolve_bar_widths(narrow_px, wide_ratio)?;
    ensure!(
        !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()),
        "ITF 仅支持数字 0–9"
    );
    let mut full = text.to_owned();
    if check_digit {
        ensure!(full.len() % 2 == 1, "启用校验位时 ITF 须输入奇数位数字");
        full.push(itf_mod10_check_digit(full.as_bytes()) as char);
    } else {
        ensure!(full.len().is_multiple_of(2), "ITF 须输入偶数位数字");
    }
    ensure!(full.len() <= 80, "ITF 最多 80 位数字");

    let mut pixels = Vec::new();
    // Start pattern: N bar, N space, N bar, N space.
    for i in 0..4 {
        pixels.extend(std::iter::repeat_n(i % 2 == 0, narrow));
    }
    for pair in full.as_bytes().as_chunks::<2>().0 {
        let d1 = usize::from(pair[0] - b'0');
        let d2 = usize::from(pair[1] - b'0');
        for j in 0..5 {
            let bar_w = if ITF_PATTERNS[d1][j] { wide } else { narrow };
            let space_w = if ITF_PATTERNS[d2][j] { wide } else { narrow };
            pixels.extend(std::iter::repeat_n(true, bar_w));
            pixels.extend(std::iter::repeat_n(false, space_w));
        }
    }
    // Stop pattern: W bar, N space, N bar.
    pixels.extend(std::iter::repeat_n(true, wide));
    pixels.extend(std::iter::repeat_n(false, narrow));
    pixels.extend(std::iter::repeat_n(true, narrow));

    Ok(OneDRow {
        pixels,
        hri_text: full,
    })
}

// AIM USS-Codabar / NW-7 table (verified against rxing 0.9.4 oned_constants::coda_bar).
const CODABAR_ALPHABET: &[u8; 20] = b"0123456789-$:/.+ABCD";
const CODABAR_ENCODINGS: [u8; 20] = [
    0x03, 0x06, 0x09, 0x60, 0x12, 0x42, 0x21, 0x24, 0x30, 0x48, // 0-9
    0x0c, 0x18, 0x45, 0x51, 0x54, 0x15, 0x1A, 0x29, 0x0B, 0x0E, // -$:/.+ABCD
];
pub(crate) const NW7_GUARD_CHARS: &[char] = &['A', 'B', 'C', 'D', 'T', 'N', '*', 'E'];

fn normalize_nw7_guard(ch: char) -> Result<u8> {
    match ch.to_ascii_uppercase() {
        'A' | 'T' => Ok(b'A'),
        'B' | 'N' => Ok(b'B'),
        'C' | '*' => Ok(b'C'),
        'D' | 'E' => Ok(b'D'),
        _ => anyhow::bail!("NW-7 起止码仅支持 A/B/C/D/T/N/*/E"),
    }
}

fn is_nw7_guard(ch: char) -> bool {
    NW7_GUARD_CHARS.contains(&ch.to_ascii_uppercase())
}

pub(crate) fn encode_codabar(
    text: &str,
    narrow_px: u32,
    wide_ratio: f64,
    check_digit: bool,
    start_code: Option<char>,
    stop_code: Option<char>,
) -> Result<OneDRow> {
    let (narrow, wide) = resolve_bar_widths(narrow_px, wide_ratio)?;
    ensure!(!text.is_empty(), "NW-7 内容不能为空");

    let chars: Vec<char> = text.chars().collect();
    let first = chars[0].to_ascii_uppercase();
    let last = *chars.last().unwrap();
    let last_up = last.to_ascii_uppercase();

    let (start_disp, stop_disp, body_slice): (char, char, &[char]) =
        if start_code.is_some() || stop_code.is_some() {
            ensure!(
                !is_nw7_guard(first) && !is_nw7_guard(last_up),
                "内容已含起止码，请设为自动"
            );
            let s = start_code.unwrap_or('A').to_ascii_uppercase();
            let e = stop_code.unwrap_or('A').to_ascii_uppercase();
            let _ = normalize_nw7_guard(s)?;
            let _ = normalize_nw7_guard(e)?;
            (s, e, &chars[..])
        } else if chars.len() >= 2 && (is_nw7_guard(first) || is_nw7_guard(last_up)) {
            ensure!(
                is_nw7_guard(first) && is_nw7_guard(last_up),
                "NW-7 起止码须成对提供"
            );
            (first, last_up, &chars[1..chars.len() - 1])
        } else {
            ('A', 'A', &chars[..])
        };

    ensure!(!body_slice.is_empty(), "NW-7 有效数据不能为空");
    let mut body_bytes = Vec::with_capacity(body_slice.len());
    for &ch in body_slice {
        let ok = ch.is_ascii_digit() || matches!(ch, '-' | '$' | ':' | '/' | '.' | '+');
        ensure!(ok, "NW-7 不支持字符 '{ch}'");
        body_bytes.push(ch as u8);
    }

    let start_enc = normalize_nw7_guard(start_disp)?;
    let stop_enc = normalize_nw7_guard(stop_disp)?;

    let mut symbols = Vec::with_capacity(body_bytes.len() + 3);
    symbols.push(start_enc);
    symbols.extend_from_slice(&body_bytes);

    let mut check_disp = None;
    if check_digit {
        let mut sum = 0_usize;
        for &b in symbols.iter().chain(std::iter::once(&stop_enc)) {
            sum += CODABAR_ALPHABET.iter().position(|&c| c == b).unwrap();
        }
        let check_b = CODABAR_ALPHABET[(16 - (sum % 16)) % 16];
        symbols.push(check_b);
        check_disp = Some(check_b as char);
    }
    symbols.push(stop_enc);

    let mut pixels = Vec::new();
    for (idx, &sym) in symbols.iter().enumerate() {
        let pos = CODABAR_ALPHABET.iter().position(|&c| c == sym).unwrap();
        let code = CODABAR_ENCODINGS[pos];
        for bit in 0..7 {
            let is_bar = bit % 2 == 0;
            let is_wide = (code & (1 << (6 - bit))) != 0;
            let w = if is_wide { wide } else { narrow };
            for _ in 0..w {
                pixels.push(is_bar);
            }
        }
        if idx + 1 < symbols.len() {
            pixels.extend(std::iter::repeat_n(false, narrow));
        }
    }

    let body_str: String = body_slice.iter().collect();
    let hri_text = match check_disp {
        Some(c) => format!("{start_disp}{body_str}{c}{stop_disp}"),
        None => format!("{start_disp}{body_str}{stop_disp}"),
    };
    Ok(OneDRow { pixels, hri_text })
}

/// Computes EAN/UPC full HRI text (including check digit if input omitted it).
pub(crate) fn upc_ean_hri(symbology: &str, text: &str) -> String {
    let need_check = matches!(
        (symbology, text.len()),
        ("EAN_13", 12) | ("EAN_8", 7) | ("UPC_A", 11)
    );
    if !need_check || !text.bytes().all(|b| b.is_ascii_digit()) {
        return text.to_owned();
    }
    let sum: u32 = text
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i % 2 == 0 { d * 3 } else { d }
        })
        .sum();
    let cd = char::from_u32(b'0' as u32 + ((10 - (sum % 10)) % 10)).unwrap();
    format!("{text}{cd}")
}

/// Crisp 5×7 monochrome bitmap glyphs for printable ASCII (0x20..=0x7E), 7 rows of 5 bits (MSB=left).
fn glyph_5x7(ch: u8) -> [u8; 7] {
    match ch {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        b'"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'#' => [0x0A, 0x1F, 0x0A, 0x0A, 0x1F, 0x0A, 0x00],
        b'$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        b'%' => [0x19, 0x1A, 0x02, 0x04, 0x08, 0x0B, 0x13],
        b'&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        b'\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        b'(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        b')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        b'*' => [0x00, 0x04, 0x15, 0x0E, 0x15, 0x04, 0x00],
        b'+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        b',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        b'-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        b'/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        b'0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        b'1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        b'3' => [0x1F, 0x02, 0x04, 0x06, 0x01, 0x11, 0x0E],
        b'4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        b'5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        b'6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        b'7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        b'8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        b'9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        b':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        b';' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x04, 0x08],
        b'<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        b'=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        b'>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        b'?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        b'@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        b'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        b'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        b'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        b'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        b'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        b'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        b'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        b'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        b'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        b'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        b'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        b'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        b'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        b'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        b'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        b'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        b'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        b'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        b'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        b'[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        b'\\' => [0x10, 0x08, 0x08, 0x04, 0x02, 0x02, 0x01],
        b']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        b'^' => [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        b'`' => [0x08, 0x04, 0x02, 0x00, 0x00, 0x00, 0x00],
        b'a' => [0x00, 0x00, 0x0E, 0x01, 0x0F, 0x11, 0x0F],
        b'b' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        b'c' => [0x00, 0x00, 0x0E, 0x10, 0x10, 0x11, 0x0E],
        b'd' => [0x01, 0x01, 0x0F, 0x11, 0x11, 0x11, 0x0F],
        b'e' => [0x00, 0x00, 0x0E, 0x11, 0x1F, 0x10, 0x0E],
        b'f' => [0x06, 0x08, 0x1C, 0x08, 0x08, 0x08, 0x08],
        b'g' => [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x0E],
        b'h' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x11],
        b'i' => [0x04, 0x00, 0x0C, 0x04, 0x04, 0x04, 0x0E],
        b'j' => [0x02, 0x00, 0x06, 0x02, 0x02, 0x12, 0x0C],
        b'k' => [0x10, 0x10, 0x12, 0x14, 0x18, 0x14, 0x12],
        b'l' => [0x0C, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'm' => [0x00, 0x00, 0x1A, 0x15, 0x15, 0x11, 0x11],
        b'n' => [0x00, 0x00, 0x1E, 0x11, 0x11, 0x11, 0x11],
        b'o' => [0x00, 0x00, 0x0E, 0x11, 0x11, 0x11, 0x0E],
        b'p' => [0x00, 0x00, 0x1E, 0x11, 0x1E, 0x10, 0x10],
        b'q' => [0x00, 0x00, 0x0F, 0x11, 0x0F, 0x01, 0x01],
        b'r' => [0x00, 0x00, 0x16, 0x19, 0x10, 0x10, 0x10],
        b's' => [0x00, 0x00, 0x0F, 0x10, 0x0E, 0x01, 0x1E],
        b't' => [0x08, 0x08, 0x1C, 0x08, 0x08, 0x09, 0x06],
        b'u' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x13, 0x0D],
        b'v' => [0x00, 0x00, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'w' => [0x00, 0x00, 0x11, 0x11, 0x15, 0x15, 0x0A],
        b'x' => [0x00, 0x00, 0x11, 0x0A, 0x04, 0x0A, 0x11],
        b'y' => [0x00, 0x00, 0x11, 0x11, 0x0F, 0x01, 0x0E],
        b'z' => [0x00, 0x00, 0x1F, 0x02, 0x04, 0x08, 0x1F],
        b'{' => [0x02, 0x04, 0x04, 0x08, 0x04, 0x04, 0x02],
        b'|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'}' => [0x08, 0x04, 0x04, 0x02, 0x04, 0x04, 0x08],
        b'~' => [0x00, 0x00, 0x08, 0x15, 0x02, 0x00, 0x00],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}

/// Appends crisp monochrome (0/255) HRI text centered below a barcode image.
/// Keeps the original barcode image width (or expands horizontally with white padding if HRI is wider)
/// so quiet zones around the bars remain completely untouched.
pub(crate) fn append_hri_caption(
    barcode_img: &GrayImage,
    hri_text: &str,
    module_px: u32,
) -> Result<GrayImage> {
    let chars: Vec<u8> = hri_text
        .bytes()
        .map(|b| if (0x20..=0x7E).contains(&b) { b } else { b'?' })
        .collect();
    if chars.is_empty() {
        return Ok(barcode_img.clone());
    }
    let (bw, bh) = barcode_img.dimensions();
    // Pick the largest integer glyph scale up to `module_px.clamp(1, 3)` that fits within `bw`,
    // falling back to 1x (and expanding width cleanly if the caption is still wider than the bars).
    let max_font_scale = module_px.clamp(1, 3);
    let mut font_scale = 1_u32;
    for candidate in (1..=max_font_scale).rev() {
        let needed_w = (chars.len() as u32) * 6 * candidate + 4;
        if needed_w <= bw {
            font_scale = candidate;
            break;
        }
    }
    let text_w = (chars.len() as u32) * 6 * font_scale - font_scale;
    let text_h = 7 * font_scale;
    let gap = (module_px * 2).clamp(2, 6);
    let bottom_pad = (module_px * 2).clamp(2, 6);

    let out_w = bw.max(text_w + 8);
    let out_h = bh + gap + text_h + bottom_pad;
    ensure!(
        u64::from(out_w) * u64::from(out_h) <= 4_000_000,
        "条码图像过大"
    );

    let mut out = GrayImage::from_pixel(out_w, out_h, Luma([255]));
    let x_offset = (out_w - bw) / 2;
    for y in 0..bh {
        for x in 0..bw {
            out.put_pixel(x + x_offset, y, *barcode_img.get_pixel(x, y));
        }
    }

    let text_x0 = (out_w - text_w) / 2;
    let text_y0 = bh + gap;
    for (idx, &ch) in chars.iter().enumerate() {
        let glyph = glyph_5x7(ch);
        let gx = text_x0 + (idx as u32) * 6 * font_scale;
        for (row, &bits) in glyph.iter().enumerate() {
            for col in 0..5_u32 {
                if (bits & (1 << (4 - col))) != 0 {
                    for dy in 0..font_scale {
                        for dx in 0..font_scale {
                            out.put_pixel(
                                gx + col * font_scale + dx,
                                text_y0 + (row as u32) * font_scale + dy,
                                Luma([0]),
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}
