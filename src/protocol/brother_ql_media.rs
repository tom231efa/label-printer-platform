//! Complete official DK continuous-roll and die-cut label geometry tables for Brother `ql-g`.
//!
//! Sources:
//! - Raster Command Reference: QL-600 / QL-710W / QL-720NW v1.02, pp.13–15, 19, 24–25
//! - Raster Command Reference: QL-800 / QL-810W / QL-820NWB v1.01, pp.13–16, 19–20, 25–26
//! - Raster Command Reference: QL-1100 / QL-1110NWB / QL-1115NWB v1.00, pp.13–16, 19–20, 25–27
//!
//! Note on documented errata in QL-1100 / QL-1110NWB / QL-1115NWB v1.00:
//! - Page 19 (62 mm continuous) prints left=544, print=696, right=44 (sum=1284 != 1296).
//! - Page 20 (62 mm × 29 mm / 62 mm × 100 mm die-cut) prints left=554, print=696, right=56
//!   (sum=1306 != 1296).
//!
//! The confirmed 1296-pin alignment used here is `left=544, print=696, right=56` (sum=1296).
use super::models::QlModel;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// DK media kind used in `ESC i z` (`n2`) and 32-byte status frames (byte 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlMediaKind {
    /// Continuous length DK tape (`0x0A` in `ESC i z`; `0x0A` or `0x4A` in status byte 11).
    Continuous,
    /// Pre-cut die-cut DK labels (`0x0B` in `ESC i z`; `0x0B` or `0x4B` in status byte 11).
    DieCut,
}

impl QlMediaKind {
    /// Byte written to `ESC i z` (`n2`) across all `ql-g` models.
    pub const fn wire_code(self) -> u8 {
        match self {
            Self::Continuous => 0x0A,
            Self::DieCut => 0x0B,
        }
    }

    /// Parses status frame byte 11 (`0x0A`/`0x0B` per QL-1100 v1.00 p.27; `0x4A`/`0x4B` per
    /// QL-600 v1.02 p.25 and QL-800 v1.01 p.26; `0x8A`/`0x8B` for QL-1115NWB thermal rolls).
    pub const fn from_status_code(code: u8) -> Option<Self> {
        match code {
            0x0A | 0x4A | 0x8A => Some(Self::Continuous),
            0x0B | 0x4B | 0x8B => Some(Self::DieCut),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Continuous => "连续卷",
            Self::DieCut => "模切标签",
        }
    }
}

/// Physical outline shape of a DK medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlMediaShape {
    Continuous,
    Rectangular,
    Round,
}

/// Confirmed geometry and wire parameters for one DK roll or die-cut label on one print-head size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct QlMedia {
    /// Official Paper ID from section 2.3.2 of the QL Raster Command Reference.
    pub id: u16,
    /// Stable lookup key (e.g. `"62"`, `"103"`, `"29x90"`, `"103x164"`, `"58dia"`).
    pub code: &'static str,
    /// Human-readable size label.
    pub name: &'static str,
    pub kind: QlMediaKind,
    pub shape: QlMediaShape,
    /// Target print-head pin count (`720` or `1296`).
    pub head_pins: u32,
    /// Physical label/roll width in millimetres.
    pub width_mm: f64,
    /// Physical die-cut label length in millimetres (`None` for continuous rolls).
    pub length_mm: Option<f64>,
    /// Width code in `ESC i z` (`n3`) and status byte 10 (`104` for 103 mm media).
    pub wire_width_mm: u8,
    /// Default length code in `ESC i z` (`n4`) and status byte 17 (`0` for continuous).
    /// Call `wire_length_for(model)` to account for the 60×86 mm difference (`86` vs `87`).
    pub default_wire_length_mm: u8,
    /// Printable pins across the roll (image height at 300 dpi).
    pub printable_pins: u32,
    /// Fixed printable raster lines at 300 dpi for die-cut labels (`None` for continuous).
    pub printable_length_dots_300: Option<u32>,
    /// Unused pins on the left-margin side (`0 pin` / last byte end of the raster line).
    pub left_margin_pins: u32,
    /// Unused pins on the right-margin side (first byte / high-pin end of the raster line).
    pub right_margin_pins: u32,
    /// Physical width offset from edge to print area, in 300 dpi dots (manual column 5).
    pub width_offset_dots: u16,
    /// Physical length offset from edge to print area, in 300 dpi dots (manual column 6).
    pub length_offset_dots: u16,
    /// Whether this entry supports QL-8xx black/red two-color DK-2251 printing.
    pub two_color_capable: bool,
    /// Whether this entry uses the QL-1115NWB direct-thermal wire type (`0x8A` / `0x8B`).
    pub is_dt: bool,
    /// Requires `media_support.supports_54x29_die_cut` (QL-8xx only).
    requires_54x29: bool,
    /// Requires QL-800 or QL-820NWB (`model_code` `0x38` / `0x41`; excludes QL-810W).
    requires_ql800_or_820: bool,
    /// Requires `media_support.supports_103mm_media` (QL-1100 / QL-1110NWB only; not QL-1115NWB).
    requires_103mm: bool,
}

