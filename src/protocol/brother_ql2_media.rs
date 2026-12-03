//! Confirmed media catalog for Brother next-generation QL2 (`ql2-bson`) printers.
//!
//! Unlike legacy `ql-g` (which right-aligns narrow rolls near high pins), all 6 QL2 models use a
//! **left-aligned** print head (`left_margin_pins` is small, `right_margin_pins` is large) and
//! every physical single-pass roll satisfies:
//!
//! `left_margin_pins + printable_pins + right_margin_pins == head_pins` (`720` or `1280`).
//!
//! Multi-strip tiling presets (e.g. `x2` / `x3` / `x4` banner splits where printable width exceeds
//! `head_pins`) are editor-side tiling layouts rather than single-pass physical rolls and are
//! intentionally excluded from the hardware media catalog.
use super::{
    chip::{Ql2ChipColorStructure, Ql2ChipShape, Ql2LoadedChipMedia},
    models::Ql2Model,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// Media kind byte used in `ESC i z` (`n2`) and 32-byte status frames (byte 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2MediaKind {
    /// Continuous-length roll (`0x0A` in `ESC i z`; `0x0A` or `0x4A` in status byte 11).
    Continuous,
    /// Pre-cut die-cut or specialty roll (`0x0B` in `ESC i z`; `0x0B` or `0x4B` in status byte 11).
    DieCut,
}

impl Ql2MediaKind {
    /// Byte written to `ESC i z` (`n2`).
    pub const fn wire_code(self) -> u8 {
        match self {
            Self::Continuous => 0x0A,
            Self::DieCut => 0x0B,
        }
    }

    /// Parses status frame byte 11.
    pub const fn from_status_code(code: u8) -> Option<Self> {
        match code {
            0x0A | 0x4A => Some(Self::Continuous),
            0x0B | 0x4B => Some(Self::DieCut),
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

/// Physical outline or specialty category of a QL2 medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2MediaShape {
    Continuous,
    Rectangular,
    Round,
    PriceTag,
    Wristband,
    Glasses,
    SelfExpiring,
}

/// Confirmed physical geometry and wire parameters for one single-pass QL2 medium.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ql2Media {
    /// Official Paper ID.
    pub id: u16,
    /// Stable canonical lookup key (e.g. `"62"`, `"103.6"`, `"29x90"`, `"12dia"`).
    pub code: &'static str,
    /// Human-readable size label.
    pub name: &'static str,
    pub kind: Ql2MediaKind,
    pub shape: Ql2MediaShape,
    /// Target physical print-head pin count (`720` or `1280`).
    pub head_pins: u32,
    /// Physical roll/label width in millimetres.
    pub width_mm: f64,
    /// Physical die-cut label length in millimetres (`None` for continuous rolls).
    pub length_mm: Option<f64>,
    /// Width byte used in `ESC i z` (`n3`) and status byte 10 (`104` for `103.6 mm`, `102` for
    /// `101.6 mm`, `25` for `25.4 mm`).
    pub wire_width_mm: u8,
    /// Length byte used in `ESC i z` (`n4`) and status byte 17 (`0` for continuous).
    pub wire_length_mm: u8,
    /// Printable pins across the roll (image height at 300 dpi).
    pub printable_pins: u32,
    /// Fixed printable raster lines at 300 dpi for die-cut labels (`None` for continuous).
    pub printable_length_dots_300: Option<u32>,
    /// Unused pins on the left-margin side (small on left-aligned QL2 print heads).
    pub left_margin_pins: u32,
    /// Unused pins on the right-margin side (large on left-aligned QL2 print heads).
    pub right_margin_pins: u32,
    /// Physical width offset from edge to print area, in 300 dpi dots.
    pub width_offset_dots: u16,
    /// Physical length offset from edge to print area, in 300 dpi dots.
    pub length_offset_dots: u16,
    /// Whether this medium supports black/red two-color printing on two-color-capable models.
    pub two_color_capable: bool,
    /// Whether this medium requests higher thermal energy (`ESC i z` `n10 = 0x01`, e.g.
    /// self-expiring labels).
    pub energy_up: bool,
    pub(super) requires_54mm: bool,
    pub(super) requires_round: bool,
    pub(super) requires_special: bool,
}

impl Ql2Media {
    pub const fn is_continuous(&self) -> bool {
        matches!(self.kind, Ql2MediaKind::Continuous)
    }

