//! Media-chip query framing and complete 141-byte v1 binary BSON codec for Brother QL2
//! (`ql2-bson`) printers.
//!
//! Wire formats verified against official application behavior:
//! - **Local links (USB / Classic BT SPP / BLE GATT)**:
//!   - Request: 8-byte DC1 command `1B 69 11 49 4C 00 00 00`.
//!   - Response (159 bytes): 5-byte DC1 header (`49 4C <00=ok|01=err> <len:u16_le=154>`) followed by
//!     a 154-byte BSON document.
//! - **Network (LAN / Wi-Fi)**:
//!   - SNMPv1 GET on OID `1.3.6.1.4.1.2435.3.3.9.1.8.1.50.1.2.1` returns the raw 154-byte BSON
//!     document directly (without the 5-byte DC1 header).
//! - **BSON Document (154 bytes)**:
//!   - Standard BSON document containing key `"1"` of type `0x05` (Binary) with strict 141-byte
//!     payload (`4B doc_len + 1B 0x05 + 2B "1\0" + 4B bin_len(141) + 1B subtype + 141B + 1B 0x00`).
//! - **v1 binary (141 bytes, 42 fields, little-endian)**:
//!   - Offsets `0x58..=0x6F` (12 cross-feed `header_*` coordinates) are signed `i16` LE.
//!   - Offsets `0x70..=0x89` (13 feed-axis `feeder_*` + gap coordinates) are unsigned `u16` LE.
use super::{
    media::{self, Ql2MediaKind},
    models::{BROTHER_SNMP_MEDIA_CHIP_OID, Ql2Model},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// 8-byte DC1 media-chip read request sent over USB / Classic BT SPP / BLE GATT.
pub const MEDIA_CHIP_REQUEST: [u8; 8] = [0x1B, 0x69, 0x11, 0x49, 0x4C, 0x00, 0x00, 0x00];
/// Brother SNMP OID returning the raw 154-byte BSON media-chip document over UDP 161.
pub const SNMP_MEDIA_CHIP_OID: &[u32] = &BROTHER_SNMP_MEDIA_CHIP_OID;

pub const DC1_HEADER_LEN: usize = 5;
pub const DC1_CMD1: u8 = 0x49; // 'I'
pub const DC1_CMD2: u8 = 0x4C; // 'L'
pub const DC1_RESULT_OK: u8 = 0x00;
pub const DC1_RESULT_ERROR: u8 = 0x01;
pub const BSON_DOCUMENT_LEN: usize = 154;
pub const V1_BINARY_LEN: usize = 141;
pub const DC1_RESPONSE_LEN: usize = DC1_HEADER_LEN + BSON_DOCUMENT_LEN;

const BSON_TYPE_BINARY: u8 = 0x05;
const BSON_SUBTYPE_GENERIC: u8 = 0x00;

/// DC1 response result byte (byte 2 of the 5-byte DC1 response header).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2Dc1Result {
    Ok,
    Error,
}

/// Parsed 5-byte DC1 media-chip response header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ql2Dc1Header {
    pub cmd1: u8,
    pub cmd2: u8,
    pub result: Ql2Dc1Result,
    pub payload_len: u16,
}

/// Decoded media shape enum from v1 binary offset `0x49` (`media_shape_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2ChipShape {
    Undefined,
    Standard,
    Round,
    Glasses,
    Wristband,
    PriceTag,
    SelfExpiring,
    Unknown(u8),
}

impl Ql2ChipShape {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0 => Self::Undefined,
            1 => Self::Standard,
            2 => Self::Round,
            3 => Self::Glasses,
            4 => Self::Wristband,
            5 => Self::PriceTag,
            6 => Self::SelfExpiring,
            other => Self::Unknown(other),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Undefined => "未定义",
            Self::Standard => "标准",
            Self::Round => "圆形",
            Self::Glasses => "眼镜标签",
            Self::Wristband => "腕带",
            Self::PriceTag => "价签",
            Self::SelfExpiring => "自失效标签",
            Self::Unknown(_) => "未知形状",
        }
    }
}

