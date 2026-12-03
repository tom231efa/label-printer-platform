//! Shared primitives for in-house QR-family 2D barcode encoders (Micro QR, rMQR, QR Model 1).

use anyhow::{Result, bail, ensure};
use image::{GrayImage, Luma};
use rxing::common::reedsolomon::{PredefinedGenericGF, ReedSolomonEncoder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QrEcLevel {
    DetectionOnly,
    L,
    M,
    Q,
    H,
}

impl QrEcLevel {
    pub(crate) fn qr_format_bits(self) -> u32 {
        match self {
            Self::L => 0b01,
            Self::M => 0b00,
            Self::Q => 0b11,
            Self::H => 0b10,
            Self::DetectionOnly => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QrCharset {
    Utf8,
    Gb2312,
    Gbk,
    Gb18030,
    ShiftJis,
    Iso8859_1,
}

impl QrCharset {
    pub(crate) fn parse(name: Option<&str>) -> Result<Self> {
        let raw = name.unwrap_or("UTF-8");
        match raw.to_ascii_uppercase().as_str() {
            "UTF-8" | "UTF8" => Ok(Self::Utf8),
            "GB2312" => Ok(Self::Gb2312),
            "GBK" => Ok(Self::Gbk),
            "GB18030" => Ok(Self::Gb18030),
            "SHIFT_JIS" | "SJIS" => Ok(Self::ShiftJis),
            "ISO-8859-1" | "LATIN1" => Ok(Self::Iso8859_1),
            _ => bail!("不支持的字符编码：{raw}"),
        }
    }

    pub(crate) fn eci_value(self) -> u32 {
        match self {
            Self::Iso8859_1 => 3,
            Self::ShiftJis => 20,
            Self::Utf8 => 26,
            Self::Gb2312 | Self::Gbk => 29,
            Self::Gb18030 => 32,
        }
    }

    /// Losslessly encodes `text` in this charset; rejects any unmappable characters.
    pub(crate) fn encode_text(self, text: &str) -> Result<Vec<u8>> {
        match self {
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Gb2312 | Self::Gbk => {
                let (bytes, _, unmappable) = encoding_rs::GBK.encode(text);
                ensure!(!unmappable, "含当前字符编码不支持的字符");
                Ok(bytes.into_owned())
            }
            Self::Gb18030 => {
                let (bytes, _, unmappable) = encoding_rs::GB18030.encode(text);
                ensure!(!unmappable, "含当前字符编码不支持的字符");
                Ok(bytes.into_owned())
            }
            Self::ShiftJis => {
                let (bytes, _, unmappable) = encoding_rs::SHIFT_JIS.encode(text);
                ensure!(!unmappable, "含 Shift_JIS 不支持的字符");
                Ok(bytes.into_owned())
            }
            Self::Iso8859_1 => {
                let mut out = Vec::with_capacity(text.len());
                for ch in text.chars() {
                    ensure!(u32::from(ch) <= 0xFF, "含 ISO-8859-1 不支持的字符");
                    out.push(ch as u8);
                }
                Ok(out)
            }
        }
    }

    pub(crate) fn encode_char(self, ch: char) -> Result<Vec<u8>> {
        let mut buf = [0u8; 4];
        self.encode_text(ch.encode_utf8(&mut buf))
    }
}

#[derive(Default, Clone, Debug)]
pub(crate) struct BitBuffer {
    bits: Vec<u8>,
}

impl BitBuffer {
    pub(crate) fn push_bits(&mut self, value: u32, count: usize) {
        for shift in (0..count).rev() {
            self.bits.push(((value >> shift) & 1) as u8);
        }
    }

    pub(crate) fn push_eci_header(&mut self, mode_indicator: u32, mode_bits: usize, eci: u32) {
        self.push_bits(mode_indicator, mode_bits);
        if eci < 128 {
            self.push_bits(eci, 8);
        } else if eci < 16_384 {
            self.push_bits(0b10, 2);
            self.push_bits(eci, 14);
        } else {
            self.push_bits(0b110, 3);
            self.push_bits(eci, 21);
        }
    }

    /// Converts accumulated bits into 8-bit codewords.
    /// If `final_nibble` is true (Micro QR M1 / M3), the last 4-bit codeword is extended to 8 bits
    /// by suffixing `0000` (ISO/IEC 18004:2015 §7.5.2) so RS parity is computed on `nibble << 4`.
    pub(crate) fn into_codewords(
        mut self,
        total_data_bits: usize,
        terminator_bits: usize,
        final_nibble: bool,
    ) -> Result<Vec<u8>> {
        ensure!(self.bits.len() <= total_data_bits, "内容超出当前版本容量");
        let term = terminator_bits.min(total_data_bits - self.bits.len());
        self.push_bits(0, term);

        let full_byte_bits = if final_nibble {
            total_data_bits - 4
        } else {
            total_data_bits
        };

        if self.bits.len() <= full_byte_bits {
            while !self.bits.len().is_multiple_of(8) {
                self.bits.push(0);
            }
            let mut pad_toggle = false;
            while self.bits.len() < full_byte_bits {
                self.push_bits(if pad_toggle { 0x11 } else { 0xEC }, 8);
                pad_toggle = !pad_toggle;
            }
            if final_nibble {
                self.push_bits(0, 4);
            }
        } else {
            while self.bits.len() < total_data_bits {
                self.bits.push(0);
            }
        }

        let mut codewords = Vec::with_capacity(full_byte_bits / 8 + usize::from(final_nibble));
        for chunk in self.bits[..full_byte_bits].as_chunks::<8>().0 {
            let mut byte = 0u8;
            for &bit in chunk {
                byte = (byte << 1) | bit;
            }
            codewords.push(byte);
        }
        if final_nibble {
            let mut nibble = 0u8;
            for &bit in &self.bits[full_byte_bits..total_data_bits] {
                nibble = (nibble << 1) | bit;
            }
            codewords.push(nibble << 4);
        }
        Ok(codewords)
    }
}

/// ISO/IEC 18004 Table 5 alphanumeric value (`0..=44`).
pub(crate) fn alnum_value(ch: char) -> Option<u32> {
    match ch {
        '0'..='9' => Some(u32::from(ch as u8 - b'0')),
        'A'..='Z' => Some(u32::from(ch as u8 - b'A') + 10),
        ' ' => Some(36),
        '$' => Some(37),
        '%' => Some(38),
        '*' => Some(39),
        '+' => Some(40),
        '-' => Some(41),
        '.' => Some(42),
        '/' => Some(43),
        ':' => Some(44),
        _ => None,
    }
}

/// ISO/IEC 18004 §7.4.6 Shift_JIS Kanji 13-bit value, verified for exact roundtrip.
pub(crate) fn kanji_value(ch: char) -> Option<u32> {
    if ch.is_ascii() {
        return None;
    }
    let mut utf8 = [0u8; 4];
    let s = ch.encode_utf8(&mut utf8);
    let (encoded, _, unmappable) = encoding_rs::SHIFT_JIS.encode(s);
    if unmappable || encoded.len() != 2 {
        return None;
    }
    let (b0, b1) = (encoded[0], encoded[1]);
    let raw = (u16::from(b0) << 8) | u16::from(b1);
    let sub = if (0x8140..=0x9FFC).contains(&raw) {
        raw - 0x8140
    } else if (0xE040..=0xEBBF).contains(&raw) {
        raw - 0xC140
    } else {
        return None;
    };
    let (decoded, _, had_errors) = encoding_rs::SHIFT_JIS.decode(&encoded);
    if had_errors || decoded.as_ref() != s {
        return None;
    }
    Some(u32::from(sub >> 8) * 0xC0 + u32::from(sub & 0xFF))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QrMode {
    Numeric,
    Alphanumeric,
    Byte,
    Kanji,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct QrModeProfile {
    pub(crate) mode_bits: usize,
    pub(crate) indicators: [u32; 4], // [Num, Alnum, Byte, Kanji]
    pub(crate) cc_bits: [usize; 4],  // [Num, Alnum, Byte, Kanji]
    pub(crate) allowed: [bool; 4],   // [Num, Alnum, Byte, Kanji]
}

#[derive(Clone, Debug)]
struct CharInfo {
    digit: Option<u32>,
    alnum: Option<u32>,
    kanji: Option<u32>,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) enum QrSegment {
    Numeric(Vec<u32>),
    Alphanumeric(Vec<u32>),
    Byte(Vec<u8>),
    Kanji(Vec<u32>),
}

/// Computes the globally minimum-bit segmentation for `text` under `profile`.
/// When `allow_kanji` is false (e.g. an active non-Shift_JIS ECI), Kanji mode is disabled.
pub(crate) fn optimize_qr_segments(
    text: &str,
    profile: &QrModeProfile,
    charset: QrCharset,
    allow_kanji: bool,
) -> Result<Vec<QrSegment>> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Ok(Vec::new());
    }

    let mut infos = Vec::with_capacity(chars.len());
    for &ch in &chars {
        let digit = ch.to_digit(10);
        let alnum = alnum_value(ch);
        let kanji = if allow_kanji && profile.allowed[3] {
            kanji_value(ch)
        } else {
            None
        };
        let bytes = if profile.allowed[2] {
            charset.encode_char(ch).unwrap_or_default()
        } else {
            Vec::new()
        };
        if !(digit.is_some() && profile.allowed[0]
            || alnum.is_some() && profile.allowed[1]
            || (profile.allowed[2] && !bytes.is_empty())
            || kanji.is_some())
        {
            bail!("当前版本不支持包含字符“{ch}”");
        }
        infos.push(CharInfo {
            digit,
            alnum,
            kanji,
            bytes,
        });
    }

    // 7 DP states: 0=Num(1), 1=Num(2), 2=Num(0), 3=Alnum(1), 4=Alnum(0), 5=Byte, 6=Kanji.
    const INF: u32 = u32::MAX / 4;
    let n = infos.len();
    let mut dp = vec![[INF; 7]; n];
    let mut prev = vec![[u8::MAX; 7]; n];

    let enter_cost =
        |mode_idx: usize| -> u32 { (profile.mode_bits + profile.cc_bits[mode_idx]) as u32 };

    for i in 0..n {
        let info = &infos[i];
        if i == 0 {
            if profile.allowed[0] && info.digit.is_some() {
                dp[0][0] = enter_cost(0) + 4;
            }
            if profile.allowed[1] && info.alnum.is_some() {
                dp[0][3] = enter_cost(1) + 6;
            }
            if profile.allowed[2] && !info.bytes.is_empty() {
                dp[0][5] = enter_cost(2) + (info.bytes.len() as u32) * 8;
            }
            if profile.allowed[3] && info.kanji.is_some() {
                dp[0][6] = enter_cost(3) + 13;
            }
            continue;
        }

        let (best_prev_state, best_prev_cost) = dp[i - 1]
            .iter()
            .enumerate()
            .min_by_key(|&(_, &c)| c)
            .map(|(s, &c)| (s as u8, c))
            .unwrap();

        if profile.allowed[0] && info.digit.is_some() {
            // Enter numeric from any state
            let start = best_prev_cost.saturating_add(enter_cost(0) + 4);
            if start < dp[i][0] {
                dp[i][0] = start;
                prev[i][0] = best_prev_state;
            }
            // Continue numeric
            let c01 = dp[i - 1][0].saturating_add(3);
            if c01 < dp[i][1] {
                dp[i][1] = c01;
                prev[i][1] = 0;
            }
            let c12 = dp[i - 1][1].saturating_add(3);
            if c12 < dp[i][2] {
                dp[i][2] = c12;
                prev[i][2] = 1;
            }
            let c20 = dp[i - 1][2].saturating_add(4);
            if c20 < dp[i][0] {
                dp[i][0] = c20;
                prev[i][0] = 2;
            }
        }

        if profile.allowed[1] && info.alnum.is_some() {
            let start = best_prev_cost.saturating_add(enter_cost(1) + 6);
            if start < dp[i][3] {
                dp[i][3] = start;
                prev[i][3] = best_prev_state;
            }
            let c34 = dp[i - 1][3].saturating_add(5);
            if c34 < dp[i][4] {
                dp[i][4] = c34;
                prev[i][4] = 3;
            }
            let c43 = dp[i - 1][4].saturating_add(6);
            if c43 < dp[i][3] {
                dp[i][3] = c43;
                prev[i][3] = 4;
            }
        }

        if profile.allowed[2] && !info.bytes.is_empty() {
            let bcost = (info.bytes.len() as u32) * 8;
            let start = best_prev_cost.saturating_add(enter_cost(2) + bcost);
            if start < dp[i][5] {
                dp[i][5] = start;
                prev[i][5] = best_prev_state;
            }
            let cont = dp[i - 1][5].saturating_add(bcost);
            if cont < dp[i][5] {
                dp[i][5] = cont;
                prev[i][5] = 5;
            }
        }

        if profile.allowed[3] && info.kanji.is_some() {
            let start = best_prev_cost.saturating_add(enter_cost(3) + 13);
            if start < dp[i][6] {
                dp[i][6] = start;
                prev[i][6] = best_prev_state;
            }
            let cont = dp[i - 1][6].saturating_add(13);
            if cont < dp[i][6] {
                dp[i][6] = cont;
                prev[i][6] = 6;
            }
        }
    }

    let (mut cur, best_end) = dp[n - 1]
        .iter()
        .enumerate()
        .min_by_key(|&(_, &c)| c)
        .unwrap();
    ensure!(*best_end < INF, "当前版本不支持输入内容");

    let mut modes = vec![QrMode::Byte; n];
    for i in (0..n).rev() {
        modes[i] = match cur {
            0..=2 => QrMode::Numeric,
            3..=4 => QrMode::Alphanumeric,
            5 => QrMode::Byte,
            _ => QrMode::Kanji,
        };
        if i > 0 {
            cur = prev[i][cur] as usize;
        }
    }

    let mut segments = Vec::new();
    let mut i = 0;
    while i < n {
        let mode = modes[i];
        let start = i;
        while i < n && modes[i] == mode {
            i += 1;
        }
        match mode {
            QrMode::Numeric => {
                segments.push(QrSegment::Numeric(
                    infos[start..i].iter().map(|c| c.digit.unwrap()).collect(),
                ));
            }
            QrMode::Alphanumeric => {
                segments.push(QrSegment::Alphanumeric(
                    infos[start..i].iter().map(|c| c.alnum.unwrap()).collect(),
                ));
            }
            QrMode::Byte => {
                let mut bytes = Vec::new();
                for info in &infos[start..i] {
                    bytes.extend_from_slice(&info.bytes);
                }
                segments.push(QrSegment::Byte(bytes));
            }
            QrMode::Kanji => {
                segments.push(QrSegment::Kanji(
                    infos[start..i].iter().map(|c| c.kanji.unwrap()).collect(),
                ));
            }
        }
    }

    Ok(segments)
}

/// Emits optimized QR segments into `buf`, automatically splitting chunks that exceed
/// the character count indicator capacity of `profile`.
pub(crate) fn emit_qr_segments(
    buf: &mut BitBuffer,
    segments: &[QrSegment],
    profile: &QrModeProfile,
) {
    for seg in segments {
        match seg {
            QrSegment::Numeric(digits) => {
                let max_len = (1usize << profile.cc_bits[0]) - 1;
                for chunk in digits.chunks(max_len) {
                    buf.push_bits(profile.indicators[0], profile.mode_bits);
                    buf.push_bits(chunk.len() as u32, profile.cc_bits[0]);
                    for group in chunk.chunks(3) {
                        match group.len() {
                            3 => buf.push_bits(group[0] * 100 + group[1] * 10 + group[2], 10),
                            2 => buf.push_bits(group[0] * 10 + group[1], 7),
                            _ => buf.push_bits(group[0], 4),
                        }
                    }
                }
            }
            QrSegment::Alphanumeric(vals) => {
                let max_len = (1usize << profile.cc_bits[1]) - 1;
                for chunk in vals.chunks(max_len) {
                    buf.push_bits(profile.indicators[1], profile.mode_bits);
                    buf.push_bits(chunk.len() as u32, profile.cc_bits[1]);
                    for pair in chunk.chunks(2) {
                        if pair.len() == 2 {
                            buf.push_bits(pair[0] * 45 + pair[1], 11);
                        } else {
                            buf.push_bits(pair[0], 6);
                        }
                    }
                }
            }
            QrSegment::Byte(bytes) => {
                let max_len = (1usize << profile.cc_bits[2]) - 1;
                for chunk in bytes.chunks(max_len) {
                    buf.push_bits(profile.indicators[2], profile.mode_bits);
                    buf.push_bits(chunk.len() as u32, profile.cc_bits[2]);
                    for &b in chunk {
                        buf.push_bits(u32::from(b), 8);
                    }
                }
            }
            QrSegment::Kanji(vals) => {
                let max_len = (1usize << profile.cc_bits[3]) - 1;
                for chunk in vals.chunks(max_len) {
                    buf.push_bits(profile.indicators[3], profile.mode_bits);
                    buf.push_bits(chunk.len() as u32, profile.cc_bits[3]);
                    for &v in chunk {
                        buf.push_bits(v, 13);
                    }
                }
            }
        }
    }
}

/// Computes `ec_len` Reed-Solomon error correction bytes over GF(256) (QR poly `0x11D`, base `0`).
pub(crate) fn rs_encode_gf256(data: &[u8], ec_len: usize) -> Vec<u8> {
    let mut encoder =
        ReedSolomonEncoder::new(PredefinedGenericGF::QrCodeField256.into()).expect("QR GF(256)");
    let mut buf = vec![0i32; data.len() + ec_len];
    for (dst, &src) in buf.iter_mut().zip(data.iter()) {
        *dst = i32::from(src);
    }
    encoder.encode(&mut buf, ec_len).expect("RS GF(256) encode");
    buf[data.len()..].iter().map(|&v| v as u8).collect()
}

/// Computes BCH error-correction codewords: `(data << ec_bits) | remainder`.
pub(crate) fn bch_encode(data: u32, ec_bits: u32, poly: u32) -> u32 {
    let mut d = data << ec_bits;
    let poly_msb = 31 - poly.leading_zeros();
    while d != 0 && (31 - d.leading_zeros()) >= poly_msb {
        let shift = (31 - d.leading_zeros()) - poly_msb;
        d ^= poly << shift;
    }
    (data << ec_bits) | d
}

#[derive(Clone)]
pub(crate) struct QrMatrix {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) modules: Vec<bool>,
    pub(crate) is_function: Vec<bool>,
}

impl QrMatrix {
    pub(crate) fn new(width: usize, height: usize) -> Self {
        let len = width * height;
        Self {
            width,
            height,
            modules: vec![false; len],
            is_function: vec![false; len],
        }
    }

    pub(crate) fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.width + x]
    }

    pub(crate) fn is_func(&self, x: usize, y: usize) -> bool {
        self.is_function[y * self.width + x]
    }

    pub(crate) fn set_func(&mut self, x: usize, y: usize, dark: bool) {
        let idx = y * self.width + x;
        self.modules[idx] = dark;
        self.is_function[idx] = true;
    }

    pub(crate) fn set_data(&mut self, x: usize, y: usize, dark: bool) {
        self.modules[y * self.width + x] = dark;
    }

    /// Places a standard 7x7 QR finder pattern whose top-left corner is `(ox, oy)`.
    pub(crate) fn place_finder_7x7(&mut self, ox: usize, oy: usize) {
        for dy in 0..7 {
            for dx in 0..7 {
                let dark = dx == 0
                    || dx == 6
                    || dy == 0
                    || dy == 6
                    || ((2..=4).contains(&dx) && (2..=4).contains(&dy));
                self.set_func(ox + dx, oy + dy, dark);
            }
        }
    }
}

/// ISO/IEC 18004 Table 10 mask condition for standard QR masks `0..=7`.
pub(crate) fn qr_mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (y + x).is_multiple_of(2),
        1 => y.is_multiple_of(2),
        2 => x.is_multiple_of(3),
        3 => (y + x).is_multiple_of(3),
        4 => ((y / 2) + (x / 3)).is_multiple_of(2),
        5 => ((y * x) % 2) + ((y * x) % 3) == 0,
        6 => (((y * x) % 2) + ((y * x) % 3)).is_multiple_of(2),
        7 => (((y + x) % 2) + ((y * x) % 3)).is_multiple_of(2),
        _ => false,
    }
}