impl QlMedia {
    pub const fn is_continuous(&self) -> bool {
        matches!(self.kind, QlMediaKind::Continuous)
    }

    pub const fn is_die_cut(&self) -> bool {
        matches!(self.kind, QlMediaKind::DieCut)
    }

    /// Byte written to `ESC i z` (`n2`) for this medium (`0x0A`/`0x0B` standard; `0x8A`/`0x8B`
    /// for QL-1115NWB direct-thermal rolls).
    pub const fn wire_media_type(&self) -> u8 {
        match (self.is_dt, self.kind) {
            (false, QlMediaKind::Continuous) => 0x0A,
            (false, QlMediaKind::DieCut) => 0x0B,
            (true, QlMediaKind::Continuous) => 0x8A,
            (true, QlMediaKind::DieCut) => 0x8B,
        }
    }

    /// Whether this DK medium entry is supported by `model`.
    pub const fn is_supported_by(&self, model: &QlModel) -> bool {
        if self.head_pins != model.head_pins {
            return false;
        }
        if self.requires_54x29 && !model.media_support.supports_54x29_die_cut {
            return false;
        }
        if self.requires_ql800_or_820 && !matches!(model.model_code, 0x38 | 0x41) {
            return false;
        }
        if self.is_dt && model.model_code != 0x45 {
            return false;
        }
        if self.requires_103mm && !model.media_support.supports_103mm_media {
            return false;
        }
        if self.wire_width_mm == 102 && !model.media_support.supports_102mm_media {
            return false;
        }
        true
    }

    /// Length byte (`n4` / status byte 17) for this medium on `model`.
    /// 60×86 mm reports/expects `87` on QL-600/11xx and `86` on QL-8xx.
    pub const fn wire_length_for(&self, model: &QlModel) -> u8 {
        if self.id == 383 {
            model.protocol.media_60x86_length_code
        } else {
            self.default_wire_length_mm
        }
    }
}

/// Human-readable Chinese label for a status frame byte 11 media-type code.
pub const fn media_kind_name(code: u8) -> Option<&'static str> {
    match code {
        0x00 => Some("未装标签卷"),
        0x0A | 0x4A | 0x8A => Some("连续卷"),
        0x0B | 0x4B | 0x8B => Some("模切标签"),
        _ => None,
    }
}

const fn continuous(
    id: u16,
    label: (&'static str, &'static str),
    head_pins: u32,
    width: (f64, u8),
    pins: (u32, u32, u32),
    opts: (u16, bool, bool),
) -> QlMedia {
    QlMedia {
        id,
        code: label.0,
        name: label.1,
        kind: QlMediaKind::Continuous,
        shape: QlMediaShape::Continuous,
        head_pins,
        width_mm: width.0,
        length_mm: None,
        wire_width_mm: width.1,
        default_wire_length_mm: 0,
        printable_pins: pins.1,
        printable_length_dots_300: None,
        left_margin_pins: pins.0,
        right_margin_pins: pins.2,
        width_offset_dots: opts.0,
        length_offset_dots: 35,
        two_color_capable: opts.1,
        is_dt: false,
        requires_54x29: false,
        requires_ql800_or_820: false,
        requires_103mm: opts.2,
    }
}