/// Decoded color structure from v1 binary offset `0x4E` (`media_color_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2ChipColorStructure {
    Monochrome,
    BiColor,
    Unknown(u8),
}

impl Ql2ChipColorStructure {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0 => Self::Monochrome,
            1 => Self::BiColor,
            other => Self::Unknown(other),
        }
    }
}

/// Complete 42-field 141-byte v1 binary media-chip record stored under BSON key `"1"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ql2MediaChipV1 {
    /// `0x00..0x02` (`uint16_le`): PaperSizeID.
    pub paper_size_id: u16,
    /// `0x02..0x22` (`char[32]` NUL-padded ASCII): metric product/size name.
    pub product_name_mm: String,
    /// `0x22..0x42` (`char[32]` NUL-padded ASCII): imperial product/size name.
    pub product_name_inch: String,
    /// `0x42..0x44` (`uint16_le`): tape width in 0.01 inch.
    pub tape_width_cent_inch: u16,
    /// `0x44..0x46` (`uint16_le`): tape length in 0.01 inch (`0` for continuous).
    pub tape_length_cent_inch: u16,
    /// `0x46..0x48` (`uint16_le`): total roll length in mm.
    pub media_total_length_mm: u16,
    /// `0x48` (`uint8`): media constraint flags bitmask.
    pub media_constraints: u8,
    /// `0x49` (`uint8`): raw media shape type (`0..=6`).
    pub media_shape_type: u8,
    /// `0x4A..0x4C` (`uint16_le`): effective printable width in 0.01 mm.
    pub effective_print_width_cent_mm: u16,
    /// `0x4C..0x4E` (`uint16_le`): print-head dot count.
    pub head_dot_count: u16,
    /// `0x4E` (`uint8`): raw color structure / media color type.
    pub media_color_type: u8,
    /// `0x4F..0x52` (`[u8; 3]`): primary ink color `[R, G, B]`.
    pub text_color_1_rgb: [u8; 3],
    /// `0x52..0x55` (`[u8; 3]`): secondary ink color `[R, G, B]` (bi-color).
    pub text_color_2_rgb: [u8; 3],
    /// `0x55..0x58` (`[u8; 3]`): label background color `[R, G, B]`.
    pub background_color_rgb: [u8; 3],
    // Cross-feed (print-head axis) coordinates: signed int16_le (0x58..=0x6F)
    /// `0x58..0x5A` (`int16_le`): cross-feed paper start in 0.01 mm.
    pub header_paper_begin_cent_mm: i16,
    /// `0x5A..0x5C` (`int16_le`): cross-feed printable start in 0.01 mm.
    pub header_printable_begin_cent_mm: i16,
    /// `0x5C..0x5E` (`int16_le`): cross-feed guarantee start in 0.01 mm.
    pub header_guarantee_begin_cent_mm: i16,
    /// `0x5E..0x60` (`int16_le`): cross-feed guarantee end in 0.01 mm.
    pub header_guarantee_end_cent_mm: i16,
    /// `0x60..0x62` (`int16_le`): cross-feed printable end in 0.01 mm.
    pub header_printable_end_cent_mm: i16,
    /// `0x62..0x64` (`int16_le`): cross-feed paper end in 0.01 mm.
    pub header_paper_end_cent_mm: i16,
    /// `0x64..0x66` (`int16_le`): cross-feed paper start in dots.
    pub header_paper_begin_dot: i16,
    /// `0x66..0x68` (`int16_le`): cross-feed printable start in dots.
    pub header_printable_begin_dot: i16,
    /// `0x68..0x6A` (`int16_le`): cross-feed guarantee start in dots.
    pub header_guarantee_begin_dot: i16,
    /// `0x6A..0x6C` (`int16_le`): cross-feed guarantee end in dots.
    pub header_guarantee_end_dot: i16,
    /// `0x6C..0x6E` (`int16_le`): cross-feed printable end in dots.
    pub header_printable_end_dot: i16,
    /// `0x6E..0x70` (`int16_le`): cross-feed paper end in dots.
    pub header_paper_end_dot: i16,
    // Feed-axis coordinates & gap: unsigned uint16_le (0x70..=0x89)
    /// `0x70..0x72` (`uint16_le`): feed-axis paper start in 0.01 mm.
    pub feeder_paper_begin_cent_mm: u16,
    /// `0x72..0x74` (`uint16_le`): feed-axis printable start in 0.01 mm.
    pub feeder_printable_begin_cent_mm: u16,
    /// `0x74..0x76` (`uint16_le`): feed-axis guarantee start in 0.01 mm.
    pub feeder_guarantee_begin_cent_mm: u16,
    /// `0x76..0x78` (`uint16_le`): feed-axis guarantee end in 0.01 mm.
    pub feeder_guarantee_end_cent_mm: u16,
    /// `0x78..0x7A` (`uint16_le`): feed-axis printable end in 0.01 mm.
    pub feeder_printable_end_cent_mm: u16,
    /// `0x7A..0x7C` (`uint16_le`): feed-axis paper end in 0.01 mm.
    pub feeder_paper_end_cent_mm: u16,
    /// `0x7C..0x7E` (`uint16_le`): approximate inter-label gap in 0.01 mm.
    pub approximate_label_gap_cent_mm: u16,
    /// `0x7E..0x80` (`uint16_le`): feed-axis paper start in dots.
    pub feeder_paper_begin_dot: u16,
    /// `0x80..0x82` (`uint16_le`): feed-axis printable start in dots.
    pub feeder_printable_begin_dot: u16,
    /// `0x82..0x84` (`uint16_le`): feed-axis guarantee start in dots.
    pub feeder_guarantee_begin_dot: u16,
    /// `0x84..0x86` (`uint16_le`): feed-axis guarantee end in dots.
    pub feeder_guarantee_end_dot: u16,
    /// `0x86..0x88` (`uint16_le`): feed-axis printable end in dots.
    pub feeder_printable_end_dot: u16,
    /// `0x88..0x8A` (`uint16_le`): feed-axis paper end in dots.
    pub feeder_paper_end_dot: u16,
    /// `0x8A` (`uint8`): manufacturer identifier.
    pub manufacturer_id: u8,
    /// `0x8B` (`uint8`): tape/label width in mm.
    pub tape_width_mm: u8,
    /// `0x8C` (`uint8`): tape/label length in mm (`0` for continuous roll).
    pub tape_length_mm: u8,
}

