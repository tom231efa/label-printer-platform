//! Bounded PNG-to-raster encoding and physical page sequencing for the series named by the options.
use super::options::PrintOptions;
use super::packbits::{Compression, write_raster_line};
use crate::protocol::page_record::{
    EffectivePagePreview, EffectivePixelBuffer, EffectivePixelSummary, EncodedPageRecord,
};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, Limits};
use std::collections::HashMap;

pub const MAX_JOB_PAGES: usize = 1000;
pub const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_ENCODED_BYTES: usize = 64 * 1024 * 1024;

/// Each entry ends in one print command and requires one completion reply.
/// An error on any page is a partial/uncertain JOB, never a retryable page.
#[derive(Debug)]
pub struct EncodedJob {
    pub pages: Vec<Vec<u8>>,
    pub encoded_bytes: usize,
    /// Planned full-cut boundaries under Raster semantics, not cutter telemetry.
    pub cut_after: Vec<bool>,
    /// Planned half cuts; leading/trailing peel margins are not exact coordinates.
    pub half_cut_after: Vec<bool>,
    /// Authoritative per-page output records emitted in the same pass as wire bytes.
    pub page_records: Vec<EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<EffectivePagePreview>,
}

/// Validated raster size and cut plan computed without materializing page buffers.
#[derive(Debug)]
pub struct PlannedJob {
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    pub half_cut_after: Vec<bool>,
}

/// One encoded Brother P-touch page template with its effective pixels captured in the same pass.
pub(super) struct EncodedBrotherPage {
    pub data: Vec<u8>,
    pub width: u32,
    pub effective_pixels: EffectivePixelBuffer,
}

/// Cached unique Brother page template after summarizing effective pixels.
pub(super) struct CachedBrotherTemplate {
    pub data: Vec<u8>,
    pub width: u32,
    pub summary: EffectivePixelSummary,
}

