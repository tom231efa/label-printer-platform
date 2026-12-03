//! Lightweight pure parsers for Epson LabelWorks binary, `@BDC ST`, and `@BDC ST2` status
//! frames.

use crate::{
    messages::{ExpectedEpsonMedia, RawStatusFormat},
    status::StatusParseError,
};
use std::collections::BTreeMap;

/// Supported status layouts for Epson LabelWorks models (USB binary and BT Classic ASCII).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpsonStatusLayoutKind {
    Binary8,
    Binary12,
    Binary20,
    Binary22,
    Binary78,
    /// Fixed 64-byte ASCII `@BDC ST` Bluetooth Classic status (`Q` command).
    AsciiBdcSt,
}

impl EpsonStatusLayoutKind {
    pub const fn from_length(len: u8) -> Option<Self> {
        match len {
            8 => Some(Self::Binary8),
            12 => Some(Self::Binary12),
            20 => Some(Self::Binary20),
            22 => Some(Self::Binary22),
            78 => Some(Self::Binary78),
            _ => None,
        }
    }

    pub const fn byte_len(self) -> usize {
        match self {
            Self::Binary8 => 8,
            Self::Binary12 => 12,
            Self::Binary20 => 20,
            Self::Binary22 => 22,
            Self::Binary78 => 78,
            Self::AsciiBdcSt => 64,
        }
    }

    pub const fn raw_format(self) -> RawStatusFormat {
        match self {
            Self::Binary8 => RawStatusFormat::EpsonBinary8b,
            Self::Binary12 => RawStatusFormat::EpsonBinary12b,
            Self::Binary20 => RawStatusFormat::EpsonBinary20b,
            Self::Binary22 => RawStatusFormat::EpsonBinary22b,
            Self::Binary78 => RawStatusFormat::EpsonBinary78b,
            Self::AsciiBdcSt => RawStatusFormat::EpsonAsciiBdcSt,
        }
    }
}

/// Lightweight parsed fields of an Epson USB binary status frame (8 / 12 / 20 / 22 / 78 bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpsonRawStatus {
    pub layout: EpsonStatusLayoutKind,
    pub status: u8,
    pub error: u8,
    pub error_remain: u8,
    pub warning: u8,
    pub media_width_code: u8,
    pub media_type: u8,
    pub completed_pages: Option<u16>,
    pub is_big_roll: bool,
    pub raw_fields: BTreeMap<String, u32>,
}

impl EpsonRawStatus {
    pub const fn is_idle(&self) -> bool {
        self.status == 0
    }

    pub const fn is_moving(&self) -> bool {
        matches!(self.status, 1 | 2)
    }

    pub const fn is_feed_moving(&self) -> bool {
        matches!(self.status, 1 | 2 | 4)
    }

    pub const fn is_busy(&self) -> bool {
        matches!(self.status, 1..=5)
    }

    pub const fn has_error(&self) -> bool {
        self.error != 0 || self.error_remain != 0 || self.warning != 0 || self.is_big_roll
    }

    pub const fn is_ready_for_print(&self) -> bool {
        self.is_idle() && !self.has_error() && self.media_width_code != 0
    }

    pub fn matches_expected_media(&self, expected: &ExpectedEpsonMedia) -> bool {
        if self.media_width_code != expected.media_width_code
            || self.media_type != expected.media_type
        {
            return false;
        }
        for (key, value) in &expected.raw_fields {
            if self.raw_fields.get(key) != Some(value) {
                return false;
            }
        }
        true
    }
}

/// Parses an Epson USB binary status block given its expected byte length (`8|12|20|22|78`).
pub fn parse_epson_status_by_len(
    expected_len: u8,
    data: &[u8],
) -> Result<EpsonRawStatus, StatusParseError> {
    let layout =
        EpsonStatusLayoutKind::from_length(expected_len).ok_or(StatusParseError::InvalidLength)?;
    parse_epson_status(layout, data)
}