    pub const fn is_die_cut(&self) -> bool {
        matches!(self.kind, Ql2MediaKind::DieCut)
    }

    /// Canonical user-facing display name for a Brother QL2 medium.
    /// Ordinary rectangular die-cut labels keep the `"模切标签 "` prefix; round and specialty
    /// shapes already state their type in `self.name`.
    pub fn display_name(&self) -> String {
        if self.kind == Ql2MediaKind::DieCut && self.shape != Ql2MediaShape::Rectangular {
            self.name.to_owned()
        } else {
            format!("{} {}", self.kind.label(), self.name)
        }
    }

    /// Whether this medium was constructed dynamically from a live media-chip record rather than
    /// the static single-pass catalog.
    pub const fn is_dynamic_chip(&self) -> bool {
        self.code.is_empty()
    }

    /// Whether this physical medium entry is supported by `model`.
    pub const fn is_supported_by(&self, model: &Ql2Model) -> bool {
        if self.head_pins != model.head_pins {
            return false;
        }
        if self.requires_54mm && !model.media_support.supports_54mm {
            return false;
        }
        if self.requires_round && !model.media_support.supports_round_labels {
            return false;
        }
        if self.requires_special && !model.media_support.supports_special_die_cut {
            return false;
        }
        true
    }

    /// Whether two dynamic-chip media descriptors share identical wire and raster geometry.
    pub const fn same_dynamic_geometry(&self, other: &Self) -> bool {
        self.kind as u8 == other.kind as u8
            && self.shape as u8 == other.shape as u8
            && self.wire_width_mm == other.wire_width_mm
            && self.wire_length_mm == other.wire_length_mm
            && self.printable_pins == other.printable_pins
            && match (
                self.printable_length_dots_300,
                other.printable_length_dots_300,
            ) {
                (Some(a), Some(b)) => a == b,
                (None, None) => true,
                _ => false,
            }
            && self.left_margin_pins == other.left_margin_pins
            && self.right_margin_pins == other.right_margin_pins
            && self.width_offset_dots == other.width_offset_dots
            && self.length_offset_dots == other.length_offset_dots
            && self.two_color_capable == other.two_color_capable
    }

