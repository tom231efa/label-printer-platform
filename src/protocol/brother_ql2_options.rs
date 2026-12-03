//! Per-job print options, density encoding, `ESC i z`, and cancel helpers for Brother QL2 (`ql2-bson`).
use super::super::{
    media::Ql2Media,
    models::{QL2_INVALIDATE_BYTES, Ql2FeedLimits, Ql2Model},
};
use super::MAX_JOB_PAGES;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// `ESC i U h 00 <d>` parameter selecting the printer's stored default print density.
pub const DENSITY_PRINTER_DEFAULT: u8 = 0xFF;
/// Maximum UTF-8 byte length accepted by `ESC i DC1 S d 01`.
pub const CUSTOM_RECORD_MAX_BYTES: usize = 64;

/// Feed-direction resolution mode for Brother QL2 (`ql2-bson`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2Resolution {
    /// 300 dpi wide × 300 dpi along feed direction (supported by all 6 QL2 models).
    #[default]
    Standard,
    /// 300 dpi wide × 600 dpi along feed direction (`ESC i K` bit 6; monochrome only on
    /// `QL-2110`, `QL-2140NW`, and `QL-2150NWB`).
    HighResolution,
}

/// Raster line compression mode (`M 02` TIFF PackBits vs `M 06` Mode 9 delta-row).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2Compression {
    /// TIFF PackBits (`M 02`) with `g` frames and single-byte `Z` (`0x5A`) for monochrome blank
    /// lines. Supported across all 6 QL2 models and required for two-color printing.
    #[default]
    Tiff,
    /// Mode 9 delta-row (`M 06`) with `1B 5E 39` chunk framing (monochrome only; requires device
    /// status byte 15 bit 0 to be set).
    Mode9,
}

/// Per-job print options for Brother QL2 (`ql2-bson`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ql2PrintOptions {
    pub resolution: Ql2Resolution,
    /// `ESC i M` bit 6 (`0x40`). Must be `false` on models without an automatic cutter (`QL-2010`).
    pub auto_cut: bool,
    /// `ESC i A` page interval (`1..=99` when `auto_cut` is enabled).
    pub cut_every: u8,
    /// `ESC i K` bit 3 (`0x08`, default `true`: cut at end of job).
    pub cut_at_end: bool,
    /// `ESC i K` bit 0 (`0x01`) black/red two-color mode (`QL-2110/2140NW/2150NWB` + 62 mm only).
    pub two_color: bool,
    /// Separation mode when `two_color` is enabled (`Threshold` crisp edges vs `Dither`).
    #[serde(default)]
    pub bicolor_mode: crate::imaging::BicolorSeparationMode,
    /// `ESC i z` valid flag `0x40` (quality priority; monochrome only).
    pub quality_priority: bool,
    /// Software horizontal mirror (reverses feed-direction columns).
    pub mirror: bool,
    pub compression: Ql2Compression,
    /// Dynamic print density adjustment (`-5..=+5`), or `None` for the printer default (`0xFF`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<i8>,
    /// `ESC i p` stored-up print mode (`true` => `0x01`, `false` => `0x00`; default `true`).
    pub stored_up_print: bool,
    /// Optional custom record attached via `ESC i DC1 S d 01` (max 64 UTF-8 bytes; omitted when
    /// `None` or empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_record: Option<String>,
    /// Feed margin on each end of a continuous roll in dots. `None` uses the minimum margin
    /// (`35` at 300 dpi, `70` at 600 dpi) for continuous rolls and `0` for die-cut labels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_dots: Option<u16>,
    /// Controls `ESC i !` (`true` => `0x00` Notify, `false` => `0x01` Do not notify).
    pub auto_status_notify: bool,
    /// Collated copies of the supplied page sequence.
    pub copies: u16,
}

impl Default for Ql2PrintOptions {
    fn default() -> Self {
        Self {
            resolution: Ql2Resolution::Standard,
            auto_cut: true,
            cut_every: 1,
            cut_at_end: true,
            two_color: false,
            bicolor_mode: crate::imaging::BicolorSeparationMode::Threshold,
            quality_priority: false,
            mirror: false,
            compression: Ql2Compression::Tiff,
            density: None,
            stored_up_print: true,
            custom_record: None,
            margin_dots: None,
            auto_status_notify: true,
            copies: 1,
        }
    }
}