/// ISO/IEC 18004 §7.8.3.1 penalty score for square QR symbols (lower is better).
pub(crate) fn qr_penalty_score(mat: &QrMatrix) -> u32 {
    let dim = mat.width;
    let mut penalty = 0u32;

    // Rule 1: adjacent modules in row/column of same color (5 -> 3, +1 each extra).
    for y in 0..dim {
        let mut run_color = mat.get(0, y);
        let mut run_len = 1u32;
        for x in 1..dim {
            let c = mat.get(x, y);
            if c == run_color {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    penalty += 3 + (run_len - 5);
                }
                run_color = c;
                run_len = 1;
            }
        }
        if run_len >= 5 {
            penalty += 3 + (run_len - 5);
        }
    }
    for x in 0..dim {
        let mut run_color = mat.get(x, 0);
        let mut run_len = 1u32;
        for y in 1..dim {
            let c = mat.get(x, y);
            if c == run_color {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    penalty += 3 + (run_len - 5);
                }
                run_color = c;
                run_len = 1;
            }
        }
        if run_len >= 5 {
            penalty += 3 + (run_len - 5);
        }
    }

    // Rule 2: 2x2 blocks of same color (+3 each).
    for y in 0..dim - 1 {
        for x in 0..dim - 1 {
            let c = mat.get(x, y);
            if c == mat.get(x + 1, y) && c == mat.get(x, y + 1) && c == mat.get(x + 1, y + 1) {
                penalty += 3;
            }
        }
    }

    // Rule 3: finder-like 1:1:3:1:1 with 4 light modules on either side (+40 each).
    const PAT_A: [bool; 11] = [
        true, false, true, true, true, false, true, false, false, false, false,
    ];
    const PAT_B: [bool; 11] = [
        false, false, false, false, true, false, true, true, true, false, true,
    ];
    for y in 0..dim {
        for x in 0..=dim.saturating_sub(11) {
            if (0..11).all(|k| mat.get(x + k, y) == PAT_A[k])
                || (0..11).all(|k| mat.get(x + k, y) == PAT_B[k])
            {
                penalty += 40;
            }
        }
    }
    for x in 0..dim {
        for y in 0..=dim.saturating_sub(11) {
            if (0..11).all(|k| mat.get(x, y + k) == PAT_A[k])
                || (0..11).all(|k| mat.get(x, y + k) == PAT_B[k])
            {
                penalty += 40;
            }
        }
    }

    // Rule 4: dark module balance around 50%.
    let dark = mat.modules.iter().filter(|&&b| b).count();
    let total = dim * dim;
    let k = ((dark as i64 * 20 - total as i64 * 10).abs() / total as i64) as u32;
    penalty + k * 10
}

/// Renders a binary 2D module grid to a monochrome `GrayImage` (0 or 255) with quiet zones.
pub(crate) fn render_modules_image(
    width: usize,
    height: usize,
    modules: &[bool],
    scale_x: u32,
    scale_y: u32,
    quiet_x: u32,
    quiet_y: u32,
) -> Result<GrayImage> {
    let img_w = (width as u32 + 2 * quiet_x) * scale_x;
    let img_h = (height as u32 + 2 * quiet_y) * scale_y;
    ensure!(
        u64::from(img_w) * u64::from(img_h) <= 4_000_000,
        "条码图像过大"
    );

    let mut image = GrayImage::from_pixel(img_w, img_h, Luma([255]));
    for y in 0..height {
        for x in 0..width {
            if modules[y * width + x] {
                let px0 = (x as u32 + quiet_x) * scale_x;
                let py0 = (y as u32 + quiet_y) * scale_y;
                for dy in 0..scale_y {
                    for dx in 0..scale_x {
                        image.put_pixel(px0 + dx, py0 + dy, Luma([0]));
                    }
                }
            }
        }
    }
    Ok(image)
}