    /// Constructs a validated single-pass [`Ql2Media`] directly from a decoded BSON media-chip
    /// summary using the official recommended-margin (`guarantee_*_dot`) geometry.
    pub fn from_chip(model: &Ql2Model, chip: &Ql2LoadedChipMedia) -> Result<Self> {
        from_chip(model, chip)
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn chip_dim_mm(cent_inch: u16, mm: u8) -> Result<f64> {
    if cent_inch > 0 {
        let inch_mm = f64::from(cent_inch) * 0.254;
        ensure!(
            (inch_mm - f64::from(mm)).abs() <= 2.5,
            "耗材芯片尺寸自相矛盾"
        );
        Ok(round2(inch_mm))
    } else {
        Ok(f64::from(mm))
    }
}

/// Constructs a validated single-pass [`Ql2Media`] directly from a decoded BSON media-chip
/// summary when a loaded roll is absent from the static catalog.
///
/// Uses the confirmed recommended-margin geometry (`header_guarantee_begin_dot`..
/// `header_guarantee_end_dot` and `feeder_guarantee_begin_dot`..`feeder_guarantee_end_dot`) so
/// pin placement, `ESC i z`, and `ESC i d` match official application behavior verbatim.
pub fn from_chip(model: &Ql2Model, chip: &Ql2LoadedChipMedia) -> Result<Ql2Media> {
    ensure!(
        u32::from(chip.head_dot_count) == model.head_pins,
        "芯片打印头规格不匹配"
    );
    ensure!(chip.width_mm > 0, "耗材芯片宽度无效");
    ensure!(
        !matches!(chip.color_structure, Ql2ChipColorStructure::Unknown(_)),
        "耗材芯片颜色数据无效"
    );
    ensure!(
        !matches!(chip.shape, Ql2ChipShape::Unknown(_)),
        "耗材芯片外形数据无效"
    );
    let width_mm = chip_dim_mm(chip.width_cent_inch, chip.width_mm)?;
    let (shape, requires_54mm, requires_round, requires_special) = match chip.kind {
        Ql2MediaKind::Continuous => {
            ensure!(
                chip.length_mm == 0 && chip.length_cent_inch == 0,
                "连续卷芯片长度数据冲突"
            );
            match chip.shape {
                Ql2ChipShape::Undefined | Ql2ChipShape::Standard => {
                    (Ql2MediaShape::Continuous, chip.width_mm == 54, false, false)
                }
                _ => bail!("连续卷芯片外形数据冲突"),
            }
        }
        Ql2MediaKind::DieCut => {
            ensure!(chip.length_mm > 0, "模切标签芯片缺少长度");
            match chip.shape {
                Ql2ChipShape::Undefined | Ql2ChipShape::Standard => {
                    (Ql2MediaShape::Rectangular, false, false, false)
                }
                Ql2ChipShape::Round => (Ql2MediaShape::Round, false, true, false),
                Ql2ChipShape::Glasses => (Ql2MediaShape::Glasses, false, false, false),
                Ql2ChipShape::Wristband => (Ql2MediaShape::Wristband, false, false, true),
                Ql2ChipShape::PriceTag => (Ql2MediaShape::PriceTag, false, false, true),
                Ql2ChipShape::SelfExpiring => (Ql2MediaShape::SelfExpiring, false, false, true),
                Ql2ChipShape::Unknown(_) => bail!("耗材芯片外形数据无效"),
            }
        }
    };

    let geom = chip.geometry_dots.context("耗材芯片缺少几何数据")?;
    let head_pins = i32::try_from(model.head_pins).context("耗材芯片几何超出范围")?;
    let (hp0, hpb, hgb, hge, hpe, hp1) = (
        i32::from(geom.header_paper_begin_dot),
        i32::from(geom.header_printable_begin_dot),
        i32::from(geom.header_guarantee_begin_dot),
        i32::from(geom.header_guarantee_end_dot),
        i32::from(geom.header_printable_end_dot),
        i32::from(geom.header_paper_end_dot),
    );
    ensure!(
        hp0 <= hpb && hpb <= hgb && hgb < hge && hge <= hpe && hpe <= hp1,
        "耗材芯片宽向坐标无效"
    );
    ensure!(hgb >= 0 && hge <= head_pins, "耗材芯片宽向超出打印头");
    let dpi = f64::from(model.head_dpi);
    let paper_width_mm = f64::from(hp1 - hp0) * 25.4 / dpi;
    ensure!(
        (paper_width_mm - width_mm).abs() <= (width_mm * 0.15).max(4.0),
        "耗材芯片宽向尺寸冲突"
    );
    let left_margin_pins = hgb as u32;
    let printable_pins = (hge - hgb) as u32;
    let right_margin_pins = (head_pins - hge) as u32;
    let width_offset_dots = u16::try_from(hgb - hp0).context("耗材芯片宽向偏移无效")?;

    let (fp0, fpb, fgb, fge, fpe, fp1) = (
        geom.feeder_paper_begin_dot,
        geom.feeder_printable_begin_dot,
        geom.feeder_guarantee_begin_dot,
        geom.feeder_guarantee_end_dot,
        geom.feeder_printable_end_dot,
        geom.feeder_paper_end_dot,
    );
    let (length_mm, printable_length_dots_300, length_offset_dots) = match chip.kind {
        Ql2MediaKind::DieCut => {
            let len_mm = chip_dim_mm(chip.length_cent_inch, chip.length_mm)?;
            ensure!(
                fp0 <= fpb && fpb <= fgb && fgb < fge && fge <= fpe && fpe <= fp1,
                "耗材芯片长向坐标无效"
            );
            let paper_len_mm = f64::from(fp1 - fp0) * 25.4 / dpi;
            ensure!(
                (paper_len_mm - len_mm).abs() <= (len_mm * 0.15).max(4.0),
                "耗材芯片长向尺寸冲突"
            );
            let feed_dots = u32::from(fge - fgb);
            let max_feed = model
                .standard_feed
                .total_length_dots
                .1
                .min(crate::imaging::MAX_EDGE);
            ensure!(feed_dots <= max_feed, "耗材芯片长度超出上限");
            (Some(len_mm), Some(feed_dots), fgb - fp0)
        }
        Ql2MediaKind::Continuous => {
            ensure!(fp0 <= fpb && fpb <= fgb, "耗材芯片长向坐标无效");
            if fge > 0 || fpe > 0 || fp1 > 0 {
                ensure!(
                    fgb <= fge && fge <= fpe && fpe <= fp1,
                    "耗材芯片长向坐标无效"
                );
            }
            let raw_margin = fgb - fp0;
            let margin = if raw_margin > 0 {
                raw_margin
            } else {
                model.standard_feed.margin_dots.0
            };
            ensure!(
                margin <= model.standard_feed.margin_dots.1,
                "耗材芯片边距超出上限"
            );
            (None, None, margin)
        }
    };

    let two_color_capable = chip.kind == Ql2MediaKind::Continuous
        && chip.width_mm == 62
        && chip.color_structure == Ql2ChipColorStructure::BiColor
        && model.options.two_color_black_red;
    let media = Ql2Media {
        id: chip.paper_size_id,
        code: "",
        name: "芯片耗材",
        kind: chip.kind,
        shape,
        head_pins: model.head_pins,
        width_mm,
        length_mm,
        wire_width_mm: chip.width_mm,
        wire_length_mm: chip.length_mm,
        printable_pins,
        printable_length_dots_300,
        left_margin_pins,
        right_margin_pins,
        width_offset_dots,
        length_offset_dots,
        two_color_capable,
        energy_up: false,
        requires_54mm,
        requires_round,
        requires_special,
    };
    ensure!(media.is_supported_by(model), "该机型不支持此芯片耗材");
    Ok(media)
}

/// Human-readable Chinese label for a status frame byte 11 media-type code.
pub const fn media_kind_name(code: u8) -> Option<&'static str> {
    match code {
        0x00 => Some("未装标签卷"),
        0x0A | 0x4A => Some("连续卷"),
        0x0B | 0x4B => Some("模切标签"),
        _ => None,
    }
}

pub use super::media_table::{MEDIA_720, MEDIA_1280};

fn head_table(head_pins: u32) -> &'static [Ql2Media] {
    match head_pins {
        720 => MEDIA_720,
        1_280 => MEDIA_1280,
        _ => &[],
    }
}

/// Returns every confirmed single-pass medium supported by `model`.
pub fn supported_media(model: &Ql2Model) -> Vec<&'static Ql2Media> {
    head_table(model.head_pins)
        .iter()
        .filter(|entry| entry.is_supported_by(model))
        .collect()
}

