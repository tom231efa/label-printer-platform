//! Raster job planner and encoder for the `pt-G-d410` protocol family (`PT-D410`, `PT-D460BT`,
//! `PT-D610BT`).
//!
//! Copied and adapted from `brother_codec_e3e5.rs` per official Brother app behavior (protocol
//! variant matching `pt-G-e3e5` with TIFF PackBits `M 02` compression by default):
//! - Job initialization: 200-byte invalidate (`0x00`) + `ESC @` (`1B 40`).
//! - Per-page 57-byte 11-step control block:
//!   1. `ESC i a 01`
//!   2. `ESC i ! {00|01}` (default `00` Notify for bidirectional USB/BT)
//!   3. `ESC i z ...` (`n2=09h` for 180×360 on `PT-D610BT`; `n9` = 0/1/2, single page = 2)
//!   4. `ESC i M {n1}` (auto-cut bit forced 0 on manual-cut `PT-D410` / `PT-D460BT`)
//!   5. `ESC i A {n1}` (`00h` on `PT-D410` / `PT-D460BT`; `1..=99` on `PT-D610BT`)
//!   6. `ESC i K {n1}` (half-cut bit 2 forced 0; bit 6 allowed on `PT-D610BT` only)
//!   7. `ESC i p {00|01}` (default `01` buffered printing)
//!   8. `ESC i L 00 01 01` (monochrome line control)
//!   9. `ESC i C 01 FF FF FF` (monochrome black CMY)
//!   10. `ESC i d {lo} {hi}`
//!   11. `M {02|00}` (defaults to `02` TIFF PackBits, matching official Brother software)
//! - Raster lines use uppercase `G` (`47h`) + 2-byte LE length, or single-byte `Z` (`5Ah`) for
//!   all-zero lines when TIFF PackBits is active.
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

/// Transport-layer wire options for `pt-G-d410` local-agent callers (USB / Bluetooth Classic SPP).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireConfig {
    pub compression: Compression,
    /// `true` emits `1B 69 21 00` (Notify, required for bidirectional USB/BT); `false` emits `01`.
    pub notify_status: bool,
    /// `false` emits `1B 69 70 01` (Buffered printing, recommended); `true` emits `00` (Concurrent).
    pub concurrent_print: bool,
}

impl Default for WireConfig {
    fn default() -> Self {
        Self {
            compression: Compression::Tiff,
            notify_status: true,
            concurrent_print: false,
        }
    }
}

const PAGE_HEADER_BYTES: usize = 57;
const PAGE_OVERHEAD_BYTES: usize = PAGE_HEADER_BYTES + 1;
const PAGE_POS_OFFSET: usize = 19;
const CUT_EVERY_OFFSET: usize = 28;
const ADVANCED_MODE_OFFSET: usize = 32;

/// Worst-case encoded byte length of one page under TIFF PackBits (`line_bytes + 1` literal bytes
/// plus 3-byte `G lo hi` header for `line_bytes <= 128`).
fn encoded_page_len_upper_bound(width: u32, line_bytes: usize) -> Result<usize> {
    let raster = (width as usize)
        .checked_mul(line_bytes + 4)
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

fn masked_various(options: &PrintOptions) -> u8 {
    let mask = if options.series.auto_cut { 0xC0 } else { 0x80 };
    options.various_mode() & mask
}

fn masked_advanced(options: &PrintOptions) -> u8 {
    let mut mask = 0x18u8; // bit 3 (no chain) | bit 4 (special tape no cut)
    if options.series.half_cut {
        mask |= 0x04;
    }
    if options.series.high_resolution.is_some() {
        mask |= 0x40;
    }
    options.advanced_mode() & mask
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
    let mut bytes = Vec::with_capacity(encoded_page_len_upper_bound(width, line_bytes)?);
    let (valid, media) = options.print_media();
    let length = options.print_length();
    let notify_byte = u8::from(!wire.notify_status);
    let concurrent_byte = u8::from(!wire.concurrent_print);
    let cut_every = if series.auto_cut {
        options.cut_every
    } else {
        0
    };
    bytes.extend_from_slice(&[0x1b, 0x69, 0x61, 0x01]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x21, notify_byte]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x7a, valid, media, tape_width_mm, length]);
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&[2, 0]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4d, masked_various(options)]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x41, cut_every]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4b, masked_advanced(options)]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x70, concurrent_byte]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4c, 0x00, 0x01, 0x01]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x43, 0x01, 0xff, 0xff, 0xff]);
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

/// Validates limits and computes the upper-bound encoded byte budget and exact cut plan.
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
        options.series.family == BrotherFamily::PtGD410,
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
    let split_at = options
        .cut_first_group
        .map(usize::from)
        .filter(|&first| first < count);
    let init_sequences = if split_at.is_some() { 2 } else { 1 };
    let mut seen = vec![false; pages.len()];
    let mut page_lengths = vec![0usize; pages.len()];
    let mut source_bytes = 0usize;
    let mut encoded_bytes = initialization_len(options, initialize)
        .checked_mul(init_sequences)
        .context("打印数据超出上限")?;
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
            page_lengths[index] = encoded_page_len_upper_bound(width, series.line_bytes)?;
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

/// Encodes a job using default wire settings (TIFF PackBits `M 02`, `ESC i ! 00`, `ESC i p 01`).
pub fn encode_job(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedJob> {
    encode_job_with_config(payloads, tape_width_mm, options, WireConfig::default())
}

/// Encodes a job with explicit compression (`M 02`/`M 00`), notification (`ESC i !`), and
/// concurrent/buffered mode (`ESC i p`).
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
        options.series.family == BrotherFamily::PtGD410,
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
    let split_at = options
        .cut_first_group
        .map(usize::from)
        .filter(|&first| first < count);
    let init_sequences = if split_at.is_some() { 2 } else { 1 };
    let mut encoded_bytes = initialization_len(options, initialize)
        .checked_mul(init_sequences)
        .context("打印数据超出上限")?;
    let (templates, page_order, source_previews) = encode_unique_templates(
        payloads,
        options.copies,
        &mut encoded_bytes,
        capture_previews,
        |payload| encode_page(payload, tape_width_mm, options, wire),
    )?;
    let lead_advanced_mode = masked_advanced(&PrintOptions {
        chain: false,
        ..*options
    });
    let mut pages = Vec::with_capacity(count);
    for index in 0..count {
        let mut page = templates[page_order[index % page_order.len()]].data.clone();
        let (seq_first, seq_last, in_leading_group) = match split_at {
            Some(first) if index < first => (index == 0, index + 1 == first, true),
            Some(first) => (index == first, index + 1 == count, false),
            None => (index == 0, index + 1 == count, false),
        };
        page[PAGE_POS_OFFSET] = if seq_last && series.marks_last_page {
            2
        } else if seq_first {
            0
        } else {
            1
        };
        if in_leading_group {
            let first = options.cut_first_group.expect("split_at implies some");
            debug_assert_eq!(&page[25..28], &[0x1b, 0x69, 0x41]);
            debug_assert_eq!(&page[29..32], &[0x1b, 0x69, 0x4b]);
            page[CUT_EVERY_OFFSET] = first;
            page[ADVANCED_MODE_OFFSET] = lead_advanced_mode;
        }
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