const fn rect(
    id: u16,
    label: (&'static str, &'static str),
    head_pins: u32,
    dims: (f64, f64, u8, u8),
    pins: (u32, u32, u32),
    layout: (u32, u16, u16, bool, bool),
) -> QlMedia {
    QlMedia {
        id,
        code: label.0,
        name: label.1,
        kind: QlMediaKind::DieCut,
        shape: QlMediaShape::Rectangular,
        head_pins,
        width_mm: dims.0,
        length_mm: Some(dims.1),
        wire_width_mm: dims.2,
        default_wire_length_mm: dims.3,
        printable_pins: pins.1,
        printable_length_dots_300: Some(layout.0),
        left_margin_pins: pins.0,
        right_margin_pins: pins.2,
        width_offset_dots: layout.1,
        length_offset_dots: layout.2,
        two_color_capable: false,
        is_dt: false,
        requires_54x29: layout.3,
        requires_ql800_or_820: false,
        requires_103mm: layout.4,
    }
}

const fn rect_ql800_820(
    id: u16,
    label: (&'static str, &'static str),
    dims: (f64, f64, u8, u8),
    pins: (u32, u32, u32),
    dots: u32,
) -> QlMedia {
    let mut m = rect(id, label, 720, dims, pins, (dots, 18, 35, false, false));
    m.requires_ql800_or_820 = true;
    m
}

const fn dt_continuous(
    id: u16,
    label: (&'static str, &'static str),
    width: (f64, u8),
    pins: (u32, u32, u32),
) -> QlMedia {
    let mut m = continuous(id, label, 1_296, width, pins, (18, false, false));
    m.is_dt = true;
    m
}

const fn dt_rect(
    id: u16,
    label: (&'static str, &'static str),
    dims: (f64, f64, u8, u8),
    pins: (u32, u32, u32),
    dots_and_len_offset: (u32, u16),
) -> QlMedia {
    let mut m = rect(
        id,
        label,
        1_296,
        dims,
        pins,
        (
            dots_and_len_offset.0,
            18,
            dots_and_len_offset.1,
            false,
            false,
        ),
    );
    m.is_dt = true;
    m
}

const fn round(
    id: u16,
    label: (&'static str, &'static str),
    head_pins: u32,
    diameter: (f64, u8),
    pins: (u32, u32, u32),
    dots_and_offset: (u32, u16),
) -> QlMedia {
    QlMedia {
        id,
        code: label.0,
        name: label.1,
        kind: QlMediaKind::DieCut,
        shape: QlMediaShape::Round,
        head_pins,
        width_mm: diameter.0,
        length_mm: Some(diameter.0),
        wire_width_mm: diameter.1,
        default_wire_length_mm: diameter.1,
        printable_pins: pins.1,
        printable_length_dots_300: Some(dots_and_offset.0),
        left_margin_pins: pins.0,
        right_margin_pins: pins.2,
        width_offset_dots: dots_and_offset.1,
        length_offset_dots: dots_and_offset.1,
        two_color_capable: false,
        is_dt: false,
        requires_54x29: false,
        requires_ql800_or_820: false,
        requires_103mm: false,
    }
}