impl Ql2PrintOptions {
    /// Returns default options tailored to `model` (notably disabling `auto_cut` on `QL-2010`).
    pub fn default_for(model: &Ql2Model) -> Self {
        Self {
            auto_cut: model.cutter.auto_cut,
            cut_every: u8::from(model.cutter.auto_cut),
            cut_at_end: model.cutter.cut_at_end,
            ..Self::default()
        }
    }

    /// Resolves feed-direction limits for `model` and `self.resolution`.
    pub fn feed(&self, model: &Ql2Model) -> Result<Ql2FeedLimits> {
        match self.resolution {
            Ql2Resolution::Standard => Ok(model.standard_feed),
            Ql2Resolution::HighResolution => model.high_res_feed.context("该机型不支持高分辨模式"),
        }
    }

    /// Resolves and validates the `ESC i d` margin dots for `model` and `media`.
    pub fn resolved_margin_dots(&self, model: &Ql2Model, media: &Ql2Media) -> Result<u16> {
        let feed = self.feed(model)?;
        if media.is_die_cut() {
            let margin = self.margin_dots.unwrap_or(0);
            ensure!(margin == 0, "模切标签边距须为 0");
            return Ok(0);
        }
        let (base_min, max) = feed.margin_dots;
        let scale = u16::from(self.resolution == Ql2Resolution::HighResolution) + 1;
        let min = base_min.max(media.length_offset_dots.saturating_mul(scale));
        let margin = self.margin_dots.unwrap_or(min);
        crate::protocol::check_margin_dots(margin, min, max, feed.feed_dpi)?;
        Ok(margin)
    }

    /// Validates all options against `model` capabilities and `media` constraints.
    pub fn validate(&self, model: &Ql2Model, media: &Ql2Media) -> Result<()> {
        ensure!(media.is_supported_by(model), "该机型不支持此耗材规格");
        let max_copies = usize::from(model.max_copies).min(MAX_JOB_PAGES);
        ensure!(
            (1..=max_copies).contains(&usize::from(self.copies)),
            "份数须在 1 到 {max_copies} 之间"
        );
        let _ = self.feed(model)?;
        if self.two_color {
            ensure!(model.options.two_color_black_red, "该机型不支持黑红打印");
            ensure!(media.two_color_capable, "仅 62 mm 连续卷支持黑红打印");
            ensure!(
                self.resolution == Ql2Resolution::Standard,
                "黑红模式不支持高分辨率"
            );
            ensure!(!self.quality_priority, "黑红模式不支持品质优先");
            ensure!(
                self.compression == Ql2Compression::Tiff,
                "黑红模式不支持当前压缩模式"
            );
        }
        match self.compression {
            Ql2Compression::Tiff => ensure!(model.protocol.supports_tiff, "该机型不支持数据压缩"),
            Ql2Compression::Mode9 => {
                ensure!(model.protocol.supports_mode9, "该机型不支持当前压缩模式")
            }
        }
        if self.auto_cut {
            ensure!(model.cutter.auto_cut, "该机型不支持自动切刀");
            let cut_max = model.cutter.cut_every_max;
            ensure!(
                (1..=cut_max).contains(&self.cut_every),
                "间隔切割须在 1 到 {cut_max} 张之间"
            );
        } else {
            ensure!(self.cut_every <= 99, "间隔切割须在 1 到 99 张之间");
        }
        if self.cut_at_end {
            ensure!(model.cutter.cut_at_end, "该机型不支持结束后切断");
        }
        if let Some(level) = self.density {
            let (min_d, max_d) = model.options.density_range;
            ensure!(
                (min_d..=max_d).contains(&level),
                "打印浓度须在 {min_d} 到 {max_d} 之间"
            );
        }
        if let Some(record) = self.custom_record.as_deref() {
            let max_len = model.options.custom_record_max_bytes;
            ensure!(record.len() <= max_len, "自定义记录过长");
        }
        let _ = self.resolved_margin_dots(model, media)?;
        Ok(())
    }

