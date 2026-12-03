//! Raster job planner and encoder for the `pt-bt-cube` protocol family (`PT-P300BT`, `PT-P320BT`,
//! `PT-N25BT`).
//!
//! Copied and adapted from `brother_codec_d410.rs` and `brother_codec_d450.rs` per official
//! Brother app behavior:
//! - Job initialization: 100-byte invalidate (`0x00`) + `ESC @` (`1B 40`).
//! - All three models have manual cutters (`auto_cut = false`, `half_cut = false`), omit `ESC i A`,
//!   support `ESC i M` bit 7 (mirror) and optional bit 6 (cut mark), and support `ESC i K` bit 3
//!   (non-chain printing) only.
//! - Per-model wire variants:
//!   - `PT-P300BT` (128-pin / 16B/line): `ESC i a 01`, `ESC i z` (`n9` 0/1), `ESC i M`, `ESC i K`,
//!     `ESC i d`, `M 02` TIFF PackBits + `Z` default (`M 00` optional), uppercase `G`.
//!   - `PT-P320BT` (64-pin / 8B/line): `ESC i a 01`, `ESC i z` (`n9` 0/1/2), `ESC i M`, `ESC i K`,
//!     `ESC i L 00 01 01`, `ESC i C 01 FF FF FF`, `ESC i d`, `M 00` raw uncompressed only (no
//!     `ESC i !`, no `ESC i p`, no `Z`), uppercase `G` (`47 08 00 <8B>`).
//!   - `PT-N25BT` (64-pin / 8B/line, `series_code = 0x41`): `ESC i a 01`, `ESC i ! {00|01}`,
//!     `ESC i z` (`n9` 0/1/2), `ESC i M`, `ESC i K`, `ESC i p {01|00}`, `ESC i L 00 01 01`,
//!     `ESC i C 01 FF FF FF`, `ESC i d`, `M 00` raw uncompressed only (no `Z`), uppercase `G`.
use super::{
    encoding::{
        EncodedBrotherPage, EncodedJob, MAX_ENCODED_BYTES, MAX_JOB_PAGES, MAX_SOURCE_BYTES,
        PlannedJob, build_brother_page_records, encode_raster_lines_and_capture,
        encode_unique_templates,
    },
    options::PrintOptions,
    packbits::Compression,
};
use crate::models::{
    BrotherFamily, Series,
    brother::{N25BT, P300BT, P320BT},
};
use anyhow::{Context, Result, bail, ensure};
use image::{ImageDecoder, Limits};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CubeVariant {
    P300bt,
    P320bt,
    N25bt,
}

impl CubeVariant {
    fn from_series(series: &Series) -> Result<Self> {
        if std::ptr::eq(series, &P300BT) || series == &P300BT {
            Ok(Self::P300bt)
        } else if std::ptr::eq(series, &P320BT) || series == &P320BT {
            Ok(Self::P320bt)
        } else if std::ptr::eq(series, &N25BT) || series == &N25BT {
            Ok(Self::N25bt)
        } else {
            bail!("编码器与机型协议族不匹配")
        }
    }

    fn default_compression(self) -> Compression {
        match self {
            Self::P300bt => Compression::Tiff,
            Self::P320bt | Self::N25bt => Compression::None,
        }
    }

    fn supports_tiff(self) -> bool {
        matches!(self, Self::P300bt)
    }

    fn has_notify_and_buffered(self) -> bool {
        matches!(self, Self::N25bt)
    }

    fn has_color_info(self) -> bool {
        matches!(self, Self::P320bt | Self::N25bt)
    }

    fn page_header_bytes(self) -> usize {
        match self {
            // ESC i a (4) + z (13) + M (4) + K (4) + d (5) + M (2)
            Self::P300bt => 32,
            // + ESC i L (6) + ESC i C (7)
            Self::P320bt => 45,
            // + ESC i ! (4) + ESC i p (4)
            Self::N25bt => 53,
        }
    }

    fn page_pos_offset(self) -> usize {
        match self {
            Self::P300bt | Self::P320bt => 15,
            Self::N25bt => 19,
        }
    }
}

/// Transport-layer wire options for `pt-bt-cube` local-agent callers (Classic BT SPP / BLE GATT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireConfig {
    /// Override compression (`None` selects the official default: `M 02` on `PT-P300BT`, `M 00`
    /// on `PT-P320BT` and `PT-N25BT`). `Compression::Tiff` is rejected on `PT-P320BT` / `PT-N25BT`.
    pub compression: Option<Compression>,
    /// `true` emits `1B 69 21 00` (Notify) on `PT-N25BT`; `false` emits `01`. Ignored on models
    /// that do not support `ESC i !`.
    pub notify_status: bool,
    /// `false` emits `1B 69 70 01` (Buffered) on `PT-N25BT`; `true` emits `00`. Ignored on models
    /// that do not support `ESC i p`.
    pub concurrent_print: bool,
    /// `true` sets `ESC i M` bit 6 (`0x40`) to print a cut mark line on manual-cut Cube/Btag models.
    pub cut_mark: bool,
}