/// Raw cross-feed (print-head axis) and feed-axis dot coordinates from a 141-byte v1 media chip.
///
/// Cross-feed coordinates are signed `i16` dots relative to pin 0 of the left-aligned print head;
/// paper edges may lie outside `0..=head_dot_count`. Feed-axis coordinates are unsigned 300 dpi
/// dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ql2ChipGeometryDots {
    pub header_paper_begin_dot: i16,
    pub header_printable_begin_dot: i16,
    pub header_guarantee_begin_dot: i16,
    pub header_guarantee_end_dot: i16,
    pub header_printable_end_dot: i16,
    pub header_paper_end_dot: i16,
    pub feeder_paper_begin_dot: u16,
    pub feeder_printable_begin_dot: u16,
    pub feeder_guarantee_begin_dot: u16,
    pub feeder_guarantee_end_dot: u16,
    pub feeder_printable_end_dot: u16,
    pub feeder_paper_end_dot: u16,
}

/// High-level semantic summary of a decoded media-chip record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ql2LoadedChipMedia {
    pub paper_size_id: u16,
    pub product_name_mm: String,
    pub product_name_inch: String,
    pub kind: Ql2MediaKind,
    pub shape: Ql2ChipShape,
    pub color_structure: Ql2ChipColorStructure,
    pub text_color_1_rgb: [u8; 3],
    pub text_color_2_rgb: [u8; 3],
    pub background_color_rgb: [u8; 3],
    pub width_mm: u8,
    pub length_mm: u8,
    pub width_cent_inch: u16,
    pub length_cent_inch: u16,
    pub total_length_mm: u16,
    pub effective_print_width_cent_mm: u16,
    pub head_dot_count: u16,
    pub printable_dots_cross_feed: Option<u32>,
    pub printable_dots_feed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry_dots: Option<Ql2ChipGeometryDots>,
    pub constraints_raw: u8,
    pub manufacturer_id: u8,
    pub matched_catalog_code: Option<String>,
    pub matched_catalog_name: Option<String>,
    pub display_name: String,
}