    /// Allowed printable raster-line counts `(min, max)` along the feed direction.
    ///
    /// For die-cut labels this is exact (`printable_length_dots_300 * scale`); for continuous
    /// rolls it enforces `total_length_dots.0 <= raster_lines + 2 * margin_dots <= total_length_dots.1`.
    pub fn raster_limits(&self, model: &Ql2Model, media: &Ql2Media) -> Result<(u32, u32)> {
        self.validate(model, media)?;
        let scale = if self.resolution == Ql2Resolution::HighResolution {
            2_u32
        } else {
            1_u32
        };
        if let Some(length_300) = media.printable_length_dots_300 {
            let exact = length_300.checked_mul(scale).context("打印数据超出上限")?;
            return Ok((exact, exact));
        }
        let feed = self.feed(model)?;
        let two_margin = u32::from(self.resolved_margin_dots(model, media)?) * 2;
        let max_lines = feed
            .total_length_dots
            .1
            .checked_sub(two_margin)
            .context("设备边距超出上限")?;
        let min_lines = feed.total_length_dots.0.saturating_sub(two_margin).max(1);
        ensure!(max_lines >= min_lines, "设备边距超出上限");
        Ok((min_lines, max_lines))
    }

    /// `ESC i K` parameter byte (bit 0 = two-color, bit 3 = cut at end, bit 6 = high-res 600 dpi).
    pub const fn expanded_mode_byte(&self) -> u8 {
        let two_color = if self.two_color { 0x01 } else { 0x00 };
        let cut_at_end = if self.cut_at_end { 0x08 } else { 0x00 };
        let high_res = if matches!(self.resolution, Ql2Resolution::HighResolution) {
            0x40
        } else {
            0x00
        };
        two_color | cut_at_end | high_res
    }

    /// `ESC i M` parameter byte (bit 6 = Auto cut; all other bits 0).
    pub const fn various_mode_byte(&self) -> u8 {
        if self.auto_cut { 0x40 } else { 0x00 }
    }

    /// Encoded byte for `ESC i U h 00 <d>`.
    pub fn density_byte(&self) -> Result<u8> {
        encode_density_byte(self.density).context("打印浓度超出范围")
    }

    /// Planned full-cut boundaries for a `count`-page job.
    pub fn cut_plan(&self, count: usize) -> Vec<bool> {
        let mut plan = Vec::with_capacity(count);
        for page in 1..=count {
            if page == count {
                plan.push(self.cut_at_end);
            } else {
                let periodic = self.auto_cut
                    && self.cut_every > 0
                    && page.is_multiple_of(usize::from(self.cut_every));
                plan.push(periodic);
            }
        }
        plan
    }

    pub(super) fn custom_record_bytes(&self) -> Option<&[u8]> {
        self.custom_record
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::as_bytes)
    }
}

/// Encodes a dynamic density level (`-5..=+5`) into the wire byte for `ESC i U h 00 <d>`:
/// `None => 0xFF`, `Some(level) => (level as u8) ^ 0x80` (`-5 => 0x7B`, `0 => 0x80`, `+5 => 0x85`).
pub const fn encode_density_byte(density: Option<i8>) -> Option<u8> {
    match density {
        None => Some(DENSITY_PRINTER_DEFAULT),
        Some(level) if level >= -5 && level <= 5 => Some((level as u8) ^ 0x80),
        Some(_) => None,
    }
}

/// Builds the 13-byte `ESC i z` Print Information command (`1B 69 7A n1..n10`).
pub fn build_print_info(
    media: &Ql2Media,
    raster_lines: u32,
    is_first_page: bool,
    quality_priority: bool,
) -> [u8; 13] {
    let mut valid_flags: u8 = 0x80 | 0x04 | 0x02; // PI_RECOVER | PI_WIDTH | PI_KIND
    if media.is_die_cut() {
        valid_flags |= 0x08; // PI_LENGTH
    }
    if quality_priority {
        valid_flags |= 0x40; // PI_QUALITY
    }
    let lines = raster_lines.to_le_bytes();
    [
        0x1B,
        0x69,
        0x7A,
        valid_flags,
        media.kind.wire_code(),
        media.wire_width_mm,
        media.wire_length_mm,
        lines[0],
        lines[1],
        lines[2],
        lines[3],
        u8::from(!is_first_page),
        u8::from(media.energy_up),
    ]
}

/// Builds the QL2 job cancellation sequence: `661` zero invalidate bytes followed by `ESC i CAN`
/// (`1B 69 18`).
pub fn cancel_command() -> Vec<u8> {
    let mut out = vec![0x00_u8; QL2_INVALIDATE_BYTES + 3];
    out[QL2_INVALIDATE_BYTES..].copy_from_slice(&[0x1B, 0x69, 0x18]);
    out
}
