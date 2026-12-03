//! Bounded PNG-to-raster planning and encoding for Brother QL (`ql-g`) printers.
//!
//! Pure functions with zero socket or device I/O. Per-model differences (invalidate byte counts,
//! `ESC i !` support, `M 02` / `Z` support, two-color `w` support, `300×600` high-resolution
//! support, `60×86` wire length byte, and `QL-600` job-end `ESC i a FF`) are driven entirely by
//! `QlModel` data fields rather than model-name checks.
//!
//! Sources:
//! - Raster Command Reference: QL-600 / QL-710W / QL-720NW v1.02, pp.5–6, 12–19, 27–33
//! - Raster Command Reference: QL-800 / QL-810W / QL-820NWB v1.01, pp.5–7, 13–20, 28–35
//! - Raster Command Reference: QL-1100 / QL-1110NWB / QL-1115NWB v1.00, pp.5–7, 13–20, 29–36
#[path = "brother_ql_options.rs"]
mod options;
#[path = "brother_ql_round_mask.rs"]
pub(crate) mod round_mask;

pub use options::{
    QlCompression, QlPrintOptions, QlResolution, build_print_info, packbits_encode,
    packbits_max_len,
};

use super::{
    media::{QlMedia, QlMediaShape},
    models::QlModel,
};
use crate::protocol::page_record::{
    EffectivePagePreview, EffectivePixelBuffer, EffectivePixelSummary, EncodedPageRecord,
};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, Limits};
use std::collections::HashMap;

/// Platform safety limit on physical pages per job.
pub const MAX_JOB_PAGES: usize = 1_000;
/// Platform safety limit on total source PNG bytes per job.
pub const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
/// Platform safety limit on total encoded wire bytes per job.
pub const MAX_ENCODED_BYTES: usize = 64 * 1024 * 1024;

const MAX_DECODED_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Validated raster plan computed from page dimensions without materializing raster buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QlPlannedJob {
    pub page_count: usize,
    /// Exact encoded byte count when uncompressed; strict worst-case upper bound under TIFF.
    pub encoded_bytes: usize,
    pub exact_size: bool,
    pub cut_after: Vec<bool>,
    pub margin_dots: u16,
    pub raster_height_pins: u32,
    pub raster_length_limits: (u32, u32),
}

/// Encoded physical pages ready to send sequentially over a transport.
#[derive(Debug, Clone, PartialEq)]
pub struct QlEncodedJob {
    pub pages: Vec<Vec<u8>>,
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    /// Authoritative per-page output records emitted in the same pass as wire bytes.
    pub page_records: Vec<EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<EffectivePagePreview>,
}

struct EncodedQlPage {
    data: Vec<u8>,
    width: u32,
    effective_pixels: EffectivePixelBuffer,
}

struct CachedQlTemplate {
    data: Vec<u8>,
    width: u32,
    summary: EffectivePixelSummary,
}

impl QlEncodedJob {
    /// Updates the `ESC i !` notification byte on every encoded page when the model supports it.
    pub(super) fn set_auto_status_notify(&mut self, model: &QlModel, notify: bool) {
        if !model.protocol.supports_auto_status_notify_cmd {
            return;
        }
        let flag = u8::from(!notify);
        let mode_switch_len = if model.protocol.supports_command_mode_switch {
            4
        } else {
            0
        };
        for (index, page) in self.pages.iter_mut().enumerate() {
            let cmd_offset = if index == 0 {
                model.protocol.invalidate_bytes + 2 + mode_switch_len
            } else {
                mode_switch_len
            };
            debug_assert_eq!(&page[cmd_offset..cmd_offset + 3], &[0x1B, 0x69, 0x21]);
            page[cmd_offset + 3] = flag;
        }
    }
}

fn per_page_control_len(model: &QlModel, options: &QlPrintOptions) -> usize {
    (if model.protocol.supports_command_mode_switch { 4 } else { 0 }) // ESC i a 01
        + if model.protocol.supports_auto_status_notify_cmd { 4 } else { 0 } // ESC i ! n
        + 13 // ESC i z n1..n10
        + 4 // ESC i M n
        + if options.auto_cut { 4 } else { 0 } // ESC i A n
        + 4 // ESC i K n
        + 5 // ESC i d lo hi
        + if model.protocol.supports_compression { 2 } else { 0 } // M n
}