impl Default for WireConfig {
    fn default() -> Self {
        Self {
            compression: None,
            notify_status: true,
            concurrent_print: false,
            cut_mark: false,
        }
    }
}

fn resolve_compression(variant: CubeVariant, wire: WireConfig) -> Result<Compression> {
    let comp = wire
        .compression
        .unwrap_or_else(|| variant.default_compression());
    ensure!(
        comp != Compression::Tiff || variant.supports_tiff(),
        "该机型仅支持无压缩传输"
    );
    Ok(comp)
}

fn planned_page_len(variant: CubeVariant, series: &Series, width: u32) -> Result<usize> {
    let line_budget = if variant.supports_tiff() {
        // PackBits literal worst case: 3B `G lo hi` + `line_bytes + 1` payload.
        series.line_bytes + 4
    } else {
        // Exact uncompressed size: 3B `G lo hi` + `line_bytes`.
        series.line_bytes + 3
    };
    let raster = (width as usize)
        .checked_mul(line_budget)
        .context("打印数据超出上限")?;
    (variant.page_header_bytes() + 1)
        .checked_add(raster)
        .context("打印数据超出上限")
}

fn initialization_len(options: &PrintOptions, initialize: bool) -> usize {
    if initialize {
        options.series.invalidate_bytes + 2
    } else {
        0
    }
}

fn masked_various(options: &PrintOptions, wire: WireConfig) -> u8 {
    // Bit 7: mirror; bit 6: cut mark (manual-cut Cube/Btag models reuse bit 6 for cut mark).
    (u8::from(options.mirror) * 0x80) | (u8::from(wire.cut_mark) * 0x40)
}

fn masked_advanced(options: &PrintOptions) -> u8 {
    // Official Cube/Btag spec declares only bit 3 (no-chain / feed-and-end).
    options.advanced_mode() & 0x08
}

fn encode_page(
    payload: &[u8],
    tape_width_mm: u8,
    options: &PrintOptions,
    variant: CubeVariant,
    wire: WireConfig,
    compression: Compression,
) -> Result<EncodedBrotherPage> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_SOURCE_BYTES,
        "PNG 文件须在 20 MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)?;
    let series = options.series;
    let (height, right_margin) = options.area(tape_width_mm)?;
    let (minimum, maximum) = options.raster_limits()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(maximum);
    limits.max_image_height = Some(series.widest());
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    ensure!((minimum..=maximum).contains(&width), "图像长度超出范围");
    ensure!(actual_height == height, "图像高度不匹配");
    ensure!(
        decoder.total_bytes() <= 64 * 1024 * 1024,
        "图像解码后超过 64 MB"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;
    let line_bytes = series.line_bytes;
    let mut bytes = Vec::with_capacity(planned_page_len(variant, series, width)?);
    let (valid, media) = options.print_media();
    let length = options.print_length();
    bytes.extend_from_slice(&[0x1b, 0x69, 0x61, 0x01]);
    if variant.has_notify_and_buffered() {
        bytes.extend_from_slice(&[0x1b, 0x69, 0x21, u8::from(!wire.notify_status)]);
    }
    bytes.extend_from_slice(&[0x1b, 0x69, 0x7a, valid, media, tape_width_mm, length]);
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4d, masked_various(options, wire)]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4b, masked_advanced(options)]);
    if variant.has_notify_and_buffered() {
        bytes.extend_from_slice(&[0x1b, 0x69, 0x70, u8::from(!wire.concurrent_print)]);
    }
    if variant.has_color_info() {
        bytes.extend_from_slice(&[0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01]);
        bytes.extend_from_slice(&[0x1b, 0x69, 0x43, 0x01, 0xff, 0xff, 0xff]);
    }
    bytes.extend_from_slice(&[0x1b, 0x69, 0x64]);
    bytes.extend_from_slice(&options.margin_dots.to_le_bytes());
    bytes.extend_from_slice(&[0x4d, compression.wire_byte()]);
    debug_assert_eq!(bytes.len(), variant.page_header_bytes());
    let effective_pixels = encode_raster_lines_and_capture(
        &mut bytes,
        decoded,
        width,
        height,
        right_margin,
        line_bytes,
        0x47,
        compression,
        options.mirror,
    );
    bytes.push(0x1a);
    Ok(EncodedBrotherPage {
        data: bytes,
        width,
        effective_pixels,
    })
}

