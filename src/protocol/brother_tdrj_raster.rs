//! Shared bounded PNG decoding, TIFF PackBits compression, raster line emission, and job plan /
//! option validation for Brother TD / RJ encoders.
use super::{
    media::{
        MEDIA_COMMAND_LEN, MEDIA_COMMAND_PREFIX, MediaInfoInput, MediaSensorMode,
        build_media_block, build_media_block_from_standard_paper, encode_media_command,
        parse_media_block, parse_media_command,
    },
    models::{AutoStatusModeSupport, TdRjModel},
    papers,
};
use crate::protocol::page_record::{
    EffectivePagePreview, EffectivePixelBuffer, EffectivePixelSummary, EncodedPageRecord,
};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, Limits};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_JOB_PAGES: usize = 1000;
pub const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_ENCODED_BYTES: usize = 64 * 1024 * 1024;

/// Raster line compression mode selected by `M {00|02}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionMode {
    /// Uncompressed (`4D 00`).
    Uncompressed,
    /// TIFF PackBits (`4D 02`, all-zero lines use `Z` = `5A`).
    #[default]
    TiffPackBits,
}

impl CompressionMode {
    pub const fn to_byte(self) -> u8 {
        match self {
            Self::Uncompressed => 0x00,
            Self::TiffPackBits => 0x02,
        }
    }
}

/// Explicit `ESC i !` (`1B 69 21 {n1}`) automatic status notification mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoStatusMode {
    /// `0x00`: printer sends automatic status notifications during printing.
    Notify,
    /// `0x01`: printer suppresses automatic status notifications during printing.
    DoNotNotify,
}

impl AutoStatusMode {
    pub const fn to_byte(self) -> u8 {
        match self {
            Self::Notify => 0x00,
            Self::DoNotNotify => 0x01,
        }
    }
}

/// Print options shared across the three TD / RJ encoder modules.
///
/// Any option unsupported by the target model is explicitly rejected during planning and encoding.
#[derive(Debug, Clone, PartialEq)]
pub struct TdRjPrintOptions {
    pub media: MediaInfoInput,
    pub compression: CompressionMode,
    /// Explicit override for `ESC i !`. When `None`, models supporting `ESC i !` emit `0x00`
    /// (Notify) so bidirectional completion tracking works regardless of factory default, while
    /// models without `ESC i !` omit the command.
    pub auto_status: Option<AutoStatusMode>,
    pub copies: u16,
    /// Continuous-paper leading/trailing margin in dots (`ESC i d`). Must be `0` for die-cut or
    /// black-mark labels.
    pub margin_dots: u16,
    /// Auto-cut (`ESC i M` bit 6; `td-g-modern` models with cutter/linerless only).
    pub auto_cut: bool,
    /// Cut every N labels (`ESC i A`; `1..=255`, requires `auto_cut == true`).
    pub cut_every: u8,
    /// Cut at end of job (`ESC i K` bit 3; defaults to `true`, requires cutter capability when
    /// set to `false`).
    pub cut_at_end: bool,
    /// Peeler function (`ESC i M` bit 4; models with peeler support only; mutually exclusive with
    /// `auto_cut`).
    pub peeler: bool,
    /// Hardware 180-degree rotation (`ESC i M` bit 3; `td-g-2000` and `rj-g` only).
    pub rotate_180: bool,
    /// Print quality priority (`ESC i z` `n1` bit `0x40`; `td-g-2000` only).
    pub quality_priority: bool,
    /// Waiting time after each page in tenths of a second (`ESC i w`, `0..=255` -> `0.0..=25.5 s`).
    pub wait_tenths_sec: u8,
    /// Software horizontal mirror flip across the feed axis.
    pub mirror: bool,
}

impl TdRjPrintOptions {
    /// Creates default options for a given `media` input (TIFF PackBits compression, 1 copy,
    /// default margins/cuts/peeler off).
    pub fn with_media(media: MediaInfoInput) -> Self {
        Self {
            media,
            compression: CompressionMode::TiffPackBits,
            auto_status: None,
            copies: 1,
            margin_dots: 0,
            auto_cut: false,
            cut_every: 1,
            cut_at_end: true,
            peeler: false,
            rotate_180: false,
            quality_priority: false,
            wait_tenths_sec: 0,
            mirror: false,
        }
    }
}