/// Complete confirmed DK media table for 720-pin models (`QL-600`, `QL-800`, `QL-810W`, `QL-820NWB`).
/// Every entry satisfies `left_margin_pins + printable_pins + right_margin_pins == 720`.
pub const MEDIA_720: &[QlMedia] = &[
    // Continuous length tapes (6 widths)
    continuous(
        257,
        ("12", "12 mm"),
        720,
        (12.0, 12),
        (585, 106, 29),
        (18, false, false),
    ),
    continuous(
        258,
        ("29", "29 mm"),
        720,
        (29.0, 29),
        (408, 306, 6),
        (18, false, false),
    ),
    continuous(
        264,
        ("38", "38 mm"),
        720,
        (38.0, 38),
        (295, 413, 12),
        (18, false, false),
    ),
    continuous(
        262,
        ("50", "50 mm"),
        720,
        (50.0, 50),
        (154, 554, 12),
        (18, false, false),
    ),
    continuous(
        261,
        ("54", "54 mm"),
        720,
        (53.8, 54),
        (130, 590, 0),
        (23, false, false),
    ),
    continuous(
        259,
        ("62", "62 mm"),
        720,
        (62.0, 62),
        (12, 696, 12),
        (18, true, false),
    ),
    // Die-cut labels (14 common + 54×29 mm on QL-8xx)
    rect(
        269,
        ("17x54", "17×54 mm"),
        720,
        (17.0, 53.9, 17, 54),
        (555, 165, 0),
        (566, 18, 35, false, false),
    ),
    rect(
        270,
        ("17x87", "17×87 mm"),
        720,
        (17.0, 86.9, 17, 87),
        (555, 165, 0),
        (956, 18, 35, false, false),
    ),
    rect(
        370,
        ("23x23", "23×23 mm"),
        720,
        (23.0, 23.0, 23, 23),
        (442, 236, 42),
        (202, 18, 35, false, false),
    ),
    rect(
        358,
        ("29x42", "29×42 mm"),
        720,
        (29.0, 41.9, 29, 42),
        (408, 306, 6),
        (425, 18, 35, false, false),
    ),
    rect(
        271,
        ("29x90", "29×90 mm"),
        720,
        (29.0, 89.8, 29, 90),
        (408, 306, 6),
        (991, 18, 35, false, false),
    ),
    rect(
        272,
        ("38x90", "38×90 mm"),
        720,
        (38.0, 89.8, 38, 90),
        (295, 413, 12),
        (991, 18, 35, false, false),
    ),
    rect(
        367,
        ("39x48", "39×48 mm"),
        720,
        (39.0, 47.8, 39, 48),
        (289, 425, 6),
        (495, 18, 35, false, false),
    ),
    rect(
        374,
        ("52x29", "52×29 mm"),
        720,
        (52.0, 28.9, 52, 29),
        (142, 578, 0),
        (271, 18, 35, false, false),
    ),
    rect(
        382,
        ("54x29", "54×29 mm"),
        720,
        (54.0, 28.9, 54, 29),
        (59, 602, 59),
        (271, 18, 35, true, false),
    ),
    rect(
        383,
        ("60x86", "60×86 mm"),
        720,
        (60.0, 86.8, 60, 87),
        (24, 672, 24),
        (954, 18, 35, false, false),
    ),
    rect(
        274,
        ("62x29", "62×29 mm"),
        720,
        (62.0, 28.9, 62, 29),
        (12, 696, 12),
        (271, 18, 35, false, false),
    ),
    rect_ql800_820(
        388,
        ("62x60", "62×60 mm"),
        (62.0, 60.6, 62, 61),
        (12, 696, 12),
        645,
    ),
    rect_ql800_820(
        389,
        ("62x75", "62×75 mm"),
        (62.0, 75.4, 62, 75),
        (12, 696, 12),
        820,
    ),
    rect(
        275,
        ("62x100", "62×100 mm"),
        720,
        (62.0, 99.8, 62, 100),
        (12, 696, 12),
        (1_109, 18, 35, false, false),
    ),
    round(
        362,
        ("12dia", "12 mm 圆形"),
        720,
        (12.0, 12),
        (513, 94, 113),
        (94, 24),
    ),
    round(
        363,
        ("24dia", "24 mm 圆形"),
        720,
        (24.0, 24),
        (442, 236, 42),
        (236, 24),
    ),
    round(
        273,
        ("58dia", "58 mm 圆形"),
        720,
        (58.3, 58),
        (51, 618, 51),
        (618, 35),
    ),
];

