//! Per-job print options, PackBits line compression, and `ESC i z` builder for Brother QL (`ql-g`).
use super::super::{
    media::QlMedia,
    models::{QlFeedLimits, QlModel},
};
use super::MAX_JOB_PAGES;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// Feed-direction resolution mode for Brother QL (`ql-g`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlResolution {
    /// 300 dpi wide × 300 dpi along feed direction (supported by all `ql-g` models).
    #[default]
    Standard,
    /// 300 dpi wide × 600 dpi along feed direction (`ESC i K` bit 6; QL-600/8xx monochrome only,
    /// conservatively closed on QL-11xx).
    HighResolution,
}

/// Raster line compression mode (`M 00` vs `M 02`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlCompression {
    /// Uncompressed full-width raster lines (never emits `Z`).
    #[default]
    None,
    /// TIFF PackBits compression (`M 02`) with single-byte `Z` (`0x5A`) for monochrome blank lines.
    /// Supported on QL-810W / QL-820NWB / QL-1100 / QL-1110NWB / QL-1115NWB; rejected on QL-600
    /// and QL-800.
    Tiff,
}

/// Per-job print options for Brother QL (`ql-g`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QlPrintOptions {
    pub resolution: QlResolution,
    /// `ESC i M` bit 6 (`0x40`).
    pub auto_cut: bool,
    /// `ESC i A` page interval (`1..=99` when `auto_cut` is enabled).
    pub cut_every: u8,
    /// `ESC i K` bit 3 (`0x08`, default `true`: cut at end of job).
    pub cut_at_end: bool,
    /// `ESC i K` bit 0 (`0x01`) + `w 01/02` black/red printing (QL-8xx + 62 mm DK-2251 only).
    pub two_color: bool,
    /// Two-color separation algorithm (`threshold` default or `dither` Floyd-Steinberg).
    #[serde(default)]
    pub bicolor_mode: crate::imaging::BicolorSeparationMode,
    /// `ESC i z` valid flag `0x40` (monochrome only; invalid in two-color mode).
    pub quality_priority: bool,
    /// Software horizontal mirror (reverses feed-direction columns; never sets `ESC i M` bit 7).
    pub mirror: bool,
    pub compression: QlCompression,
    /// Feed margin on each end of a continuous roll in dots. `None` uses the documented minimum
    /// (`35` at 300 dpi, `70` at 600 dpi) for continuous rolls and `0` for die-cut labels.
    /// Explicit non-zero values on die-cut labels are rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_dots: Option<u16>,
    /// Controls `ESC i !` (`0x00` = Notify, `0x01` = Do not notify) on models that support it
    /// (QL-8xx / QL-11xx). On QL-600 (`ESC i !` unsupported), `true` omits the command and
    /// `false` is rejected.
    pub auto_status_notify: bool,
    /// Appends `ESC i a FF` after `0x1A` at job end. Always forced on for models requiring it
    /// (QL-600 per v1.02 pp.6, 11).
    pub reset_mode_at_job_end: bool,
    /// Collated copies of the supplied page sequence.
    pub copies: u16,
}

impl Default for QlPrintOptions {
    fn default() -> Self {
        Self {
            resolution: QlResolution::Standard,
            auto_cut: true,
            cut_every: 1,
            cut_at_end: true,
            two_color: false,
            bicolor_mode: crate::imaging::BicolorSeparationMode::Threshold,
            quality_priority: false,
            mirror: false,
            compression: QlCompression::None,
            margin_dots: None,
            auto_status_notify: true,
            reset_mode_at_job_end: false,
            copies: 1,
        }
    }
}

impl QlPrintOptions {
    /// Resolves the feed-direction limits for `model` and `self.resolution`.
    pub fn feed(&self, model: &QlModel) -> Result<QlFeedLimits> {
        match self.resolution {
            QlResolution::Standard => Ok(model.standard_feed),
            QlResolution::HighResolution => model.high_res_feed.context("该机型不支持高分辨模式"),
        }
    }

    /// Resolves and validates the `ESC i d` margin dots for `model` and `media`.
    pub fn resolved_margin_dots(&self, model: &QlModel, media: &QlMedia) -> Result<u16> {
        let feed = self.feed(model)?;
        if media.is_die_cut() {
            let scale = if self.resolution == QlResolution::HighResolution {
                2_u16
            } else {
                1_u16
            };
            let required = if media.id == 362 {
                model.protocol.die_cut_12dia_margin_dots * scale
            } else if media.is_dt {
                media.length_offset_dots * scale
            } else {
                0
            };
            let margin = self.margin_dots.unwrap_or(required);
            crate::protocol::check_margin_dots(margin, required, required, feed.feed_dpi)?;
            return Ok(required);
        }
        let (min, max) = feed.margin_dots;
        let margin = self.margin_dots.unwrap_or(min);
        crate::protocol::check_margin_dots(margin, min, max, feed.feed_dpi)?;
        Ok(margin)
    }