/// Shared raster line writer and effective-pixel capture used by all 10 Brother P-touch codecs.
#[allow(clippy::too_many_arguments)]
pub(super) fn encode_raster_lines_and_capture(
    bytes: &mut Vec<u8>,
    decoded: DynamicImage,
    width: u32,
    height: u32,
    right_margin: u32,
    line_bytes: usize,
    opcode: u8,
    compression: Compression,
    mirror: bool,
) -> EffectivePixelBuffer {
    let mut effective = EffectivePixelBuffer::new_mono(width, height);
    let mut line = vec![0u8; line_bytes];
    match decoded {
        DynamicImage::ImageLuma8(gray) => {
            let raw = gray.as_raw();
            let stride = width as usize;
            for x in 0..width {
                line.fill(0);
                let xi = x as usize;
                for y in 0..height {
                    let v = raw[y as usize * stride + xi];
                    if v < 255 {
                        effective.mark_raw_ink();
                        if v < 128 {
                            let pin = right_margin + y;
                            line[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                            effective.set_mono_black(x, y);
                        }
                    }
                }
                write_raster_line(bytes, opcode, &line, compression);
            }
        }
        other => {
            let image = other.into_rgba8();
            for x in 0..width {
                line.fill(0);
                for y in 0..height {
                    let px = image.get_pixel(x, y).0;
                    effective.mark_rgba_raw_ink(px[0], px[1], px[2], px[3]);
                    let [r, g, b, alpha] = px.map(u32::from);
                    let luminance = (299 * r + 587 * g + 114 * b + 500) / 1000;
                    let on_white = (luminance * alpha + 255 * (255 - alpha) + 127) / 255;
                    if on_white < 128 {
                        let pin = right_margin + y;
                        line[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                        effective.set_mono_black(x, y);
                    }
                }
                write_raster_line(bytes, opcode, &line, compression);
            }
        }
    }
    effective.apply_hardware_transform(mirror, false);
    effective
}

/// Deduplicates source PNG slices, encodes each unique page once, tracks byte budgets, and
/// optionally renders per-source effective preview PNGs in the same pass.
pub(super) fn encode_unique_templates<F>(
    payloads: &[&[u8]],
    copies: u16,
    encoded_bytes: &mut usize,
    capture_previews: bool,
    mut encode_one: F,
) -> Result<(
    Vec<CachedBrotherTemplate>,
    Vec<usize>,
    Vec<EffectivePagePreview>,
)>
where
    F: FnMut(&[u8]) -> Result<EncodedBrotherPage>,
{
    let mut sources = HashMap::<(usize, usize), usize>::new();
    let mut source_bytes = 0usize;
    let mut templates: Vec<CachedBrotherTemplate> = Vec::new();
    let mut page_order = Vec::with_capacity(payloads.len());
    let mut source_previews = Vec::new();
    for (src_pos, payload) in payloads.iter().enumerate() {
        let key = (payload.as_ptr() as usize, payload.len());
        let source_index = if let Some(&index) = sources.get(&key) {
            index
        } else {
            source_bytes = source_bytes
                .checked_add(payload.len())
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= MAX_SOURCE_BYTES, "图像总大小超过 20 MB");
            let encoded = encode_one(payload)?;
            let summary = encoded.effective_pixels.summary();
            if capture_previews {
                source_previews.push(encoded.effective_pixels.into_preview(src_pos, false)?);
            }
            let index = templates.len();
            templates.push(CachedBrotherTemplate {
                data: encoded.data,
                width: encoded.width,
                summary,
            });
            sources.insert(key, index);
            index
        };
        *encoded_bytes = encoded_bytes
            .checked_add(
                templates[source_index]
                    .data
                    .len()
                    .checked_mul(usize::from(copies))
                    .context("打印数据超出上限")?,
            )
            .context("打印数据超出上限")?;
        ensure!(*encoded_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
        page_order.push(source_index);
    }
    Ok((templates, page_order, source_previews))
}

/// Assembles per-page output records for any Brother P-touch job from its cached templates and
/// cut schedules.
pub(super) fn build_brother_page_records(
    templates: &[CachedBrotherTemplate],
    page_order: &[usize],
    count: usize,
    options: &PrintOptions,
    cut_after: &[bool],
    half_cut_after: &[bool],
) -> Result<Vec<EncodedPageRecord>> {
    let feed_dpi = options.feed()?.dpi;
    let fle_length_mm = (options.expected_media_type == Some(0x13))
        .then(|| options.series.fle.map(|f| f64::from(f.length_mm)))
        .flatten();
    let mut records = Vec::with_capacity(count);
    for index in 0..count {
        let src_pos = index % page_order.len();
        let tpl = &templates[page_order[src_pos]];
        let label_length_mm = fle_length_mm.unwrap_or_else(|| {
            (f64::from(tpl.width) + 2.0 * f64::from(options.margin_dots)) * 25.4
                / f64::from(feed_dpi)
        });
        records.push(EncodedPageRecord {
            source_page_index: src_pos,
            pixel_digest: tpl.summary.pixel_digest.clone(),
            pixel_format: tpl.summary.pixel_format,
            width_dots: tpl.summary.width_dots,
            height_dots: tpl.summary.height_dots,
            raw_has_ink: tpl.summary.raw_has_ink,
            effective_has_ink: tpl.summary.effective_has_ink,
            pre_print_cut_before: false,
            leading_pad_dots: 0,
            cut_after: cut_after[index],
            half_cut_after: Some(half_cut_after[index]),
            label_length_mm,
            feed_length_mm: label_length_mm,
        });
    }
    Ok(records)
}

pub(super) fn reject_animated_png(payload: &[u8]) -> Result<()> {
    crate::native_pool::validate_plain_png(payload)
}

fn encoded_page_len(width: u32, line_bytes: usize, include_cut_every: bool) -> Result<usize> {
    let raster = (width as usize)
        .checked_mul(line_bytes + 3)
        .context("打印数据超出上限")?;
    let overhead = if include_cut_every { 33usize } else { 29usize };
    overhead.checked_add(raster).context("打印数据超出上限")
}

pub(super) fn encode_page(
    payload: &[u8],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedBrotherPage> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_SOURCE_BYTES,
        "PNG 文件须在 20 MB 以内"
    );
    reject_animated_png(payload)?;
    let series = options.series;
    let (height, right_margin) = options.area(tape_width_mm)?;
    let (minimum, maximum) = options.raster_limits()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(maximum);
    limits.max_image_height = Some(series.widest());
    limits.max_alloc = Some(64 * 1024 * 1024);
    // Limits must apply before ancillary PNG metadata is decompressed.
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    ensure!((minimum..=maximum).contains(&width), "图像长度超出范围");
    ensure!(actual_height == height, "图像高度不匹配");
    ensure!(
        decoder.total_bytes() <= 64 * 1024 * 1024,
        "图像解码后超过 64 MB"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;
    let line_bytes = options.line_bytes();
    let include_cut_every = !options.is_pvc_tube();
    let print_width = options.print_width(tape_width_mm)?;
    let mut bytes = Vec::with_capacity(encoded_page_len(width, line_bytes, include_cut_every)?);
    let (valid, media) = options.print_media();
    let length = options.print_length();
    bytes.extend_from_slice(&[0x1b, 0x69, 0x7a, valid, media, print_width, length]);
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&[2, 0]); // Replaced by encode_job for physical page position.
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4d, options.various_mode()]);
    if include_cut_every {
        bytes.extend_from_slice(&[0x1b, 0x69, 0x41, options.cut_every]);
    }
    bytes.extend_from_slice(&[0x1b, 0x69, 0x4b, options.advanced_mode()]);
    bytes.extend_from_slice(&[0x1b, 0x69, 0x64]);
    bytes.extend_from_slice(&options.margin_dots.to_le_bytes());
    bytes.extend_from_slice(&[0x4d, 0]); // Uncompressed: every line carries all bytes of the head.
    // Detailed p40 and sample p10 specify 0x47; summary p22 says 0x67.
    let effective_pixels = encode_raster_lines_and_capture(
        &mut bytes,
        decoded,
        width,
        height,
        right_margin,
        line_bytes,
        0x47,
        Compression::None,
        options.mirror,
    );
    bytes.push(0x1a);
    Ok(EncodedBrotherPage {
        data: bytes,
        width,
        effective_pixels,
    })
}