/// Complete confirmed DK media table for 1296-pin models (`QL-1100`, `QL-1110NWB`, `QL-1115NWB`).
/// Every entry satisfies `left_margin_pins + printable_pins + right_margin_pins == 1296`.
/// Includes the confirmed 62 mm pin-offset correction (`544 / 696 / 56`).
pub const MEDIA_1296: &[QlMedia] = &[
    // Continuous length tapes (8 widths; 103 mm not supported on QL-1115NWB)
    continuous(
        257,
        ("12", "12 mm"),
        1_296,
        (12.0, 12),
        (1_116, 106, 74),
        (18, false, false),
    ),
    continuous(
        258,
        ("29", "29 mm"),
        1_296,
        (29.0, 29),
        (940, 306, 50),
        (18, false, false),
    ),
    continuous(
        264,
        ("38", "38 mm"),
        1_296,
        (38.0, 38),
        (827, 413, 56),
        (18, false, false),
    ),
    continuous(
        262,
        ("50", "50 mm"),
        1_296,
        (50.0, 50),
        (686, 554, 56),
        (18, false, false),
    ),
    continuous(
        261,
        ("54", "54 mm"),
        1_296,
        (53.8, 54),
        (662, 590, 44),
        (23, false, false),
    ),
    continuous(
        259,
        ("62", "62 mm"),
        1_296,
        (62.0, 62),
        (544, 696, 56),
        (18, false, false),
    ),
    continuous(
        260,
        ("102", "102 mm"),
        1_296,
        (101.6, 102),
        (76, 1_164, 56),
        (18, false, false),
    ),
    continuous(
        265,
        ("103", "103 mm"),
        1_296,
        (103.6, 104),
        (58, 1_200, 38),
        (12, false, true),
    ),
    // Die-cut labels (17 sizes; 103×164 mm not supported on QL-1115NWB)
    rect(
        269,
        ("17x54", "17×54 mm"),
        1_296,
        (17.0, 53.9, 17, 54),
        (1_087, 165, 44),
        (566, 18, 35, false, false),
    ),
    rect(
        270,
        ("17x87", "17×87 mm"),
        1_296,
        (17.0, 86.9, 17, 87),
        (1_087, 165, 44),
        (956, 18, 35, false, false),
    ),
    rect(
        370,
        ("23x23", "23×23 mm"),
        1_296,
        (23.0, 23.0, 23, 23),
        (975, 236, 85),
        (202, 18, 35, false, false),
    ),
    rect(
        358,
        ("29x42", "29×42 mm"),
        1_296,
        (29.0, 41.9, 29, 42),
        (940, 306, 50),
        (425, 18, 35, false, false),
    ),
    rect(
        271,
        ("29x90", "29×90 mm"),
        1_296,
        (29.0, 89.8, 29, 90),
        (940, 306, 50),
        (991, 18, 35, false, false),
    ),
    rect(
        272,
        ("38x90", "38×90 mm"),
        1_296,
        (38.0, 89.8, 38, 90),
        (827, 413, 56),
        (991, 18, 35, false, false),
    ),
    rect(
        367,
        ("39x48", "39×48 mm"),
        1_296,
        (39.0, 47.8, 39, 48),
        (821, 425, 50),
        (495, 18, 35, false, false),
    ),
    rect(
        374,
        ("52x29", "52×29 mm"),
        1_296,
        (52.0, 28.9, 52, 29),
        (674, 578, 44),
        (271, 18, 35, false, false),
    ),
    rect(
        383,
        ("60x86", "60×86 mm"),
        1_296,
        (60.0, 86.8, 60, 87),
        (556, 672, 68),
        (954, 18, 35, false, false),
    ),
    rect(
        274,
        ("62x29", "62×29 mm"),
        1_296,
        (62.0, 28.9, 62, 29),
        (544, 696, 56),
        (271, 18, 35, false, false),
    ),
    rect(
        275,
        ("62x100", "62×100 mm"),
        1_296,
        (62.0, 99.8, 62, 100),
        (544, 696, 56),
        (1_109, 18, 35, false, false),
    ),
    rect(
        365,
        ("102x51", "102×51 mm"),
        1_296,
        (101.6, 50.5, 102, 51),
        (76, 1_164, 56),
        (526, 18, 36, false, false),
    ),
    rect(
        366,
        ("102x152", "102×152 mm"),
        1_296,
        (101.6, 152.8, 102, 152),
        (76, 1_164, 56),
        (1_660, 18, 72, false, false),
    ),
    rect(
        385,
        ("103x164", "103×164 mm"),
        1_296,
        (103.6, 164.3, 104, 164),
        (58, 1_200, 38),
        (1_822, 12, 59, false, true),
    ),
    round(
        362,
        ("12dia", "12 mm 圆形"),
        1_296,
        (12.0, 12),
        (1_046, 94, 156),
        (94, 24),
    ),
    round(
        363,
        ("24dia", "24 mm 圆形"),
        1_296,
        (24.0, 24),
        (975, 236, 85),
        (236, 24),
    ),
    round(
        273,
        ("58dia", "58 mm 圆形"),
        1_296,
        (58.3, 58),
        (584, 618, 94),
        (618, 35),
    ),
    // QL-1115NWB direct-thermal rolls (0x8A continuous / 0x8B die-cut; official software behavior)
    dt_continuous(
        465,
        ("dt90", "90 mm（热敏）"),
        (89.9, 90),
        (145, 1_026, 125),
    ),
    dt_continuous(
        466,
        ("dt102", "102 mm（热敏）"),
        (101.6, 102),
        (76, 1_164, 56),
    ),
    dt_rect(
        467,
        ("dt102x51", "102×51 mm（热敏）"),
        (101.6, 50.5, 102, 51),
        (76, 1_164, 56),
        (526, 36),
    ),
    dt_rect(
        468,
        ("dt102x152", "102×152 mm（热敏）"),
        (101.6, 152.8, 102, 152),
        (76, 1_164, 56),
        (1_660, 72),
    ),
];