fn normalize_code(code: &str) -> &str {
    let key = code.trim();
    if key.eq_ignore_ascii_case("103") || key.eq_ignore_ascii_case("104") {
        "103.6"
    } else if key.eq_ignore_ascii_case("102x50") {
        "101.6x50"
    } else if key.eq_ignore_ascii_case("103x164") || key.eq_ignore_ascii_case("104x164") {
        "103.6x164"
    } else if key.eq_ignore_ascii_case("60x86") {
        "60x87"
    } else {
        key
    }
}

/// Looks up a supported medium for `model` by its canonical code (with common width aliases such
/// as `"103"` -> `"103.6"`, `"103x164"` -> `"103.6x164"`, `"60x86"` -> `"60x87"`).
pub fn find_media(model: &Ql2Model, code: &str) -> Result<&'static Ql2Media> {
    let key = normalize_code(code);
    head_table(model.head_pins)
        .iter()
        .find(|entry| entry.is_supported_by(model) && entry.code.eq_ignore_ascii_case(key))
        .context("不支持该标签规格")
}

/// Looks up a supported continuous roll for `model` by nominal width (`12`..`103`) or wire width
/// code (`104` for `103.6 mm`).
pub fn find_continuous(model: &Ql2Model, width_mm: u8) -> Result<&'static Ql2Media> {
    let wire = if width_mm == 103 { 104 } else { width_mm };
    head_table(model.head_pins)
        .iter()
        .find(|entry| {
            entry.is_supported_by(model) && entry.is_continuous() && entry.wire_width_mm == wire
        })
        .context("不支持该连续卷宽度")
}

/// Matches the raw media fields from a 32-byte QL2 status block against `model`'s catalog.
pub fn find_by_status(
    model: &Ql2Model,
    raw_media_type: u8,
    width_code: u8,
    length_code: u8,
) -> Option<&'static Ql2Media> {
    let kind = Ql2MediaKind::from_status_code(raw_media_type)?;
    head_table(model.head_pins).iter().find(|entry| {
        entry.is_supported_by(model)
            && entry.kind == kind
            && entry.wire_width_mm == width_code
            && entry.wire_length_mm == length_code
    })
}

/// Matches a medium by exact official Paper ID for `model`.
pub fn find_by_id(model: &Ql2Model, paper_id: u16) -> Option<&'static Ql2Media> {
    head_table(model.head_pins)
        .iter()
        .find(|entry| entry.is_supported_by(model) && entry.id == paper_id)
}