/// Validates limits and computes the exact encoded byte count and cut plan for already-decoded
/// page metadata `(width, height, source_png_bytes)`, without allocating raster buffers.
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
    options.validate()?;
    let count = order
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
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
            page_lengths[index] =
                encoded_page_len(width, options.line_bytes(), !options.is_pvc_tube())?;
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

fn initialization_len(options: &PrintOptions, initialize: bool) -> usize {
    if initialize {
        options.series.invalidate_bytes + 6
    } else {
        0
    }
}

/// Encode a genuinely multi-page job; copies repeat the whole supplied sequence.
/// Page order is otherwise preserved, so callers may pre-order/collate/reverse it.
#[cfg(test)]
pub fn encode_job(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
) -> Result<EncodedJob> {
    encode_job_inner(payloads, tape_width_mm, options, true, false)
}

pub(super) fn encode_job_inner(
    payloads: &[&[u8]],
    tape_width_mm: u8,
    options: &PrintOptions,
    initialize: bool,
    capture_previews: bool,
) -> Result<EncodedJob> {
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
        |payload| encode_page(payload, tape_width_mm, options),
    )?;
    let lead_advanced_mode = PrintOptions {
        chain: false,
        ..*options
    }
    .advanced_mode();
    let mut pages = Vec::with_capacity(count);
    for index in 0..count {
        let mut page = templates[page_order[index % page_order.len()]].data.clone();
        let (seq_first, seq_last, in_leading_group) = match split_at {
            Some(first) if index < first => (index == 0, index + 1 == first, true),
            Some(first) => (index == first, index + 1 == count, false),
            None => (index == 0, index + 1 == count, false),
        };
        // Byte 11 is the page position of the print information.
        page[11] = if seq_last && series.marks_last_page {
            2
        } else if seq_first {
            0
        } else {
            1
        };
        if in_leading_group {
            let first = options.cut_first_group.expect("split_at implies some");
            // Leading short group runs as its own sequence ending with 0x1a and chain=false so
            // the printer cuts after page `first` and resets its internal counter for sequence 2.
            debug_assert_eq!(&page[17..20], &[0x1b, 0x69, 0x41]);
            debug_assert_eq!(&page[21..24], &[0x1b, 0x69, 0x4b]);
            page[20] = first;
            page[24] = lead_advanced_mode;
        }
        *page.last_mut().unwrap() = if seq_last { 0x1a } else { 0x0c };
        if seq_first && initialize {
            let mut initial = vec![0; series.invalidate_bytes];
            initial.extend_from_slice(&[0x1b, 0x40, 0x1b, 0x69, 0x61, 0x01]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, ImageFormat, Luma};
    use std::io::Cursor;

    #[test]
    fn plan_job_matches_encode_job_byte_count_and_cut_plan() {
        let img = GrayImage::from_fn(120, 320, |x, y| {
            Luma([if (x + y) % 5 == 0 { 0 } else { 255 }])
        });
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(img)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let options = PrintOptions {
            copies: 1,
            half_cut: true,
            ..PrintOptions::default()
        };
        let order = vec![0, 0, 0];
        let refs: Vec<&[u8]> = order.iter().map(|_| png.as_slice()).collect();
        let encoded = encode_job(&refs, 24, &options).unwrap();
        let planned = plan_job(&[(120, 320, png.len())], &order, 24, &options).unwrap();
        assert_eq!(planned.encoded_bytes, encoded.encoded_bytes);
        assert_eq!(planned.cut_after, encoded.cut_after);
        assert_eq!(planned.half_cut_after, encoded.half_cut_after);
    }
}

#[cfg(test)]
#[path = "brother_pvc_tube_tests.rs"]
mod pvc_tests;
