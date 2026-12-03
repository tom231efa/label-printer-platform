//! Raster job planner and encoder for the `pt-G-p710bt` protocol family (`PT-P710BT`).
//!
//! Copied and adapted from `brother_encoding.rs` per *Raster Command Reference: PT-E550W /
//! PT-P750W / PT-P710BT* v1.02 (pp. 9–10, 26, 35–37):
//! - Job initialization: 100-byte invalidate (`0x00`) + `ESC @` (`1B 40`).
//! - Per-page control block begins with `ESC i a 01` + `ESC i ! {00|01}` (factory default `00`
//!   Notify, emitted explicitly for determinism).
//! - Omits `ESC i A` (`1B 69 41`), which PT-P710BT explicitly does not support (Ref p.26).
//! - Clears `ESC i K` bit 2 (half-cut unsupported on PT-P710BT, Ref p.37).
//! - Page position `n9` is `0` for the first page and `1` for subsequent pages (`marks_last_page=false`).
//! - Supports uncompressed (`M 00`) and TIFF PackBits (`M 02` + `Z`) raster encoding (`G` `47h`).
use super::{
    encoding::{
        EncodedBrotherPage, EncodedJob, MAX_ENCODED_BYTES, MAX_JOB_PAGES, MAX_SOURCE_BYTES,
        PlannedJob, build_brother_page_records, encode_raster_lines_and_capture,
        encode_unique_templates,
    },
    options::PrintOptions,
    packbits::Compression,
};
use crate::models::BrotherFamily;
use anyhow::{Context, Result, ensure};
use image::{ImageDecoder, Limits};

/// Transport-layer wire options for `pt-G-p710bt` local-agent callers (USB / Bluetooth Classic SPP).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireConfig {
    pub compression: Compression,
    /// `true` emits `1B 69 21 00` (Notify, default on PT-P710BT); `false` emits `01`.
    pub notify_status: bool,
}

impl Default for WireConfig {
    fn default() -> Self {
        Self {
            compression: Compression::None,
            notify_status: true,
        }
    }
}

const PAGE_HEADER_BYTES: usize = 36;
const PAGE_OVERHEAD_BYTES: usize = PAGE_HEADER_BYTES + 1;
const PAGE_POS_OFFSET: usize = 19;
const ADVANCED_DISALLOWED_MASK: u8 = 0x01 | 0x04 | 0x80;

fn encoded_page_len_uncompressed(width: u32, line_bytes: usize) -> Result<usize> {
    let raster = (width as usize)
        .checked_mul(line_bytes + 3)
        .context("打印数据超出上限")?;
    PAGE_OVERHEAD_BYTES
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

fn masked_advanced(options: &PrintOptions) -> u8 {
    options.advanced_mode() & !ADVANCED_DISALLOWED_MASK
}

fn encode_page(
    payload: &[u8],
    tape_width_mm: u8,
    options: &PrintOptions,
    wire: WireConfig,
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
    let mut bytes = Vec::with_capacity(encoded_page_len_uncompressed(width, line_bytes)?);
    let (valid, media) = options.print_media();
    let length = options.print_length();
    let notify_byte = u8::from(!wire.notify_status);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x61, 0x01]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x21, notify_byte]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x7a, valid, media, tape_width_mm, length]);
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4d, options.various_mode()]);
    // ESC i A is intentionally omitted (unsupported on PT-P710BT, Ref p.26).
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4b, masked_advanced(options)]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x64]);
    bytes.extend_from_slice(&options.margin_dots.to_le_bytes());
    bytes.extend_from_slice(&[0x4d, wire.compression.wire_byte()]);
    let effective_pixels = encode_raster_lines_and_capture(
        &mut bytes,
        decoded,
        width,
        height,
        right_margin,
        line_bytes,
        0x47,
        wire.compression,
        options.mirror,
    );
    bytes.push(0x1a);
    Ok(EncodedBrotherPage {
        data: bytes,
        width,
        effective_pixels,
    })
}

/// Validates limits and computes the exact uncompressed encoded byte count and cut plan.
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
        options.series.family == BrotherFamily::PtGP710bt,
        "编码器与机型协议族不匹配"
    );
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
            page_lengths[index] = encoded_page_len_uncompressed(width, series.line_bytes)?;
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

/// Encodes a job using default wire settings (uncompressed `M 00`, bidirectional `ESC i ! 00`).
pub fn encode_job(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedJob> {
    encode_job_with_config(payloads, tape_width_mm, options, WireConfig::default())
}

/// Encodes a job with explicit compression (`M 00`/`M 02`) and status notification (`ESC i !`).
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
        options.series.family == BrotherFamily::PtGP710bt,
        "编码器与机型协议族不匹配"
    );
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
        |payload| encode_page(payload, tape_width_mm, options, wire),
    )?;
    let mut pages = Vec::with_capacity(count);
    for index in 0..count {
        let mut page = templates[page_order[index % page_order.len()]].data.clone();
        let seq_first = index == 0;
        let seq_last = index + 1 == count;
        page[PAGE_POS_OFFSET] = if seq_first { 0 } else { 1 };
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