fn esc_i_z_offset(model: &QlModel) -> usize {
    let mode_switch = if model.protocol.supports_command_mode_switch {
        4
    } else {
        0
    };
    let notify = if model.protocol.supports_auto_status_notify_cmd {
        4
    } else {
        0
    };
    mode_switch + notify
}

fn page_len_bound(model: &QlModel, options: &QlPrintOptions, width: u32) -> Result<usize> {
    let per_line = match (options.two_color, options.compression) {
        (false, QlCompression::None) => 3 + model.line_bytes,
        (true, QlCompression::None) => 2 * (3 + model.line_bytes),
        (false, QlCompression::Tiff) => 3 + packbits_max_len(model.line_bytes),
        (true, QlCompression::Tiff) => 2 * (3 + packbits_max_len(model.line_bytes)),
    };
    let raster = (width as usize)
        .checked_mul(per_line)
        .context("打印数据超出上限")?;
    per_page_control_len(model, options)
        .checked_add(raster)
        .and_then(|n| n.checked_add(1)) // 0x0C or 0x1A page terminator
        .context("打印数据超出上限")
}

fn job_framing_bytes(model: &QlModel, options: &QlPrintOptions) -> usize {
    let header = model.protocol.invalidate_bytes + 2; // Invalidate + ESC @
    let trailer = if options.emits_job_end_reset(model) {
        4 // ESC i a FF
    } else {
        0
    };
    header + trailer
}

fn max_source_bytes_for(options: &QlPrintOptions) -> usize {
    if options.two_color {
        crate::imaging::MAX_COLOR_SOURCE_BYTES
    } else {
        MAX_SOURCE_BYTES
    }
}

fn max_source_mib_for(options: &QlPrintOptions) -> usize {
    max_source_bytes_for(options) / (1024 * 1024)
}