/// Validates limits and computes the byte budget (exact for raw `PT-P320BT` / `PT-N25BT`, upper
/// bound for PackBits `PT-P300BT`) and cut plan.
pub fn plan_job(
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<PlannedJob> {
    plan_job_inner(pages, order, tape_width_mm, options, true)
}

pub(crate) fn plan_job_inner(
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    options: &PrintOptions,
    initialize: bool,
) -> Result<PlannedJob> {
    ensure!(
        options.series.family == BrotherFamily::PtBtCube,
        "编码器与机型协议族不匹配"
    );
    let variant = CubeVariant::from_series(options.series)?;
    options.validate()?;
    let count = order
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
    let series = options.series;
    let (height, _) = options.area(tape_width_mm)?;
    let (minimum, maximum) = options.raster_limits()?;
    let mut seen = vec![false; pages.len()];
    let mut page_lengths = vec![0usize; pages.len()];
    let mut source_bytes = 0usize;
    let mut encoded_bytes = initialization_len(options, initialize);
    for &index in order {
        let &(width, actual_height, raw_len) = pages.get(index).context("张号无效")?;
        if !seen[index] {
            seen[index] = true;
            ensure!(
                raw_len > 0 && raw_len <= MAX_SOURCE_BYTES,
                "PNG 文件须在 20 MB 以内"
            );
            source_bytes = source_bytes
                .checked_add(raw_len)
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= MAX_SOURCE_BYTES, "图像总大小超过 20 MB");
            ensure!((minimum..=maximum).contains(&width), "图像长度超出范围");
            ensure!(actual_height == height, "图像高度不匹配");
            page_lengths[index] = planned_page_len(variant, series, width)?;
        }
        encoded_bytes = encoded_bytes
            .checked_add(
                page_lengths[index]
                    .checked_mul(usize::from(options.copies))
                    .context("打印数据超出上限")?,
            )
            .context("打印数据超出上限")?;
        ensure!(encoded_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
    }
    let (cut_after, half_cut_after) = options.cut_plan(count);
    Ok(PlannedJob {
        encoded_bytes,
        cut_after,
        half_cut_after,
    })
}

/// Encodes a job using the model's official wire defaults (`M 02` PackBits on `PT-P300BT`,
/// `M 00` raw on `PT-P320BT` and `PT-N25BT`).
pub fn encode_job(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedJob> {
    encode_job_with_config(payloads, tape_width_mm, options, WireConfig::default())
}

/// Encodes a job with explicit wire configuration (cut mark, notify/buffered on `PT-N25BT`, or
/// uncompressed override on `PT-P300BT`).
pub fn encode_job_with_config(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    wire: WireConfig,
) -> Result<EncodedJob> {
    encode_job_inner(payloads, tape_width_mm, options, true, wire, false)
}

pub(super) fn encode_job_inner(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    initialize: bool,
    wire: WireConfig,
    capture_previews: bool,
) -> Result<EncodedJob> {
    ensure!(
        options.series.family == BrotherFamily::PtBtCube,
        "编码器与机型协议族不匹配"
    );
    let variant = CubeVariant::from_series(options.series)?;
    let compression = resolve_compression(variant, wire)?;
    options.validate()?;
    let count = payloads
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
    let series = options.series;
    let mut encoded_bytes = initialization_len(options, initialize);
    let (templates, page_order, source_previews) = encode_unique_templates(
        payloads,
        options.copies,
        &mut encoded_bytes,
        capture_previews,
        |payload| encode_page(payload, tape_width_mm, options, variant, wire, compression),
    )?;
    let pos_offset = variant.page_pos_offset();
    let mut pages = Vec::with_capacity(count);
    for index in 0..count {
        let mut page = templates[page_order[index % page_order.len()]].data.clone();
        let seq_first = index == 0;
        let seq_last = index + 1 == count;
        page[pos_offset] = if seq_last && series.marks_last_page {
            2
        } else if seq_first {
            0
        } else {
            1
        };
        *page.last_mut().unwrap() = if seq_last { 0x1a } else { 0x0c };
        if seq_first && initialize {
            let mut initial = vec![0; series.invalidate_bytes];
            initial.extend_from_slice(&[0x1b, 0x40]);
            initial.append(&mut page);
            page = initial;
        }
        pages.push(page);
    }
    let (cut_after, half_cut_after) = options.cut_plan(count);
    let page_records = build_brother_page_records(
        &templates,
        &page_order,
        count,
        options,
        &cut_after,
        &half_cut_after,
    )?;
    Ok(EncodedJob {
        pages,
        encoded_bytes,
        cut_after,
        half_cut_after,
        page_records,
        source_previews,
    })
}