/// Parses an Epson status block according to `layout`.
pub fn parse_epson_status(
    layout: EpsonStatusLayoutKind,
    data: &[u8],
) -> Result<EpsonRawStatus, StatusParseError> {
    if layout == EpsonStatusLayoutKind::AsciiBdcSt {
        return parse_epson_ascii_bdc_st(data);
    }
    let expected = layout.byte_len();
    if data.len() != expected {
        return Err(StatusParseError::InvalidLength);
    }
    if usize::from(data[0]) != expected {
        return Err(StatusParseError::InvalidHeader);
    }
    match layout {
        EpsonStatusLayoutKind::AsciiBdcSt => unreachable!(),
        EpsonStatusLayoutKind::Binary8 => {
            let mut raw_fields = BTreeMap::new();
            raw_fields.insert("ST".into(), u32::from(data[1]));
            raw_fields.insert("ER".into(), u32::from(data[2]));
            raw_fields.insert("TW".into(), u32::from(data[3]));
            raw_fields.insert("TR".into(), u32::from(data[4]));
            raw_fields.insert("EI".into(), u32::from(data[5]));
            Ok(EpsonRawStatus {
                layout,
                status: data[1],
                error: data[2],
                error_remain: 0,
                warning: 0,
                media_width_code: data[3],
                media_type: data[4],
                completed_pages: None,
                is_big_roll: false,
                raw_fields,
            })
        }
        EpsonStatusLayoutKind::Binary12 => {
            let er = translate_12b_error(data[2], data[3], data[5], data[11]);
            let mut raw_fields = BTreeMap::new();
            for (k, v) in [
                ("ST", data[1]),
                ("ER", er),
                ("TW", data[3]),
                ("TR", data[4]),
                ("EI", data[5]),
                ("TO", data[8]),
                ("IR", data[9]),
                ("ER_EX", data[11]),
            ] {
                raw_fields.insert(k.into(), u32::from(v));
            }
            Ok(EpsonRawStatus {
                layout,
                status: data[1],
                error: er,
                error_remain: 0,
                warning: 0,
                media_width_code: data[3],
                media_type: data[4],
                completed_pages: None,
                is_big_roll: false,
                raw_fields,
            })
        }
        EpsonStatusLayoutKind::Binary22 => {
            let er = data[2];
            let er2 = data[3];
            let ts = data[8] & 0x3f;
            let to = (data[8] & 0xc0).wrapping_shl(1);
            let pp = u16::from_be_bytes([data[12], data[13]]);
            let mut raw_fields = BTreeMap::new();
            for (k, v) in [
                ("ST", u32::from(data[1])),
                ("ER", u32::from(er)),
                ("ER2", u32::from(er2)),
                ("TW", u32::from(data[6])),
                ("TR", u32::from(data[7])),
                ("TO", u32::from(to)),
                ("TS", u32::from(ts)),
                ("T8S", u32::from(data[9])),
                ("T8O", u32::from(data[10])),
                ("T8T", u32::from(data[11])),
                ("PP", u32::from(pp)),
                ("WA", u32::from(data[18])),
            ] {
                raw_fields.insert(k.into(), v);
            }
            Ok(EpsonRawStatus {
                layout,
                status: data[1],
                error: er,
                error_remain: er2,
                warning: data[18],
                media_width_code: data[6],
                media_type: data[7],
                completed_pages: Some(pp),
                is_big_roll: false,
                raw_fields,
            })
        }
        EpsonStatusLayoutKind::Binary20 | EpsonStatusLayoutKind::Binary78 => {
            let pp = u16::from_be_bytes([data[12], data[13]]);
            let mut raw_fields = BTreeMap::new();
            for (k, idx) in [
                ("ST", 1),
                ("ER", 2),
                ("TW", 3),
                ("TR", 4),
                ("TO", 8),
                ("IR", 9),
                ("ER2", 14),
                ("TC", 17),
                ("RC", 18),
            ] {
                raw_fields.insert(k.into(), u32::from(data[idx]));
            }
            raw_fields.insert("PP".into(), u32::from(pp));
            let (warning, is_big_roll) = if data.len() == 78 {
                for (k, idx) in [
                    ("TS", 20),
                    ("T8S", 21),
                    ("T8O", 22),
                    ("T8T", 23),
                    ("T8B", 24),
                    ("WA", 29),
                    ("TWS", 32),
                    ("BR", 33),
                    ("BTW", 58),
                ] {
                    raw_fields.insert(k.into(), u32::from(data[idx]));
                }
                raw_fields.insert(
                    "BTK".into(),
                    u32::from(u16::from_be_bytes([data[59], data[60]])),
                );
                (data[29], data[33] != 0)
            } else {
                (0, false)
            };
            Ok(EpsonRawStatus {
                layout,
                status: data[1],
                error: data[2],
                error_remain: data[14],
                warning,
                media_width_code: data[3],
                media_type: data[4],
                completed_pages: Some(pp),
                is_big_roll,
                raw_fields,
            })
        }
    }
}

fn translate_12b_error(raw_er: u8, tw: u8, flags_lo: u8, flags_hi: u8) -> u8 {
    if raw_er == 0 {
        return 0;
    }
    if flags_lo & 0x02 != 0 {
        return 0x01;
    }
    if flags_lo & 0x80 != 0 {
        return 0x21;
    }
    if tw == 0 {
        return 0x06;
    }
    if flags_lo & 0x20 != 0 {
        return 0x23;
    }
    if flags_lo & 0x10 != 0 {
        return 0x20;
    }
    if flags_lo & 0x08 != 0 {
        return 0x22;
    }
    if flags_lo & 0x01 != 0 {
        return 0x30;
    }
    if flags_lo & 0x04 != 0 {
        return 0x15;
    }
    if flags_hi & 0x10 != 0 {
        return 0x44;
    }
    if flags_hi & 0x08 != 0 {
        return 0x45;
    }
    if flags_hi & 0x40 != 0 {
        return 0x42;
    }
    if flags_hi & 0x80 != 0 {
        return 0x40;
    }
    if flags_hi & 0x20 != 0 {
        return 0x43;
    }
    raw_er
}