/// Validated media geometry and optional 132-byte `ESC i U w 01` command ready for encoding.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedMedia {
    pub sensor_mode: MediaSensorMode,
    pub width_mm: u8,
    pub length_mm: u16,
    /// Exact nominal label length in mm for fixed-length media (preserving fractional values).
    pub label_length_mm_exact: Option<f64>,
    pub printable_pins: u16,
    pub pin_offset_right: u16,
    pub die_cut_max_lines: Option<u32>,
    /// Physical label length in dots for fixed-length (die-cut / black-mark) media, used to check
    /// hardware peeler / auto-cutter minimum label lengths.
    pub physical_length_dots: Option<u32>,
    /// Wire label pitch in dots (label length + gap for die-cut media).
    pub label_pitch_dots: Option<u32>,
    pub media_command: Option<[u8; MEDIA_COMMAND_LEN]>,
}

/// Validated plan computed from `(width, height, source_png_bytes)` metadata without decoding PNGs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedJob {
    pub page_count: usize,
    pub raster_lines_per_page: Vec<u32>,
    /// Exact encoded byte count for `Uncompressed`; strict worst-case upper bound for
    /// `TiffPackBits`.
    pub max_encoded_bytes: usize,
    pub emits_media_command: bool,
    pub emits_mode_restore_trailer: bool,
    pub notifications_enabled: bool,
    pub cut_after: Vec<bool>,
}

/// Encoded physical pages plus optional job-end mode-restore trailer (`ESC i a FF`).
#[derive(Debug, Clone, PartialEq)]
pub struct EncodedJob {
    /// Each entry ends in `0x0C` (non-last) or `0x1A` (last) and requires one completion check.
    pub pages: Vec<Vec<u8>>,
    /// Empty for `td-g-2000`; `1B 69 61 FF` for `td-g-modern` and `rj-g`, sent after the final
    /// page completes.
    pub job_trailer: Vec<u8>,
    pub encoded_bytes: usize,
    pub media_width_mm: u8,
    pub media_length_mm: u16,
    pub sensor_mode: MediaSensorMode,
    pub notifications_enabled: bool,
    pub cut_after: Vec<bool>,
    /// Authoritative per-page output records emitted in the same pass as wire bytes.
    pub page_records: Vec<EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<EffectivePagePreview>,
}

impl EncodedJob {
    /// Concatenates all pages and `job_trailer` into a single contiguous wire buffer.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_bytes);
        for page in &self.pages {
            out.extend_from_slice(page);
        }
        out.extend_from_slice(&self.job_trailer);
        out
    }
}