    /// Validates all options against `model` capabilities and `media` constraints.
    pub fn validate(&self, model: &QlModel, media: &QlMedia) -> Result<()> {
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
                self.resolution == QlResolution::Standard,
                "黑红模式不支持高分辨率"
            );
            ensure!(!self.quality_priority, "黑红模式不支持品质优先");
        }
        if self.compression == QlCompression::Tiff {
            ensure!(model.protocol.supports_compression, "该机型不支持数据压缩");
        }
        if !self.auto_status_notify {
            ensure!(
                model.protocol.supports_auto_status_notify_cmd,
                "该机型不支持关闭通知"
            );
        }
        let cut_max = model.options.cut_every_max;
        if self.auto_cut {
            ensure!(
                (1..=cut_max).contains(&self.cut_every),
                "间隔切割须在 1 到 {cut_max} 张之间"
            );
        } else {
            ensure!(
                self.cut_every <= cut_max,
                "间隔切割须在 1 到 {cut_max} 张之间"
            );
        }
        let _ = self.resolved_margin_dots(model, media)?;
        Ok(())
    }

    /// Allowed printable raster-line counts `(min, max)` along the feed direction.
    pub fn raster_limits(&self, model: &QlModel, media: &QlMedia) -> Result<(u32, u32)> {
        self.validate(model, media)?;
        let scale = if self.resolution == QlResolution::HighResolution {
            2_u32
        } else {
            1_u32
        };
        if let Some(length_300) = media.printable_length_dots_300 {
            let exact = length_300.checked_mul(scale).context("打印数据超出上限")?;
            return Ok((exact, exact));
        }
        let feed = self.feed(model)?;
        let margin = u32::from(self.resolved_margin_dots(model, media)?);
        let max_lines = feed
            .length_dots
            .1
            .checked_sub(2 * margin)
            .context("设备边距超出上限")?;
        ensure!(max_lines >= feed.length_dots.0, "设备边距超出上限");
        Ok((feed.length_dots.0, max_lines))
    }

    /// `ESC i M` parameter byte (bit 6 = Auto cut; all other bits 0).
    pub const fn various_mode_byte(&self) -> u8 {
        if self.auto_cut { 0x40 } else { 0x00 }
    }

    /// `ESC i K` parameter byte (bit 0 = two-color, bit 3 = cut at end, bit 6 = high-res 600 dpi).
    pub const fn expanded_mode_byte(&self) -> u8 {
        let two_color = if self.two_color { 0x01 } else { 0x00 };
        let cut_at_end = if self.cut_at_end { 0x08 } else { 0x00 };
        let high_res = if matches!(self.resolution, QlResolution::HighResolution) {
            0x40
        } else {
            0x00
        };
        two_color | cut_at_end | high_res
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

    pub(super) const fn emits_job_end_reset(&self, model: &QlModel) -> bool {
        model.protocol.reset_mode_at_job_end || self.reset_mode_at_job_end
    }
}

/// Builds the 13-byte `ESC i z` Print Information command (`1B 69 7A n1..n10`).
pub fn build_print_info(
    model: &QlModel,
    media: &QlMedia,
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
        media.wire_media_type(),
        media.wire_width_mm,
        media.wire_length_for(model),
        lines[0],
        lines[1],
        lines[2],
        lines[3],
        u8::from(!is_first_page),
        0x00,
    ]
}

/// Worst-case PackBits encoded length for a raster line of `line_bytes` bytes when falling back to
/// literal chunks of at most 128 bytes.
pub const fn packbits_max_len(line_bytes: usize) -> usize {
    line_bytes + line_bytes.div_ceil(128)
}

/// Encodes one full-head raster line using TIFF PackBits as specified in the QL Raster Command
/// References (QL-600 v1.02 p.31, QL-800 v1.01 p.33, QL-1100 v1.00 p.34).
///
/// If the encoded stream exceeds `line.len()`, falls back to literal block(s) of at most 128 bytes
/// each (`91` bytes for 90-byte 720-pin lines; `129 + 35 = 164` bytes for 162-byte 1296-pin lines)
/// so no control byte above `0x7F` is ever misread as a repeat run.
pub fn packbits_encode(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len() + 2);
    let mut i = 0;
    while i < line.len() {
        let byte = line[i];
        let mut run = 1;
        while i + run < line.len() && run < 128 && line[i + run] == byte {
            run += 1;
        }
        if run >= 2 {
            let control = (257 - run) as u8; // -(run - 1) in two's complement
            out.push(control);
            out.push(byte);
            i += run;
        } else {
            let start = i;
            i += 1;
            while i < line.len() && i - start < 128 {
                if i + 1 < line.len() && line[i] == line[i + 1] {
                    break;
                }
                i += 1;
            }
            let lit_len = i - start;
            out.push((lit_len - 1) as u8);
            out.extend_from_slice(&line[start..i]);
        }
    }
    if out.len() > line.len() {
        out.clear();
        for chunk in line.chunks(128) {
            out.push((chunk.len() - 1) as u8);
            out.extend_from_slice(chunk);
        }
    }
    out
}