/// Parses a fixed 64-byte ASCII `@BDC ST` Bluetooth Classic status frame (in-band `Q` command).
///
/// Format: 64 bytes starting with `@BDC ST` and terminated by `0xFF` at index 63.
/// Carries no `PP` page counter and no retained error byte (`ER2`).
pub fn parse_epson_ascii_bdc_st(data: &[u8]) -> Result<EpsonRawStatus, StatusParseError> {
    if data.len() != 64 {
        return Err(StatusParseError::InvalidLength);
    }
    if !data.starts_with(b"@BDC ST") || data[63] != 0xFF {
        return Err(StatusParseError::InvalidHeader);
    }
    let text = std::str::from_utf8(&data[..63]).map_err(|_| StatusParseError::InvalidHeader)?;
    if !text.is_ascii() {
        return Err(StatusParseError::InvalidHeader);
    }
    let mut parsed: BTreeMap<&str, u8> = BTreeMap::new();
    for segment in text.split([';', '\r', '\n']) {
        let token = segment.trim();
        let Some((key, hex)) = token.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let hex = hex.trim();
        if hex.len() == 2
            && matches!(
                key,
                "ST" | "ER"
                    | "TW"
                    | "TR"
                    | "EI"
                    | "TO"
                    | "IR"
                    | "RR"
                    | "EJ"
                    | "WR"
                    | "RV"
                    | "CT"
                    | "OP"
            )
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            parsed.insert(key, val);
        }
    }
    let status = *parsed.get("ST").ok_or(StatusParseError::InvalidHeader)?;
    let error = *parsed.get("ER").ok_or(StatusParseError::InvalidHeader)?;
    let media_width_code = *parsed.get("TW").ok_or(StatusParseError::InvalidHeader)?;
    let media_type = *parsed.get("TR").ok_or(StatusParseError::InvalidHeader)?;
    let mut raw_fields = BTreeMap::new();
    for (&key, &val) in &parsed {
        raw_fields.insert(key.to_owned(), u32::from(val));
    }
    Ok(EpsonRawStatus {
        layout: EpsonStatusLayoutKind::AsciiBdcSt,
        status,
        error,
        error_remain: 0,
        warning: 0,
        media_width_code,
        media_type,
        completed_pages: None,
        is_big_roll: false,
        raw_fields,
    })
}

/// Computes the expected total wire length (`12 + declared_len`) of a `@BDC ST2\r\n` status frame
/// from its 12-byte header (`"@BDC ST2\r\n"` + 2-byte little-endian body length).
pub fn epson_bdc_st2_frame_len(prefix: &[u8]) -> Result<usize, StatusParseError> {
    if prefix.len() < 12 {
        return Err(StatusParseError::InvalidLength);
    }
    if !prefix.starts_with(b"@BDC ST2\r\n") {
        return Err(StatusParseError::InvalidHeader);
    }
    let declared = usize::from(u16::from_le_bytes([prefix[10], prefix[11]]));
    if declared < 2 {
        return Err(StatusParseError::InvalidLength);
    }
    Ok(12 + declared)
}

/// Unwraps and parses a `@BDC ST2\r\n` framed binary status response from in-band `I` queries.
///
/// Uses the 2-byte little-endian declared length field (`12 + declared == data.len()`):
/// - 92-byte BT2 frame (`declared = 80`: 1B lead + 78B payload + 1B trailer) or
///   91-byte BT2 frame (`declared = 79`: 1B lead + 78B payload, trailer omitted)
/// - 36-byte BLE frame (`declared = 24`: 1B lead + 22B payload + 1B trailer)
pub fn parse_epson_bdc_st2(data: &[u8]) -> Result<EpsonRawStatus, StatusParseError> {
    let expected_total = epson_bdc_st2_frame_len(data)?;
    if data.len() != expected_total {
        return Err(StatusParseError::InvalidLength);
    }
    let body = &data[12..];
    let payload_len = usize::from(body[1]);
    let payload_end = 1 + payload_len;
    if body.len() != payload_end && body.len() != payload_end + 1 {
        return Err(StatusParseError::InvalidLength);
    }
    let payload = &body[1..payload_end];
    match payload_len {
        78 => parse_epson_status(EpsonStatusLayoutKind::Binary78, payload),
        22 if body.len() == 24 => parse_epson_status(EpsonStatusLayoutKind::Binary22, payload),
        _ => Err(StatusParseError::UnsupportedFormat),
    }
}