/// Resolves `options.media` against `model`, validating dimensions and sensor-mode support.
pub fn resolve_media(model: &TdRjModel, input: &MediaInfoInput) -> Result<ResolvedMedia> {
    match input {
        MediaInfoInput::StandardPaperId(paper_id) => {
            let paper = papers::find_paper(model, *paper_id)
                .ok_or_else(|| anyhow::anyhow!("机型不支持该标准纸张"))?;
            let block = build_media_block_from_standard_paper(model, paper)?;
            let cmd = encode_media_command(&block)?;
            Ok(ResolvedMedia {
                sensor_mode: block.sensor_mode,
                width_mm: block.width_mm,
                length_mm: block.length_mm,
                label_length_mm_exact: (paper.sensor_mode != MediaSensorMode::Continuous)
                    .then_some(f64::from(paper.length_01mm) / 10.0),
                printable_pins: paper.printable_pins,
                pin_offset_right: paper.pin_offset_right,
                die_cut_max_lines: (paper.printable_length_dots > 0)
                    .then_some(u32::from(paper.printable_length_dots)),
                physical_length_dots: (paper.paper_length_dots > 0)
                    .then_some(u32::from(paper.paper_length_dots)),
                label_pitch_dots: (block.label_pitch_dots > 0)
                    .then_some(u32::from(block.label_pitch_dots)),
                media_command: Some(cmd),
            })
        }
        MediaInfoInput::Custom(params) => {
            let block = build_media_block(model, params)?;
            let cmd = encode_media_command(&block)?;
            let pin_offset_right = model
                .head_pins
                .checked_sub(block.pin_offset_left + block.image_area_width_dots)
                .ok_or_else(|| anyhow::anyhow!("打印针偏移超出打印头范围"))?;
            let physical_len = (block.image_area_length_dots > 0).then_some(
                u32::from(block.image_area_length_dots)
                    + u32::from(block.top_margin_dots)
                    + u32::from(block.bottom_margin_dots),
            );
            Ok(ResolvedMedia {
                sensor_mode: block.sensor_mode,
                width_mm: block.width_mm,
                length_mm: block.length_mm,
                label_length_mm_exact: (params.sensor_mode != MediaSensorMode::Continuous)
                    .then_some(params.length_mm),
                printable_pins: block.image_area_width_dots,
                pin_offset_right,
                die_cut_max_lines: (block.image_area_length_dots > 0)
                    .then_some(u32::from(block.image_area_length_dots)),
                physical_length_dots: physical_len,
                label_pitch_dots: (block.label_pitch_dots > 0)
                    .then_some(u32::from(block.label_pitch_dots)),
                media_command: Some(cmd),
            })
        }
        MediaInfoInput::Raw127(raw) => {
            let block = parse_media_block(raw)?;
            validate_parsed_block_for_model(model, &block)?;
            let mut cmd = [0_u8; MEDIA_COMMAND_LEN];
            cmd[..MEDIA_COMMAND_PREFIX.len()].copy_from_slice(&MEDIA_COMMAND_PREFIX);
            cmd[MEDIA_COMMAND_PREFIX.len()..].copy_from_slice(raw);
            resolved_from_block(model, &block, Some(cmd))
        }
        MediaInfoInput::RawCommand132(raw_cmd) => {
            let block = parse_media_command(raw_cmd)?;
            validate_parsed_block_for_model(model, &block)?;
            resolved_from_block(model, &block, Some(*raw_cmd))
        }
        MediaInfoInput::OmitUnchanged {
            sensor_mode,
            width_mm,
            length_mm,
            printable_pins,
            pin_offset_right,
        } => {
            validate_sensor_mode(model, *sensor_mode)?;
            ensure!(
                *width_mm > 0 && f64::from(*width_mm) <= model.max_width_mm() + 0.5,
                "纸张宽度超出机型范围"
            );
            if *sensor_mode == MediaSensorMode::Continuous {
                ensure!(*length_mm == 0, "连续纸长度须为 0");
            } else {
                ensure!(*length_mm > 0, "标签长度须大于 0");
            }
            ensure!(*printable_pins > 0, "可打印宽度无效");
            ensure!(
                u32::from(*pin_offset_right) + u32::from(*printable_pins)
                    <= u32::from(model.head_pins),
                "打印区域超出打印头范围"
            );
            Ok(ResolvedMedia {
                sensor_mode: *sensor_mode,
                width_mm: *width_mm,
                length_mm: *length_mm,
                label_length_mm_exact: (*sensor_mode != MediaSensorMode::Continuous)
                    .then_some(f64::from(*length_mm)),
                printable_pins: *printable_pins,
                pin_offset_right: *pin_offset_right,
                die_cut_max_lines: None,
                physical_length_dots: None,
                label_pitch_dots: None,
                media_command: None,
            })
        }
    }
}

fn validate_sensor_mode(model: &TdRjModel, mode: MediaSensorMode) -> Result<()> {
    match mode {
        MediaSensorMode::Continuous => {
            ensure!(model.capabilities.supports_continuous, "机型不支持连续纸")
        }
        MediaSensorMode::DieCut => {
            ensure!(model.capabilities.supports_die_cut, "机型不支持模切标签")
        }
        MediaSensorMode::BlackMark => {
            ensure!(model.capabilities.supports_black_mark, "机型不支持黑标纸")
        }
    }
    Ok(())
}

fn validate_parsed_block_for_model(
    model: &TdRjModel,
    block: &super::media::MediaInfoBlock,
) -> Result<()> {
    validate_sensor_mode(model, block.sensor_mode)?;
    ensure!(
        f64::from(block.width_mm) <= model.max_width_mm() + 0.5,
        "纸张宽度超出机型范围"
    );
    ensure!(
        u32::from(block.pin_offset_left) + u32::from(block.image_area_width_dots)
            <= u32::from(model.head_pins),
        "纸张参数超出打印头范围"
    );
    Ok(())
}