fn read_u16_le(buf: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([buf[offset], buf[offset + 1]])
}

fn read_i16_le(buf: &[u8], offset: usize) -> i16 {
    i16::from_le_bytes([buf[offset], buf[offset + 1]])
}

fn write_u16_le(buf: &mut [u8], offset: usize, value: u16) {
    let bytes = value.to_le_bytes();
    buf[offset] = bytes[0];
    buf[offset + 1] = bytes[1];
}

fn write_i16_le(buf: &mut [u8], offset: usize, value: i16) {
    let bytes = value.to_le_bytes();
    buf[offset] = bytes[0];
    buf[offset + 1] = bytes[1];
}

fn read_fixed_cstr(slice: &[u8]) -> Result<String> {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let text = std::str::from_utf8(&slice[..end]).context("耗材芯片名称编码无效")?;
    Ok(text.to_owned())
}

fn write_fixed_cstr(dest: &mut [u8], text: &str) -> Result<()> {
    let raw = text.as_bytes();
    ensure!(raw.len() <= dest.len(), "耗材芯片名称超出长度上限");
    dest.fill(0);
    dest[..raw.len()].copy_from_slice(raw);
    Ok(())
}

impl Ql2MediaChipV1 {
    /// Decodes a strict 141-byte v1 binary slice into all 42 fields.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == V1_BINARY_LEN, "耗材芯片数据长度无效");
        Ok(Self {
            paper_size_id: read_u16_le(bytes, 0x00),
            product_name_mm: read_fixed_cstr(&bytes[0x02..0x22])?,
            product_name_inch: read_fixed_cstr(&bytes[0x22..0x42])?,
            tape_width_cent_inch: read_u16_le(bytes, 0x42),
            tape_length_cent_inch: read_u16_le(bytes, 0x44),
            media_total_length_mm: read_u16_le(bytes, 0x46),
            media_constraints: bytes[0x48],
            media_shape_type: bytes[0x49],
            effective_print_width_cent_mm: read_u16_le(bytes, 0x4A),
            head_dot_count: read_u16_le(bytes, 0x4C),
            media_color_type: bytes[0x4E],
            text_color_1_rgb: [bytes[0x4F], bytes[0x50], bytes[0x51]],
            text_color_2_rgb: [bytes[0x52], bytes[0x53], bytes[0x54]],
            background_color_rgb: [bytes[0x55], bytes[0x56], bytes[0x57]],
            header_paper_begin_cent_mm: read_i16_le(bytes, 0x58),
            header_printable_begin_cent_mm: read_i16_le(bytes, 0x5A),
            header_guarantee_begin_cent_mm: read_i16_le(bytes, 0x5C),
            header_guarantee_end_cent_mm: read_i16_le(bytes, 0x5E),
            header_printable_end_cent_mm: read_i16_le(bytes, 0x60),
            header_paper_end_cent_mm: read_i16_le(bytes, 0x62),
            header_paper_begin_dot: read_i16_le(bytes, 0x64),
            header_printable_begin_dot: read_i16_le(bytes, 0x66),
            header_guarantee_begin_dot: read_i16_le(bytes, 0x68),
            header_guarantee_end_dot: read_i16_le(bytes, 0x6A),
            header_printable_end_dot: read_i16_le(bytes, 0x6C),
            header_paper_end_dot: read_i16_le(bytes, 0x6E),
            feeder_paper_begin_cent_mm: read_u16_le(bytes, 0x70),
            feeder_printable_begin_cent_mm: read_u16_le(bytes, 0x72),
            feeder_guarantee_begin_cent_mm: read_u16_le(bytes, 0x74),
            feeder_guarantee_end_cent_mm: read_u16_le(bytes, 0x76),
            feeder_printable_end_cent_mm: read_u16_le(bytes, 0x78),
            feeder_paper_end_cent_mm: read_u16_le(bytes, 0x7A),
            approximate_label_gap_cent_mm: read_u16_le(bytes, 0x7C),
            feeder_paper_begin_dot: read_u16_le(bytes, 0x7E),
            feeder_printable_begin_dot: read_u16_le(bytes, 0x80),
            feeder_guarantee_begin_dot: read_u16_le(bytes, 0x82),
            feeder_guarantee_end_dot: read_u16_le(bytes, 0x84),
            feeder_printable_end_dot: read_u16_le(bytes, 0x86),
            feeder_paper_end_dot: read_u16_le(bytes, 0x88),
            manufacturer_id: bytes[0x8A],
            tape_width_mm: bytes[0x8B],
            tape_length_mm: bytes[0x8C],
        })
    }

    /// Encodes all 42 fields into the exact 141-byte v1 binary layout.
    pub fn to_bytes(&self) -> Result<[u8; V1_BINARY_LEN]> {
        let mut out = [0_u8; V1_BINARY_LEN];
        write_u16_le(&mut out, 0x00, self.paper_size_id);
        write_fixed_cstr(&mut out[0x02..0x22], &self.product_name_mm)?;
        write_fixed_cstr(&mut out[0x22..0x42], &self.product_name_inch)?;
        write_u16_le(&mut out, 0x42, self.tape_width_cent_inch);
        write_u16_le(&mut out, 0x44, self.tape_length_cent_inch);
        write_u16_le(&mut out, 0x46, self.media_total_length_mm);
        out[0x48] = self.media_constraints;
        out[0x49] = self.media_shape_type;
        write_u16_le(&mut out, 0x4A, self.effective_print_width_cent_mm);
        write_u16_le(&mut out, 0x4C, self.head_dot_count);
        out[0x4E] = self.media_color_type;
        out[0x4F..0x52].copy_from_slice(&self.text_color_1_rgb);
        out[0x52..0x55].copy_from_slice(&self.text_color_2_rgb);
        out[0x55..0x58].copy_from_slice(&self.background_color_rgb);
        write_i16_le(&mut out, 0x58, self.header_paper_begin_cent_mm);
        write_i16_le(&mut out, 0x5A, self.header_printable_begin_cent_mm);
        write_i16_le(&mut out, 0x5C, self.header_guarantee_begin_cent_mm);
        write_i16_le(&mut out, 0x5E, self.header_guarantee_end_cent_mm);
        write_i16_le(&mut out, 0x60, self.header_printable_end_cent_mm);
        write_i16_le(&mut out, 0x62, self.header_paper_end_cent_mm);
        write_i16_le(&mut out, 0x64, self.header_paper_begin_dot);
        write_i16_le(&mut out, 0x66, self.header_printable_begin_dot);
        write_i16_le(&mut out, 0x68, self.header_guarantee_begin_dot);
        write_i16_le(&mut out, 0x6A, self.header_guarantee_end_dot);
        write_i16_le(&mut out, 0x6C, self.header_printable_end_dot);
        write_i16_le(&mut out, 0x6E, self.header_paper_end_dot);
        write_u16_le(&mut out, 0x70, self.feeder_paper_begin_cent_mm);
        write_u16_le(&mut out, 0x72, self.feeder_printable_begin_cent_mm);
        write_u16_le(&mut out, 0x74, self.feeder_guarantee_begin_cent_mm);
        write_u16_le(&mut out, 0x76, self.feeder_guarantee_end_cent_mm);
        write_u16_le(&mut out, 0x78, self.feeder_printable_end_cent_mm);
        write_u16_le(&mut out, 0x7A, self.feeder_paper_end_cent_mm);
        write_u16_le(&mut out, 0x7C, self.approximate_label_gap_cent_mm);
        write_u16_le(&mut out, 0x7E, self.feeder_paper_begin_dot);
        write_u16_le(&mut out, 0x80, self.feeder_printable_begin_dot);
        write_u16_le(&mut out, 0x82, self.feeder_guarantee_begin_dot);
        write_u16_le(&mut out, 0x84, self.feeder_guarantee_end_dot);
        write_u16_le(&mut out, 0x86, self.feeder_printable_end_dot);
        write_u16_le(&mut out, 0x88, self.feeder_paper_end_dot);
        out[0x8A] = self.manufacturer_id;
        out[0x8B] = self.tape_width_mm;
        out[0x8C] = self.tape_length_mm;
        Ok(out)
    }

    /// Decoded media kind (`tape_length_mm == 0` -> Continuous, otherwise DieCut).
    pub const fn media_kind(&self) -> Ql2MediaKind {
        if self.tape_length_mm == 0 {
            Ql2MediaKind::Continuous
        } else {
            Ql2MediaKind::DieCut
        }
    }

    pub const fn shape(&self) -> Ql2ChipShape {
        Ql2ChipShape::from_byte(self.media_shape_type)
    }

    pub const fn color_structure(&self) -> Ql2ChipColorStructure {
        Ql2ChipColorStructure::from_byte(self.media_color_type)
    }

    /// Derives a semantic summary, optionally matching against a specific model's media catalog.
    pub fn summarize(&self, model: Option<&Ql2Model>) -> Ql2LoadedChipMedia {
        let kind = self.media_kind();
        let shape = self.shape();
        let color_structure = self.color_structure();
        let printable_dots_cross_feed = self
            .header_printable_end_dot
            .checked_sub(self.header_printable_begin_dot)
            .and_then(|diff| u32::try_from(diff).ok())
            .filter(|&dots| dots > 0);
        let printable_dots_feed = self
            .feeder_printable_end_dot
            .checked_sub(self.feeder_printable_begin_dot)
            .filter(|&dots| dots > 0)
            .map(u32::from);
        let matched = model.and_then(|m| {
            media::find_by_id(m, self.paper_size_id)
                .filter(|entry| {
                    entry.kind == kind
                        && entry.wire_width_mm == self.tape_width_mm
                        && entry.wire_length_mm == self.tape_length_mm
                })
                .or_else(|| {
                    media::find_by_status(
                        m,
                        kind.wire_code(),
                        self.tape_width_mm,
                        self.tape_length_mm,
                    )
                })
        });
        let geometry_dots = Some(Ql2ChipGeometryDots {
            header_paper_begin_dot: self.header_paper_begin_dot,
            header_printable_begin_dot: self.header_printable_begin_dot,
            header_guarantee_begin_dot: self.header_guarantee_begin_dot,
            header_guarantee_end_dot: self.header_guarantee_end_dot,
            header_printable_end_dot: self.header_printable_end_dot,
            header_paper_end_dot: self.header_paper_end_dot,
            feeder_paper_begin_dot: self.feeder_paper_begin_dot,
            feeder_printable_begin_dot: self.feeder_printable_begin_dot,
            feeder_guarantee_begin_dot: self.feeder_guarantee_begin_dot,
            feeder_guarantee_end_dot: self.feeder_guarantee_end_dot,
            feeder_printable_end_dot: self.feeder_printable_end_dot,
            feeder_paper_end_dot: self.feeder_paper_end_dot,
        });
        let display_name = if !self.product_name_mm.trim().is_empty() {
            self.product_name_mm.trim().to_owned()
        } else if let Some(entry) = matched {
            entry.display_name()
        } else if kind == Ql2MediaKind::Continuous {
            format!("{} {} mm", kind.label(), self.tape_width_mm)
        } else {
            format!(
                "{} {}×{} mm",
                kind.label(),
                self.tape_width_mm,
                self.tape_length_mm
            )
        };
        Ql2LoadedChipMedia {
            paper_size_id: self.paper_size_id,
            product_name_mm: self.product_name_mm.clone(),
            product_name_inch: self.product_name_inch.clone(),
            kind,
            shape,
            color_structure,
            text_color_1_rgb: self.text_color_1_rgb,
            text_color_2_rgb: self.text_color_2_rgb,
            background_color_rgb: self.background_color_rgb,
            width_mm: self.tape_width_mm,
            length_mm: self.tape_length_mm,
            width_cent_inch: self.tape_width_cent_inch,
            length_cent_inch: self.tape_length_cent_inch,
            total_length_mm: self.media_total_length_mm,
            effective_print_width_cent_mm: self.effective_print_width_cent_mm,
            head_dot_count: self.head_dot_count,
            printable_dots_cross_feed,
            printable_dots_feed,
            geometry_dots,
            constraints_raw: self.media_constraints,
            manufacturer_id: self.manufacturer_id,
            matched_catalog_code: matched.map(|entry| entry.code.to_owned()),
            matched_catalog_name: matched.map(|entry| entry.name.to_owned()),
            display_name,
        }
    }
}