/// Validates limits, dimensions, and byte budgets from decoded page metadata
/// `(width, height, source_png_bytes)` without allocating raster buffers.
pub fn plan_job(
    model: &QlModel,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    media: &QlMedia,
    options: &QlPrintOptions,
) -> Result<QlPlannedJob> {
    options.validate(model, media)?;
    let max_source_bytes = max_source_bytes_for(options);
    let max_source_mib = max_source_mib_for(options);
    let count = order
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
    let height = media.printable_pins;
    let margin_dots = options.resolved_margin_dots(model, media)?;
    let (minimum, maximum) = options.raster_limits(model, media)?;
    let mut seen = vec![false; pages.len()];
    let mut page_lengths = vec![0usize; pages.len()];
    let mut source_bytes = 0usize;
    let mut encoded_bytes = job_framing_bytes(model, options);
    for &index in order {
        let &(width, actual_height, raw_len) = pages.get(index).context("张号无效")?;
        if !seen[index] {
            seen[index] = true;
            ensure!(
                raw_len > 0 && raw_len <= max_source_bytes,
                "PNG 文件须在 {max_source_mib} MB 以内"
            );
            source_bytes = source_bytes
                .checked_add(raw_len)
                .context("图像总大小超出上限")?;
            ensure!(
                source_bytes <= max_source_bytes,
                "图像总大小超过 {max_source_mib} MB"
            );
            ensure!((minimum..=maximum).contains(&width), "图像长度超出范围");
            ensure!(actual_height == height, "图像高度不匹配");
            page_lengths[index] = page_len_bound(model, options, width)?;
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
    Ok(QlPlannedJob {
        page_count: count,
        encoded_bytes,
        exact_size: options.compression == QlCompression::None,
        cut_after: options.cut_plan(count),
        margin_dots,
        raster_height_pins: height,
        raster_length_limits: (minimum, maximum),
    })
}

fn write_monochrome_line(
    out: &mut Vec<u8>,
    line: &[u8],
    model: &QlModel,
    compression: QlCompression,
) {
    if compression == QlCompression::Tiff && model.protocol.supports_compression {
        if model.protocol.supports_zero_raster && line.iter().all(|&b| b == 0) {
            out.push(0x5A); // Z: single-byte zero raster line
            return;
        }
        let packed = packbits_encode(line);
        out.extend_from_slice(&[0x67, 0x00, packed.len() as u8]);
        out.extend_from_slice(&packed);
    } else {
        out.extend_from_slice(&[0x67, 0x00, line.len() as u8]);
        out.extend_from_slice(line);
    }
}

fn write_two_color_line(
    out: &mut Vec<u8>,
    black: &[u8],
    red: &[u8],
    model: &QlModel,
    compression: QlCompression,
) {
    // Always emit paired `w 01` (black, high energy) + `w 02` (red, low energy) frames per line.
    // `Z` is intentionally avoided in two-color mode to keep the black/red planes synchronized.
    if compression == QlCompression::Tiff && model.protocol.supports_compression {
        let bk = packbits_encode(black);
        let rd = packbits_encode(red);
        out.extend_from_slice(&[0x77, 0x01, bk.len() as u8]);
        out.extend_from_slice(&bk);
        out.extend_from_slice(&[0x77, 0x02, rd.len() as u8]);
        out.extend_from_slice(&rd);
    } else {
        out.extend_from_slice(&[0x77, 0x01, black.len() as u8]);
        out.extend_from_slice(black);
        out.extend_from_slice(&[0x77, 0x02, red.len() as u8]);
        out.extend_from_slice(red);
    }
}

/// Classifies an RGBA pixel composited over white into mutually exclusive black or red ink.
/// Returns `(black, red)` with `!(black && red)` always holding.
pub fn classify_two_color_pixel(rgba: [u8; 4]) -> (bool, bool) {
    let [r, g, b, a] = rgba.map(u32::from);
    let r_w = (r * a + 255 * (255 - a) + 127) / 255;
    let g_w = (g * a + 255 * (255 - a) + 127) / 255;
    let b_w = (b * a + 255 * (255 - a) + 127) / 255;
    if r_w >= 128 && g_w < 128 && b_w < 128 && r_w.saturating_sub(g_w.max(b_w)) >= 64 {
        (false, true)
    } else {
        let luminance = (299 * r_w + 587 * g_w + 114 * b_w + 500) / 1000;
        (luminance < 128, false)
    }
}

fn encode_page(
    model: &QlModel,
    payload: &[u8],
    media: &QlMedia,
    options: &QlPrintOptions,
) -> Result<EncodedQlPage> {
    let max_source_bytes = max_source_bytes_for(options);
    let max_source_mib = max_source_mib_for(options);
    ensure!(
        !payload.is_empty() && payload.len() <= max_source_bytes,
        "PNG 文件须在 {max_source_mib} MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)?;
    let height = media.printable_pins;
    let right_margin = media.right_margin_pins;
    let margin_dots = options.resolved_margin_dots(model, media)?;
    let (minimum, maximum) = options.raster_limits(model, media)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(maximum);
    limits.max_image_height = Some(model.head_pins);
    limits.max_alloc = Some(MAX_DECODED_IMAGE_BYTES);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    ensure!((minimum..=maximum).contains(&width), "图像长度超出范围");
    ensure!(actual_height == height, "图像高度不匹配");
    ensure!(
        decoder.total_bytes() <= MAX_DECODED_IMAGE_BYTES,
        "图像解码后超过 64 MB"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;
    let mut bytes = Vec::with_capacity(page_len_bound(model, options, width)?);
    // 1. Switch dynamic command mode -> Raster (0x01; omitted on raster-only QL-700)
    if model.protocol.supports_command_mode_switch {
        bytes.extend_from_slice(&[0x1B, 0x69, 0x61, 0x01]);
    }
    // 2. Switch automatic status notification mode (omitted on QL-600)
    if model.protocol.supports_auto_status_notify_cmd {
        bytes.extend_from_slice(&[0x1B, 0x69, 0x21, u8::from(!options.auto_status_notify)]);
    }
    // 3. Print information command (n9 patched per physical page by encode_job)
    let info = build_print_info(model, media, width, true, options.quality_priority);
    bytes.extend_from_slice(&info);
    // 4. Various mode (Auto Cut only; mirror is done in software)
    bytes.extend_from_slice(&[0x1B, 0x69, 0x4D, options.various_mode_byte()]);
    // 5. Cut each * labels (only when auto_cut is active)
    if options.auto_cut {
        bytes.extend_from_slice(&[0x1B, 0x69, 0x41, options.cut_every]);
    }
    // 6. Expanded mode (two-color, cut-at-end, high-resolution)
    bytes.extend_from_slice(&[0x1B, 0x69, 0x4B, options.expanded_mode_byte()]);
    // 7. Margin / feed amount
    bytes.extend_from_slice(&[0x1B, 0x69, 0x64]);
    bytes.extend_from_slice(&margin_dots.to_le_bytes());
    // 8. Select compression mode (omitted on QL-600 and QL-800)
    if model.protocol.supports_compression {
        let mode = match options.compression {
            QlCompression::None => 0x00,
            QlCompression::Tiff => 0x02,
        };
        bytes.extend_from_slice(&[0x4D, mode]);
    }
    let line_bytes = model.line_bytes;
    let effective_pixels = if options.two_color {
        let mut effective = EffectivePixelBuffer::new_bicolor(width, height);
        let mut image = decoded.into_rgba8();
        if options.mirror {
            image = image::imageops::flip_horizontal(&image);
        }
        effective.mark_rgba_slice_raw_ink(image.as_raw());
        let sep = crate::imaging::separate_bicolor_rgba(
            image.as_raw(),
            width,
            height,
            options.bicolor_mode,
        )?;
        let mut black = vec![0_u8; line_bytes];
        let mut red = vec![0_u8; line_bytes];
        let stride = width as usize;
        for x in 0..width {
            black.fill(0);
            red.fill(0);
            let col = x as usize;
            for y in 0..height {
                let idx_px = y as usize * stride + col;
                let is_black = sep.black_plane[idx_px] != 0;
                let is_red = sep.red_plane[idx_px] != 0;
                if is_black || is_red {
                    let pin = right_margin + y;
                    let bit = 0x80 >> (pin % 8);
                    let idx = (pin / 8) as usize;
                    if is_black {
                        black[idx] |= bit;
                        effective.set_bicolor_black(x, y);
                    } else {
                        red[idx] |= bit;
                        effective.set_bicolor_red(x, y);
                    }
                }
            }
            write_two_color_line(&mut bytes, &black, &red, model, options.compression);
        }
        effective
    } else {
        let mut effective = EffectivePixelBuffer::new_mono(width, height);
        let feed_dpi = options.feed(model)?.feed_dpi;
        let hole = (media.code == "58dia").then_some(22.0);
        let mask = (media.shape == QlMediaShape::Round)
            .then(|| round_mask::RoundMask::new(width, height, feed_dpi, model.head_dpi, hole))
            .flatten();
        let mut line = vec![0_u8; line_bytes];
        match decoded {
            DynamicImage::ImageLuma8(gray) => {
                let raw = gray.as_raw();
                let stride = width as usize;
                for x in 0..width {
                    line.fill(0);
                    let source_x = if options.mirror { width - 1 - x } else { x } as usize;
                    for y in 0..height {
                        let v = raw[y as usize * stride + source_x];
                        if v < 255 {
                            effective.mark_raw_ink();
                            if v < 128 && mask.is_none_or(|m| m.allows(x, y)) {
                                effective.set_mono_black(x, y);
                                let pin = right_margin + y;
                                line[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                            }
                        }
                    }
                    write_monochrome_line(&mut bytes, &line, model, options.compression);
                }
            }
            other => {
                let image = other.into_rgba8();
                for x in 0..width {
                    line.fill(0);
                    let source_x = if options.mirror { width - 1 - x } else { x };
                    for y in 0..height {
                        let px = image.get_pixel(source_x, y).0;
                        effective.mark_rgba_raw_ink(px[0], px[1], px[2], px[3]);
                        let [r, g, b, alpha] = px.map(u32::from);
                        let luminance = (299 * r + 587 * g + 114 * b + 500) / 1000;
                        let on_white = (luminance * alpha + 255 * (255 - alpha) + 127) / 255;
                        if on_white < 128 && mask.is_none_or(|m| m.allows(x, y)) {
                            effective.set_mono_black(x, y);
                            let pin = right_margin + y;
                            line[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                        }
                    }
                    write_monochrome_line(&mut bytes, &line, model, options.compression);
                }
            }
        }
        effective
    };
    bytes.push(0x1A); // Replaced with 0x0C for non-last pages in encode_job.
    Ok(EncodedQlPage {
        data: bytes,
        width,
        effective_pixels,
    })
}

/// Encodes a single- or multi-page job for `model` and `media`. Copies repeat the full sequence.
pub fn encode_job(
    model: &QlModel,
    payloads: &[&[u8]],
    media: &QlMedia,
    options: &QlPrintOptions,
) -> Result<QlEncodedJob> {
    encode_job_with_options(model, payloads, media, options, false)
}

pub(crate) fn encode_job_with_options(
    model: &QlModel,
    payloads: &[&[u8]],
    media: &QlMedia,
    options: &QlPrintOptions,
    capture_previews: bool,
) -> Result<QlEncodedJob> {
    options.validate(model, media)?;
    let count = payloads
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
    let max_source_bytes = max_source_bytes_for(options);
    let max_source_mib = max_source_mib_for(options);
    let feed_dpi = options.feed(model)?.feed_dpi;
    let margin_dots = options.resolved_margin_dots(model, media)?;
    let mut sources = HashMap::<(usize, usize), usize>::new();
    let mut source_bytes = 0usize;
    let mut encoded_templates: Vec<CachedQlTemplate> = Vec::new();
    let mut source_previews = Vec::new();
    let mut page_map = Vec::with_capacity(payloads.len());
    let mut encoded_bytes = job_framing_bytes(model, options);
    for (src_pos, payload) in payloads.iter().enumerate() {
        let key = (payload.as_ptr() as usize, payload.len());
        let template_index = if let Some(&index) = sources.get(&key) {
            index
        } else {
            source_bytes = source_bytes
                .checked_add(payload.len())
                .context("图像总大小超出上限")?;
            ensure!(
                source_bytes <= max_source_bytes,
                "图像总大小超过 {max_source_mib} MB"
            );
            let encoded = encode_page(model, payload, media, options)?;
            let summary = encoded.effective_pixels.summary();
            if capture_previews {
                source_previews.push(encoded.effective_pixels.into_preview(src_pos, false)?);
            }
            let index = encoded_templates.len();
            encoded_templates.push(CachedQlTemplate {
                data: encoded.data,
                width: encoded.width,
                summary,
            });
            sources.insert(key, index);
            index
        };
        encoded_bytes = encoded_bytes
            .checked_add(
                encoded_templates[template_index]
                    .data
                    .len()
                    .checked_mul(usize::from(options.copies))
                    .context("打印数据超出上限")?,
            )
            .context("打印数据超出上限")?;
        ensure!(encoded_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
        page_map.push(template_index);
    }
    let z_offset = esc_i_z_offset(model);
    let cut_after = options.cut_plan(count);
    let mut pages = Vec::with_capacity(count);
    let mut page_records = Vec::with_capacity(count);
    for (index, &cut) in cut_after.iter().enumerate() {
        let src_pos = index % page_map.len();
        let tpl = &encoded_templates[page_map[src_pos]];
        let mut page = tpl.data.clone();
        debug_assert_eq!(&page[z_offset..z_offset + 3], &[0x1B, 0x69, 0x7A]);
        // Byte n9 of ESC i z: 0 for starting page, 1 for all subsequent pages.
        page[z_offset + 11] = u8::from(index > 0);
        let is_last = index + 1 == count;
        *page.last_mut().expect("page ends with terminator") = if is_last { 0x1A } else { 0x0C };
        if is_last && options.emits_job_end_reset(model) {
            page.extend_from_slice(&[0x1B, 0x69, 0x61, 0xFF]);
        }
        if index == 0 {
            let mut first = Vec::with_capacity(model.protocol.invalidate_bytes + 2 + page.len());
            first.resize(model.protocol.invalidate_bytes, 0x00);
            first.extend_from_slice(&[0x1B, 0x40]);
            first.append(&mut page);
            page = first;
        }
        pages.push(page);
        let label_length_mm = media.length_mm.unwrap_or_else(|| {
            (f64::from(tpl.width) + 2.0 * f64::from(margin_dots)) * 25.4 / f64::from(feed_dpi)
        });
        page_records.push(EncodedPageRecord {
            source_page_index: src_pos,
            pixel_digest: tpl.summary.pixel_digest.clone(),
            pixel_format: tpl.summary.pixel_format,
            width_dots: tpl.summary.width_dots,
            height_dots: tpl.summary.height_dots,
            raw_has_ink: tpl.summary.raw_has_ink,
            effective_has_ink: tpl.summary.effective_has_ink,
            pre_print_cut_before: false,
            leading_pad_dots: 0,
            cut_after: cut,
            half_cut_after: Some(false),
            label_length_mm,
            feed_length_mm: label_length_mm,
        });
    }
    Ok(QlEncodedJob {
        pages,
        encoded_bytes,
        cut_after,
        page_records,
        source_previews,
    })
}