fn resolved_from_block(
    model: &TdRjModel,
    block: &super::media::MediaInfoBlock,
    cmd: Option<[u8; MEDIA_COMMAND_LEN]>,
) -> Result<ResolvedMedia> {
    let pin_offset_right = model
        .head_pins
        .checked_sub(block.pin_offset_left + block.image_area_width_dots)
        .ok_or_else(|| anyhow::anyhow!("打印针偏移超出打印头范围"))?;
    let physical_len = (block.image_area_length_dots > 0).then_some(
        u32::from(block.image_area_length_dots)
            + u32::from(block.top_margin_dots)
            + u32::from(block.bottom_margin_dots),
    );
    Ok(ResolvedMedia {
        sensor_mode: block.sensor_mode,
        width_mm: block.width_mm,
        length_mm: block.length_mm,
        label_length_mm_exact: (block.sensor_mode != MediaSensorMode::Continuous)
            .then_some(f64::from(block.length_mm)),
        printable_pins: block.image_area_width_dots,
        pin_offset_right,
        die_cut_max_lines: (block.image_area_length_dots > 0)
            .then_some(u32::from(block.image_area_length_dots)),
        physical_length_dots: physical_len,
        label_pitch_dots: (block.label_pitch_dots > 0).then_some(u32::from(block.label_pitch_dots)),
        media_command: cmd,
    })
}

/// Validates model-independent and capability-gated print options, returning effective
/// `(resolved_auto_status, notifications_enabled, min_lines, max_lines)`.
pub(super) fn validate_options(
    model: &TdRjModel,
    options: &TdRjPrintOptions,
    resolved: &ResolvedMedia,
) -> Result<(Option<AutoStatusMode>, bool, u32, u32)> {
    ensure!(options.copies >= 1, "打印份数须大于 0");
    ensure!(
        options.copies <= model.limits.max_copies_spec,
        "打印份数超出机型上限"
    );
    if options.auto_cut {
        ensure!(model.capabilities.supports_auto_cut, "该机型不支持自动切刀");
    }
    if options.cut_every == 0 {
        anyhow::bail!("间隔切刀张数须大于 0");
    }
    if options.cut_every != 1 {
        ensure!(
            model.capabilities.supports_cut_every_n && options.auto_cut,
            "当前设置不支持间隔切刀"
        );
    }
    if !options.cut_at_end {
        ensure!(
            model.capabilities.supports_cut_at_end && options.auto_cut,
            "当前设置不支持结束后切断"
        );
    }
    if options.peeler {
        ensure!(model.capabilities.supports_peeler, "该机型不支持剥离器");
        ensure!(!options.auto_cut, "自动切刀与剥离器不可同时启用");
    }
    if options.rotate_180 {
        ensure!(
            model.capabilities.supports_rotate_180,
            "该机型不支持硬件旋转"
        );
    }
    if options.quality_priority {
        ensure!(
            model.capabilities.supports_quality_priority,
            "该机型不支持品质优先"
        );
    }
    if options.wait_tenths_sec > 0 {
        ensure!(
            model.capabilities.supports_wait_time,
            "该机型不支持张间等待"
        );
    }
    if resolved.sensor_mode == MediaSensorMode::Continuous {
        ensure!(
            (model.limits.min_continuous_margin_dots..=model.limits.max_continuous_margin_dots)
                .contains(&options.margin_dots),
            "连续纸边距超出范围"
        );
    } else {
        ensure!(options.margin_dots == 0, "模切与黑标边距须为 0");
    }

    let (emitted_auto_status, notifications_enabled) = match model.capabilities.auto_status_cmd {
        AutoStatusModeSupport::Unsupported => {
            ensure!(options.auto_status.is_none(), "该机型不支持通知开关指令");
            (None, true)
        }
        AutoStatusModeSupport::Supported { .. } => {
            let mode = options.auto_status.unwrap_or(AutoStatusMode::Notify);
            (Some(mode), mode == AutoStatusMode::Notify)
        }
    };

    let mut min_lines = model.limits.min_raster_lines;
    let margin_total = u32::from(options.margin_dots).saturating_mul(2);
    if options.peeler
        && let Some(peeler_min) = model.limits.min_peeler_lines
    {
        if let Some(phys) = resolved.physical_length_dots {
            ensure!(phys >= peeler_min, "标签长度不满足剥离器要求");
        } else {
            min_lines = min_lines.max(peeler_min.saturating_sub(margin_total));
        }
    }
    if options.auto_cut
        && let Some(cutter_min) = model.limits.min_cutter_lines
    {
        if let Some(phys) = resolved.physical_length_dots {
            ensure!(phys >= cutter_min, "标签长度不满足切刀要求");
        } else {
            min_lines = min_lines.max(cutter_min.saturating_sub(margin_total));
        }
    }
    let max_lines = match resolved.die_cut_max_lines {
        Some(limit) => limit.min(model.limits.max_raster_lines),
        None => model.limits.max_raster_lines,
    };
    ensure!(min_lines <= max_lines, "标签长度不满足硬件要求");

    Ok((
        emitted_auto_status,
        notifications_enabled,
        min_lines,
        max_lines,
    ))
}