/// Parses the 5-byte DC1 media-chip response header (`49 4C <res> <len_u16_le>`).
pub fn parse_dc1_header(bytes: &[u8]) -> Result<Ql2Dc1Header> {
    ensure!(bytes.len() >= DC1_HEADER_LEN, "耗材芯片响应不完整");
    ensure!(
        bytes[0] == DC1_CMD1 && bytes[1] == DC1_CMD2,
        "耗材芯片响应头无效"
    );
    let result = match bytes[2] {
        DC1_RESULT_OK => Ql2Dc1Result::Ok,
        DC1_RESULT_ERROR => Ql2Dc1Result::Error,
        _ => bail!("耗材芯片响应状态无效"),
    };
    let payload_len = u16::from_le_bytes([bytes[3], bytes[4]]);
    Ok(Ql2Dc1Header {
        cmd1: bytes[0],
        cmd2: bytes[1],
        result,
        payload_len,
    })
}

/// Extracts and decodes the 141-byte v1 binary payload under BSON key `"1"` from a raw BSON
/// document (as returned directly by SNMP OID `1.3.6.1.4.1.2435.3.3.9.1.8.1.50.1.2.1` or inside a
/// DC1 response).
pub fn decode_bson_media_chip(bson: &[u8]) -> Result<Ql2MediaChipV1> {
    ensure!(bson.len() >= 5, "耗材芯片数据不完整");
    let doc_len = i32::from_le_bytes([bson[0], bson[1], bson[2], bson[3]]);
    ensure!(
        doc_len >= 5 && doc_len as usize == bson.len(),
        "耗材芯片文档长度无效"
    );
    ensure!(
        *bson.last().unwrap_or(&0xFF) == 0x00,
        "耗材芯片文档格式无效"
    );

    let mut pos = 4_usize;
    let end = bson.len() - 1;
    let mut found_v1: Option<&[u8]> = None;
    while pos < end {
        let elem_type = bson[pos];
        pos += 1;
        let nul_rel = bson[pos..end]
            .iter()
            .position(|&b| b == 0)
            .context("耗材芯片字段名无效")?;
        let key = &bson[pos..pos + nul_rel];
        pos += nul_rel + 1;

        match elem_type {
            BSON_TYPE_BINARY => {
                ensure!(pos + 5 <= end, "耗材芯片数据被截断");
                let bin_len =
                    i32::from_le_bytes([bson[pos], bson[pos + 1], bson[pos + 2], bson[pos + 3]]);
                ensure!(bin_len >= 0, "耗材芯片数据长度无效");
                let bin_len = bin_len as usize;
                let _subtype = bson[pos + 4];
                pos += 5;
                ensure!(pos + bin_len <= end, "耗材芯片数据被截断");
                let payload = &bson[pos..pos + bin_len];
                pos += bin_len;
                if key == b"1" {
                    ensure!(payload.len() == V1_BINARY_LEN, "耗材芯片版本数据长度无效");
                    found_v1 = Some(payload);
                }
            }
            0x01 | 0x09 | 0x11 | 0x12 => {
                ensure!(pos + 8 <= end, "耗材芯片数据被截断");
                pos += 8;
            }
            0x02 | 0x0D | 0x0E => {
                ensure!(pos + 4 <= end, "耗材芯片数据被截断");
                let slen =
                    i32::from_le_bytes([bson[pos], bson[pos + 1], bson[pos + 2], bson[pos + 3]]);
                ensure!(slen >= 1, "耗材芯片文档格式无效");
                pos += 4 + slen as usize;
                ensure!(pos <= end, "耗材芯片数据被截断");
            }
            0x03 | 0x04 => {
                ensure!(pos + 4 <= end, "耗材芯片数据被截断");
                let sub_len =
                    i32::from_le_bytes([bson[pos], bson[pos + 1], bson[pos + 2], bson[pos + 3]]);
                ensure!(sub_len >= 5, "耗材芯片文档格式无效");
                pos += sub_len as usize;
                ensure!(pos <= end, "耗材芯片数据被截断");
            }
            0x08 => {
                ensure!(pos < end, "耗材芯片数据被截断");
                pos += 1;
            }
            0x0A => {}
            0x10 => {
                ensure!(pos + 4 <= end, "耗材芯片数据被截断");
                pos += 4;
            }
            _ => bail!("不支持的耗材芯片文档字段"),
        }
    }
    let payload = found_v1.context("缺少耗材芯片数据")?;
    Ql2MediaChipV1::from_bytes(payload)
}