fn head_table(head_pins: u32) -> &'static [QlMedia] {
    match head_pins {
        720 => MEDIA_720,
        1_296 => MEDIA_1296,
        _ => &[],
    }
}

/// Returns every confirmed DK medium supported by `model`.
pub fn supported_media(model: &QlModel) -> Vec<&'static QlMedia> {
    head_table(model.head_pins)
        .iter()
        .filter(|entry| entry.is_supported_by(model))
        .collect()
}

/// Looks up a supported DK medium for `model` by its canonical code (e.g. `"62"`, `"29x90"`,
/// `"103x164"`, `"58dia"`).
pub fn find_media(model: &QlModel, code: &str) -> Result<&'static QlMedia> {
    let key = code.trim();
    head_table(model.head_pins)
        .iter()
        .find(|entry| entry.is_supported_by(model) && entry.code.eq_ignore_ascii_case(key))
        .context("不支持该标签规格")
}

/// Looks up a supported continuous DK roll for `model` by nominal width (`12`..`103`) or wire
/// width code (`104` for 103 mm).
pub fn find_continuous(model: &QlModel, width_mm: u8) -> Result<&'static QlMedia> {
    let wire = if width_mm == 103 { 104 } else { width_mm };
    head_table(model.head_pins)
        .iter()
        .find(|entry| {
            entry.is_supported_by(model) && entry.is_continuous() && entry.wire_width_mm == wire
        })
        .context("不支持该连续卷宽度")
}

/// Matches the raw media fields from a 32-byte QL status block against `model`'s confirmed DK
/// media table.
pub fn find_by_status(
    model: &QlModel,
    raw_media_type: u8,
    width_code: u8,
    length_code: u8,
) -> Option<&'static QlMedia> {
    let kind = QlMediaKind::from_status_code(raw_media_type)?;
    let is_dt = matches!(raw_media_type, 0x8A | 0x8B);
    head_table(model.head_pins).iter().find(|entry| {
        entry.is_supported_by(model)
            && entry.is_dt == is_dt
            && entry.kind == kind
            && entry.wire_width_mm == width_code
            && entry.wire_length_for(model) == length_code
    })
}