/// Computes planned full-cut markers for `page_count` physical output pages.
pub(crate) fn cut_plan(
    page_count: usize,
    auto_cut: bool,
    cut_every: u8,
    cut_at_end: bool,
) -> Vec<bool> {
    if !auto_cut {
        return vec![false; page_count];
    }
    let every = usize::from(cut_every.max(1));
    (0..page_count)
        .map(|idx| {
            let is_last = idx + 1 == page_count;
            if is_last {
                cut_at_end || (idx + 1) % every == 0
            } else {
                (idx + 1) % every == 0
            }
        })
        .collect()
}

/// Worst-case encoded byte length of one raster line (including `g 00 n` header).
pub(super) fn max_raster_line_bytes(line_bytes: usize, compression: CompressionMode) -> usize {
    match compression {
        CompressionMode::Uncompressed => 3 + line_bytes,
        // PackBits fallback splits into literal chunks of at most 128 bytes each.
        CompressionMode::TiffPackBits => 3 + line_bytes + line_bytes.div_ceil(128),
    }
}

/// TIFF PackBits encoder for one full print-head raster line.
///
/// If compressed output exceeds `line.len()`, emits literal chunks of at most 128 bytes each so
/// wide lines (such as 160-byte 300 dpi `TD-45xx` lines) never emit an invalid `0x9F` header.
pub fn compress_packbits(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len() + 2);
    let mut i = 0;
    while i < line.len() {
        let mut run = 1;
        while i + run < line.len() && run < 128 && line[i + run] == line[i] {
            run += 1;
        }
        if run >= 2 {
            out.push((1_i16 - run as i16) as i8 as u8);
            out.push(line[i]);
            i += run;
            continue;
        }
        let lit_start = i;
        while i < line.len() && (i - lit_start) < 128 {
            if i + 1 < line.len() && line[i] == line[i + 1] {
                break;
            }
            i += 1;
        }
        let lit_len = i - lit_start;
        out.push((lit_len - 1) as u8);
        out.extend_from_slice(&line[lit_start..i]);
    }
    if out.len() <= line.len() {
        return out;
    }
    let mut fallback = Vec::with_capacity(line.len() + line.len().div_ceil(128));
    for chunk in line.chunks(128) {
        fallback.push((chunk.len() - 1) as u8);
        fallback.extend_from_slice(chunk);
    }
    fallback
}

