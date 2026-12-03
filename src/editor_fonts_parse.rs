//! Binary font validation, magic-header inspection, OpenType `name`-table family extraction,
//! and display-name sanitization for the platform font library.
use crate::model::digest_hex;
use anyhow::{Result, bail, ensure};
use flate2::read::ZlibDecoder;
use std::io::Read;

/// Maximum single uploaded font file size (15 MiB).
pub const MAX_FONT_UPLOAD_BYTES: usize = 15 * 1024 * 1024;
/// Maximum character length of a sanitized font family name.
pub const MAX_FAMILY_CHARS: usize = 64;
/// Maximum character length of a stored file name.
pub const MAX_FILENAME_CHARS: usize = 120;
const MAX_SFNT_TABLES: usize = 256;
const MAX_WOFF_TABLE_ORIG_BYTES: usize = 64 * 1024 * 1024;
const MAX_WOFF_NAME_DECOMPRESS_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontFormat {
    Ttf,
    Otf,
    Woff,
    Woff2,
}

impl FontFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ttf => "ttf",
            Self::Otf => "otf",
            Self::Woff => "woff",
            Self::Woff2 => "woff2",
        }
    }

    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Ttf => "font/ttf",
            Self::Otf => "font/otf",
            Self::Woff => "font/woff",
            Self::Woff2 => "font/woff2",
        }
    }

    pub fn whitelisted_mime(mime: &str) -> Option<&'static str> {
        match mime {
            "font/ttf" => Some("font/ttf"),
            "font/otf" => Some("font/otf"),
            "font/woff" => Some("font/woff"),
            "font/woff2" => Some("font/woff2"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PreparedFont {
    pub id: String,
    pub family: String,
    pub file_name: String,
    pub format: &'static str,
    pub mime_type: &'static str,
    pub bytes: Vec<u8>,
}

/// Validates that `id` matches the backend content-addressed format (`sha256_` + 64 lowercase hex).
pub fn is_valid_font_id(id: &str) -> bool {
    id.strip_prefix("sha256_").is_some_and(|hex| {
        hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_bidi_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
        )
}

/// Sanitizes a font family name before persisting or exposing it to DOM/CSS.
pub fn sanitize_font_family(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_space = true;
    for c in raw.chars() {
        if is_bidi_or_control(c) {
            if matches!(c, '\t' | '\n' | '\r') && !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if matches!(
            c,
            '<' | '>'
                | '"'
                | '\''
                | '`'
                | ';'
                | '{'
                | '}'
                | '('
                | ')'
                | '['
                | ']'
                | '\\'
                | '/'
                | ':'
                | ','
                | '*'
                | '?'
                | '|'
                | '='
                | '&'
                | '#'
        ) {
            continue;
        }
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        out.push(c);
        prev_space = false;
    }
    let trimmed = out.trim().trim_matches('.');
    trimmed
        .chars()
        .take(MAX_FAMILY_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Sanitizes an uploaded filename to a safe basename without path traversal or control chars.
pub fn sanitize_file_name(raw: Option<&str>, format: FontFormat) -> String {
    let basename = raw.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
    let mut out = String::new();
    let mut prev_space = true;
    for c in basename.chars() {
        if is_bidi_or_control(c)
            || matches!(
                c,
                '<' | '>' | '"' | '\'' | '`' | ';' | '\\' | '/' | ':' | '*' | '?' | '|'
            )
        {
            continue;
        }
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        out.push(c);
        prev_space = false;
    }
    let trimmed = out.trim().trim_start_matches('.');
    let truncated: String = trimmed.chars().take(MAX_FILENAME_CHARS).collect();
    let final_name = truncated.trim();
    if final_name.is_empty() {
        format!("font.{}", format.as_str())
    } else {
        final_name.to_owned()
    }
}

fn strip_font_extension(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    for ext in [".woff2", ".woff", ".ttf", ".otf"] {
        if lower.ends_with(ext) && name.len() > ext.len() {
            return &name[..name.len() - ext.len()];
        }
    }
    name
}

fn read_u16_be(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn is_valid_sfnt_flavor(flavor: &[u8]) -> bool {
    matches!(flavor, [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true")
}

fn is_printable_tag(tag: &[u8]) -> bool {
    tag.len() == 4 && tag.iter().all(|b| (0x20..=0x7E).contains(b))
}

fn is_known_sfnt_tag(tag: &[u8]) -> bool {
    matches!(
        tag,
        b"head" | b"name" | b"cmap" | b"maxp" | b"hhea" | b"OS/2" | b"CFF " | b"CFF2" | b"glyf"
    )
}

fn validate_sfnt(payload: &[u8], format: FontFormat) -> Result<(FontFormat, Option<String>)> {
    ensure!(payload.len() >= 12, "不支持该字体格式");
    let num_tables = read_u16_be(payload, 4).unwrap_or(0) as usize;
    ensure!(
        (1..=MAX_SFNT_TABLES).contains(&num_tables),
        "不支持该字体格式"
    );
    let dir_end = 12usize
        .checked_add(num_tables * 16)
        .filter(|&end| end <= payload.len())
        .ok_or_else(|| anyhow::anyhow!("不支持该字体格式"))?;

    let mut has_known_table = false;
    let mut name_table: Option<&[u8]> = None;
    for idx in 0..num_tables {
        let entry = 12 + idx * 16;
        let tag = &payload[entry..entry + 4];
        ensure!(is_printable_tag(tag), "不支持该字体格式");
        if is_known_sfnt_tag(tag) {
            has_known_table = true;
        }
        let offset = read_u32_be(payload, entry + 8).unwrap_or(0) as usize;
        let length = read_u32_be(payload, entry + 12).unwrap_or(0) as usize;
        let end = offset
            .checked_add(length)
            .ok_or_else(|| anyhow::anyhow!("不支持该字体格式"))?;
        ensure!(
            offset >= dir_end && end <= payload.len(),
            "不支持该字体格式"
        );
        if tag == b"name" {
            name_table = Some(&payload[offset..end]);
        }
    }
    ensure!(has_known_table, "不支持该字体格式");
    let family = name_table.and_then(parse_name_table);
    Ok((format, family))
}

fn validate_woff(payload: &[u8]) -> Result<(FontFormat, Option<String>)> {
    ensure!(payload.len() >= 44, "不支持该字体格式");
    ensure!(is_valid_sfnt_flavor(&payload[4..8]), "不支持该字体格式");
    let declared_len = read_u32_be(payload, 8).unwrap_or(0) as usize;
    ensure!(declared_len == payload.len(), "不支持该字体格式");
    let num_tables = read_u16_be(payload, 12).unwrap_or(0) as usize;
    let reserved = read_u16_be(payload, 14).unwrap_or(1);
    ensure!(
        reserved == 0 && (1..=MAX_SFNT_TABLES).contains(&num_tables),
        "不支持该字体格式"
    );
    let dir_end = 44usize
        .checked_add(num_tables * 20)
        .filter(|&end| end <= payload.len())
        .ok_or_else(|| anyhow::anyhow!("不支持该字体格式"))?;

    let mut has_known_table = false;
    let mut name_entry: Option<(usize, usize, usize)> = None;
    for idx in 0..num_tables {
        let entry = 44 + idx * 20;
        let tag = &payload[entry..entry + 4];
        ensure!(is_printable_tag(tag), "不支持该字体格式");
        if is_known_sfnt_tag(tag) {
            has_known_table = true;
        }
        let offset = read_u32_be(payload, entry + 4).unwrap_or(0) as usize;
        let comp_len = read_u32_be(payload, entry + 8).unwrap_or(0) as usize;
        let orig_len = read_u32_be(payload, entry + 12).unwrap_or(0) as usize;
        let end = offset
            .checked_add(comp_len)
            .ok_or_else(|| anyhow::anyhow!("不支持该字体格式"))?;
        ensure!(
            offset >= dir_end
                && end <= payload.len()
                && comp_len <= orig_len
                && orig_len <= MAX_WOFF_TABLE_ORIG_BYTES,
            "不支持该字体格式"
        );
        if tag == b"name" {
            name_entry = Some((offset, comp_len, orig_len));
        }
    }
    ensure!(has_known_table, "不支持该字体格式");

    let family = name_entry.and_then(|(offset, comp_len, orig_len)| {
        let slice = &payload[offset..offset + comp_len];
        if comp_len == orig_len {
            return parse_name_table(slice);
        }
        if orig_len > MAX_WOFF_NAME_DECOMPRESS_BYTES {
            return None;
        }
        let mut decoder = ZlibDecoder::new(slice).take((orig_len as u64) + 1);
        let mut buf = Vec::with_capacity(orig_len.min(65_536));
        if decoder.read_to_end(&mut buf).is_ok() && buf.len() == orig_len {
            parse_name_table(&buf)
        } else {
            None
        }
    });
    Ok((FontFormat::Woff, family))
}

fn validate_woff2(payload: &[u8]) -> Result<(FontFormat, Option<String>)> {
    ensure!(payload.len() >= 48, "不支持该字体格式");
    ensure!(is_valid_sfnt_flavor(&payload[4..8]), "不支持该字体格式");
    let declared_len = read_u32_be(payload, 8).unwrap_or(0) as usize;
    ensure!(declared_len == payload.len(), "不支持该字体格式");
    let num_tables = read_u16_be(payload, 12).unwrap_or(0) as usize;
    let reserved = read_u16_be(payload, 14).unwrap_or(1);
    let total_sfnt_size = read_u32_be(payload, 16).unwrap_or(0) as usize;
    let total_comp_size = read_u32_be(payload, 20).unwrap_or(0) as usize;
    ensure!(
        reserved == 0
            && (1..=MAX_SFNT_TABLES).contains(&num_tables)
            && total_sfnt_size > 0
            && total_comp_size > 0
            && 48usize
                .checked_add(total_comp_size)
                .is_some_and(|n| n <= payload.len()),
        "不支持该字体格式"
    );
    Ok((FontFormat::Woff2, None))
}

fn decode_utf16_be(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_be_bytes(*chunk));
    let decoded: String = char::decode_utf16(units)
        .filter_map(std::result::Result::ok)
        .collect();
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn parse_name_table(data: &[u8]) -> Option<String> {
    if data.len() < 6 {
        return None;
    }
    let format = read_u16_be(data, 0)?;
    if format > 1 {
        return None;
    }
    let count = read_u16_be(data, 2)? as usize;
    let string_offset = read_u16_be(data, 4)? as usize;
    let table_end = 6usize.checked_add(count.checked_mul(12)?)?;
    if table_end > data.len() || string_offset > data.len() {
        return None;
    }

    let mut best: Option<((u8, u8, u8), String)> = None;
    for idx in 0..count {
        let base = 6 + idx * 12;
        let platform = read_u16_be(data, base)?;
        let encoding = read_u16_be(data, base + 2)?;
        let lang = read_u16_be(data, base + 4)?;
        let name_id = read_u16_be(data, base + 6)?;
        let length = read_u16_be(data, base + 8)? as usize;
        let offset = read_u16_be(data, base + 10)? as usize;

        let name_tier = match name_id {
            16 => 3,
            1 => 2,
            4 => 1,
            _ => continue,
        };
        let start = string_offset.checked_add(offset)?;
        let end = start.checked_add(length)?;
        let raw_bytes = data.get(start..end)?;

        let decoded = if (platform == 3 && matches!(encoding, 1 | 10)) || platform == 0 {
            decode_utf16_be(raw_bytes)
        } else if platform == 1 && encoding == 0 {
            let (cow, _, _) = encoding_rs::MACINTOSH.decode(raw_bytes);
            Some(cow.into_owned())
        } else {
            None
        };
        let Some(text) = decoded else {
            continue;
        };
        let cleaned = sanitize_font_family(&text);
        if cleaned.is_empty() {
            continue;
        }
        let lang_tier = if platform == 3 && lang == 0x0804 {
            4
        } else if platform == 3 && matches!(lang, 0x0404 | 0x0C04 | 0x1004 | 0x1404) {
            3
        } else if (platform == 3 && lang == 0x0409) || (platform == 1 && lang == 0) || platform == 0
        {
            2
        } else {
            1
        };
        let platform_tier = match platform {
            3 => 3,
            0 => 2,
            1 => 1,
            _ => 0,
        };
        let score = (lang_tier, name_tier, platform_tier);
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, cleaned));
        }
    }
    best.map(|(_, name)| name)
}

/// Validates font binary magic & header structure, extracts and sanitizes the font family name,
/// and prepares content-addressed metadata for storage in `editor_fonts`.
pub fn prepare_font(
    payload: &[u8],
    raw_file_name: Option<&str>,
    requested_family: Option<&str>,
) -> Result<PreparedFont> {
    ensure!(!payload.is_empty(), "字体文件为空");
    ensure!(payload.len() <= MAX_FONT_UPLOAD_BYTES, "字体文件过大");
    ensure!(payload.len() >= 12, "不支持该字体格式");

    let (format, extracted_family) = match &payload[0..4] {
        [0x00, 0x01, 0x00, 0x00] | b"true" => validate_sfnt(payload, FontFormat::Ttf)?,
        b"OTTO" => validate_sfnt(payload, FontFormat::Otf)?,
        b"wOFF" => validate_woff(payload)?,
        b"wOF2" => validate_woff2(payload)?,
        _ => bail!("不支持该字体格式"),
    };

    let file_name = sanitize_file_name(raw_file_name, format);
    let explicit = requested_family
        .map(sanitize_font_family)
        .filter(|s| !s.is_empty());
    let from_binary = extracted_family
        .map(|s| sanitize_font_family(&s))
        .filter(|s| !s.is_empty());
    let from_file = {
        let stem = sanitize_font_family(strip_font_extension(&file_name));
        if stem.is_empty() { None } else { Some(stem) }
    };
    let family = explicit
        .or(from_binary)
        .or(from_file)
        .unwrap_or_else(|| "自定义字体".to_owned());

    let id = format!("sha256_{}", digest_hex(payload));
    Ok(PreparedFont {
        id,
        family,
        file_name,
        format: format.as_str(),
        mime_type: format.mime_type(),
        bytes: payload.to_vec(),
    })
}