/// Encodes a [`Ql2MediaChipV1`] record into the exact 154-byte BSON document (`key "1"`).
pub fn encode_bson_media_chip(chip: &Ql2MediaChipV1) -> Result<[u8; BSON_DOCUMENT_LEN]> {
    let payload = chip.to_bytes()?;
    let mut out = [0_u8; BSON_DOCUMENT_LEN];
    out[0..4].copy_from_slice(&(BSON_DOCUMENT_LEN as i32).to_le_bytes());
    out[4] = BSON_TYPE_BINARY;
    out[5] = b'1';
    out[6] = 0x00;
    out[7..11].copy_from_slice(&(V1_BINARY_LEN as i32).to_le_bytes());
    out[11] = BSON_SUBTYPE_GENERIC;
    out[12..12 + V1_BINARY_LEN].copy_from_slice(&payload);
    out[BSON_DOCUMENT_LEN - 1] = 0x00;
    Ok(out)
}

/// Decodes a complete DC1 media-chip response (`5B header + BSON payload`, normally 159 bytes).
pub fn decode_dc1_response(response: &[u8]) -> Result<Ql2MediaChipV1> {
    let header = parse_dc1_header(response)?;
    ensure!(header.result == Ql2Dc1Result::Ok, "耗材芯片读取失败");
    let expected_total = DC1_HEADER_LEN + usize::from(header.payload_len);
    ensure!(response.len() == expected_total, "耗材芯片响应不完整");
    decode_bson_media_chip(&response[DC1_HEADER_LEN..])
}

/// Encodes a [`Ql2MediaChipV1`] record into a complete 159-byte DC1 + BSON response frame.
pub fn encode_dc1_response(chip: &Ql2MediaChipV1) -> Result<[u8; DC1_RESPONSE_LEN]> {
    let bson = encode_bson_media_chip(chip)?;
    let mut out = [0_u8; DC1_RESPONSE_LEN];
    out[0] = DC1_CMD1;
    out[1] = DC1_CMD2;
    out[2] = DC1_RESULT_OK;
    out[3..5].copy_from_slice(&(BSON_DOCUMENT_LEN as u16).to_le_bytes());
    out[DC1_HEADER_LEN..].copy_from_slice(&bson);
    Ok(out)
}