/// Decodes one bounded plain PNG and encodes all raster lines (`g 00 n` and optional `Z`),
/// capturing the exact effective pixels in the same pass.
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_png_raster(
    payload: &[u8],
    model: &TdRjModel,
    resolved: &ResolvedMedia,
    min_lines: u32,
    max_lines: u32,
    mirror: bool,
    rotate_180: bool,
    compression: CompressionMode,
) -> Result<(u32, Vec<u8>, EffectivePixelBuffer)> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_SOURCE_BYTES,
        "PNG 文件须在 20 MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)?;
    let expected_height = u32::from(resolved.printable_pins);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_lines);
    limits.max_image_height = Some(u32::from(model.head_pins));
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    ensure!((min_lines..=max_lines).contains(&width), "图像长度超出范围");
    ensure!(actual_height == expected_height, "图像高度不匹配");
    ensure!(
        decoder.total_bytes() <= 64 * 1024 * 1024,
        "图像解码后超过 64 MB"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;

    let line_bytes = usize::from(model.bytes_per_raster_line);
    let right_margin = u32::from(resolved.pin_offset_right);
    let mut out = Vec::with_capacity(
        (width as usize).saturating_mul(max_raster_line_bytes(line_bytes, compression)),
    );
    let mut row = vec![0_u8; line_bytes];
    let mut effective = EffectivePixelBuffer::new_mono(width, expected_height);

    match decoded {
        DynamicImage::ImageLuma8(gray) => {
            let raw = gray.as_raw();
            let stride = width as usize;
            for x in 0..width {
                row.fill(0);
                let src_x = if mirror { width - 1 - x } else { x } as usize;
                for y in 0..expected_height {
                    let v = raw[y as usize * stride + src_x];
                    if v < 255 {
                        effective.mark_raw_ink();
                        if v < 128 {
                            let pin = right_margin + y;
                            row[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                            effective.set_mono_black(x, y);
                        }
                    }
                }
                emit_raster_line(&mut out, &row, compression)?;
            }
        }
        other => {
            let image = other.into_rgba8();
            for x in 0..width {
                row.fill(0);
                let src_x = if mirror { width - 1 - x } else { x };
                for y in 0..expected_height {
                    let px = image.get_pixel(src_x, y).0;
                    effective.mark_rgba_raw_ink(px[0], px[1], px[2], px[3]);
                    let [r, g, b, alpha] = px.map(u32::from);
                    let lum = (299 * r + 587 * g + 114 * b + 500) / 1000;
                    if (lum * alpha + 255 * (255 - alpha) + 127) / 255 < 128 {
                        let pin = right_margin + y;
                        row[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                        effective.set_mono_black(x, y);
                    }
                }
                emit_raster_line(&mut out, &row, compression)?;
            }
        }
    }
    effective.apply_hardware_transform(false, rotate_180);
    Ok((width, out, effective))
}

fn emit_raster_line(out: &mut Vec<u8>, line: &[u8], compression: CompressionMode) -> Result<()> {
    match compression {
        CompressionMode::Uncompressed => {
            let len = u8::try_from(line.len()).context("打印行宽超出上限")?;
            out.extend_from_slice(&[0x67, 0x00, len]);
            out.extend_from_slice(line);
        }
        CompressionMode::TiffPackBits => {
            if line.iter().all(|&b| b == 0) {
                out.push(0x5A);
            } else {
                let packed = compress_packbits(line);
                let len = u8::try_from(packed.len()).context("压缩行宽超出上限")?;
                out.extend_from_slice(&[0x67, 0x00, len]);
                out.extend_from_slice(&packed);
            }
        }
    }
    Ok(())
}

/// One deduplicated TD/RJ source page with its encoded raster bytes and effective pixel summary.
pub(super) struct EncodedTdRjSource {
    pub raster_lines: u32,
    pub raster_bytes: Vec<u8>,
    pub summary: EffectivePixelSummary,
}

/// Deduplicated source templates, physical page order, and optional effective preview PNGs.
pub(super) type UniqueRasterSources = (
    Vec<EncodedTdRjSource>,
    Vec<usize>,
    Vec<EffectivePagePreview>,
);

/// Deduplicates source PNG slices (matching `brother_encoding.rs`) and encodes each unique PNG
/// once before expanding physical copies.
pub(super) fn decode_unique_sources(
    payloads: &[&[u8]],
    model: &TdRjModel,
    resolved: &ResolvedMedia,
    min_lines: u32,
    max_lines: u32,
    options: &TdRjPrintOptions,
    capture_previews: bool,
) -> Result<UniqueRasterSources> {
    let mut sources = HashMap::<(usize, usize), usize>::new();
    let mut source_bytes = 0_usize;
    let mut encoded_unique = Vec::new();
    let mut page_order = Vec::with_capacity(payloads.len());
    let mut source_previews = Vec::new();

    for (src_pos, payload) in payloads.iter().enumerate() {
        let key = (payload.as_ptr() as usize, payload.len());
        let idx = if let Some(&existing) = sources.get(&key) {
            existing
        } else {
            ensure!(
                !payload.is_empty() && payload.len() <= MAX_SOURCE_BYTES,
                "PNG 文件须在 20 MB 以内"
            );
            source_bytes = source_bytes
                .checked_add(payload.len())
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= MAX_SOURCE_BYTES, "图像总大小超过 20 MB");
            let (raster_lines, raster_bytes, effective) = encode_png_raster(
                payload,
                model,
                resolved,
                min_lines,
                max_lines,
                options.mirror,
                options.rotate_180,
                options.compression,
            )?;
            let summary = effective.summary();
            if capture_previews {
                source_previews.push(effective.into_preview(src_pos, false)?);
            }
            let idx = encoded_unique.len();
            encoded_unique.push(EncodedTdRjSource {
                raster_lines,
                raster_bytes,
                summary,
            });
            sources.insert(key, idx);
            idx
        };
        page_order.push(idx);
    }
    Ok((encoded_unique, page_order, source_previews))
}

/// Builds authoritative per-page output records for any TD/RJ job, using wire `label_pitch_dots`
/// for die-cut `feed_length_mm` while keeping `label_length_mm` at nominal label length.
pub(super) fn build_tdrj_page_records(
    model: &TdRjModel,
    resolved: &ResolvedMedia,
    options: &TdRjPrintOptions,
    unique: &[EncodedTdRjSource],
    page_order: &[usize],
    cut_after: &[bool],
) -> Vec<EncodedPageRecord> {
    let dpi = f64::from(model.resolution_dpi);
    let mut records = Vec::with_capacity(cut_after.len());
    let mut physical_index = 0_usize;
    for _ in 0..options.copies {
        for (src_pos, &src_idx) in page_order.iter().enumerate() {
            let src = &unique[src_idx];
            let (label_length_mm, feed_length_mm) = match resolved.sensor_mode {
                MediaSensorMode::Continuous => {
                    let len = (f64::from(src.raster_lines) + 2.0 * f64::from(options.margin_dots))
                        * 25.4
                        / dpi;
                    (len, len)
                }
                MediaSensorMode::DieCut => {
                    let label = resolved
                        .label_length_mm_exact
                        .unwrap_or_else(|| f64::from(resolved.length_mm));
                    let feed = resolved
                        .label_pitch_dots
                        .map(|p| f64::from(p) * 25.4 / dpi)
                        .unwrap_or(label);
                    (label, feed)
                }
                MediaSensorMode::BlackMark => {
                    let label = resolved
                        .label_length_mm_exact
                        .unwrap_or_else(|| f64::from(resolved.length_mm));
                    (label, label)
                }
            };
            records.push(EncodedPageRecord {
                source_page_index: src_pos,
                pixel_digest: src.summary.pixel_digest.clone(),
                pixel_format: src.summary.pixel_format,
                width_dots: src.summary.width_dots,
                height_dots: src.summary.height_dots,
                raw_has_ink: src.summary.raw_has_ink,
                effective_has_ink: src.summary.effective_has_ink,
                pre_print_cut_before: false,
                leading_pad_dots: 0,
                cut_after: cut_after[physical_index],
                half_cut_after: Some(false),
                label_length_mm,
                feed_length_mm,
            });
            physical_index += 1;
        }
    }
    records
}

/// Appends `ESC i z {n1..n10}` (13 bytes); clears length-valid bit (`0x08`) when length > 255 mm.
pub(super) fn push_esc_i_z(
    out: &mut Vec<u8>,
    n1: u8,
    resolved: &ResolvedMedia,
    raster_lines: u32,
    page_index: usize,
) {
    let wire_n1 = if resolved.length_mm > u16::from(u8::MAX) {
        n1 & !0x08
    } else {
        n1
    };
    out.extend_from_slice(&[
        0x1B,
        0x69,
        0x7A,
        wire_n1,
        resolved.sensor_mode.esc_i_z_media_type(),
        resolved.width_mm,
        resolved.length_mm as u8,
    ]);
    out.extend_from_slice(&raster_lines.to_le_bytes());
    out.push(if page_index == 0 { 0x00 } else { 0x01 });
    out.push(0x00);
}
