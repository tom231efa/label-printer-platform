//! Bounded PNG-to-raster planning and encoding for Brother next-generation QL2 (`ql2-bson`)
//! printers (`QL-2010`, `QL-2110`, `QL-2140NW`, `QL-2150NWB`, `QL-4110`, `QL-4150NWB`).
//!
//! Pure functions with zero socket or device I/O. Per-model differences (720-pin vs 1280-pin
//! print head, automatic cutter support, 300×600 high-resolution support, black/red two-color
//! support, continuous-roll length limits, and Mode 9 parameters) are driven entirely by
//! [`Ql2Model`] data fields.
//!
//! All command ordering, parameter encodings, left-aligned pin placement, TIFF PackBits (`M 02`),
//! Mode 9 delta-row (`M 06`), dynamic density (`ESC i U h`), stored-up print (`ESC i p`), custom
//! record (`ESC i DC1 S d`), and color-info v2 (`ESC i L` / `ESC i C`) frames follow confirmed
//! official application behavior.
#[path = "brother_ql2_options.rs"]
mod options;

pub use options::{
    CUSTOM_RECORD_MAX_BYTES, DENSITY_PRINTER_DEFAULT, Ql2Compression, Ql2PrintOptions,
    Ql2Resolution, build_print_info, cancel_command, encode_density_byte,
};

use super::{
    media::{Ql2Media, Ql2MediaShape},
    mode9::{
        Mode9StreamWriter, mode9_page_max_bytes, packbits_max_len, write_tiff_bicolor_line,
        write_tiff_mono_line,
    },
    models::Ql2Model,
};
use crate::protocol::{
    brother_ql::encoding::round_mask::RoundMask,
    page_record::{
        EffectivePagePreview, EffectivePixelBuffer, EffectivePixelSummary, EncodedPageRecord,
    },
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
const ESC_I_Z_TEMPLATE_OFFSET: usize = 12; // ESC i a (4) + ESC i ! (4) + ESC i p (4)
const MONO_COLOR_INFO: [u8; 13] = [
    0x1B, 0x69, 0x4C, 0x00, 0x01, 0x01, // ESC i L: 1-color monochrome line control
    0x1B, 0x69, 0x43, 0x01, 0xFF, 0xFF, 0xFF, // ESC i C: 1-color black
];
const BICOLOR_COLOR_INFO: [u8; 16] = [
    0x1B, 0x69, 0x4C, 0x01, 0x02, 0x01, // ESC i L: 2-color bi-color line control
    0x1B, 0x69, 0x43, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, // ESC i C: black + red
];

/// Validated raster plan computed from page dimensions without materializing raster buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ql2PlannedJob {
    pub page_count: usize,
    /// Strict worst-case upper bound on encoded wire bytes across all pages.
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    pub margin_dots: u16,
    pub raster_height_pins: u32,
    pub raster_length_limits: (u32, u32),
}

/// Encoded physical pages ready to send sequentially over a transport.
#[derive(Debug, Clone, PartialEq)]
pub struct Ql2EncodedJob {
    pub pages: Vec<Vec<u8>>,
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    /// Authoritative per-page output records emitted in the same pass as wire bytes.
    pub page_records: Vec<EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<EffectivePagePreview>,
}

struct EncodedQl2Page {
    data: Vec<u8>,
    width: u32,
    effective_pixels: EffectivePixelBuffer,
}

struct CachedQl2Template {
    data: Vec<u8>,
    width: u32,
    summary: EffectivePixelSummary,
}

impl Ql2EncodedJob {
    /// Updates the `ESC i !` notification byte on every encoded page (`true` => `0x00` Notify,
    /// `false` => `0x01` Do not notify).
    pub fn set_auto_status_notify(&mut self, model: &Ql2Model, notify: bool) {
        let flag = u8::from(!notify);
        for (index, page) in self.pages.iter_mut().enumerate() {
            let cmd_offset = if index == 0 {
                model.protocol.invalidate_bytes + 2 + 4
            } else {
                4
            };
            debug_assert_eq!(&page[cmd_offset..cmd_offset + 3], &[0x1B, 0x69, 0x21]);
            page[cmd_offset + 3] = flag;
        }
    }
}

fn per_page_control_len(options: &Ql2PrintOptions) -> usize {
    let custom_record_len = options
        .custom_record_bytes()
        .map_or(0, |bytes| 8 + bytes.len());
    let color_info_len = if options.two_color {
        BICOLOR_COLOR_INFO.len()
    } else {
        MONO_COLOR_INFO.len()
    };
    4 // ESC i a 01
        + 4 // ESC i ! n
        + 4 // ESC i p n
        + 13 // ESC i z n1..n10
        + 4 // ESC i K n
        + 4 // ESC i M n
        + if options.auto_cut { 4 } else { 0 } // ESC i A n
        + 6 // ESC i U h 00 d
        + 5 // ESC i d lo hi
        + 2 // M mode
        + custom_record_len
        + color_info_len
}

fn page_len_bound(model: &Ql2Model, options: &Ql2PrintOptions, width: u32) -> Result<usize> {
    let lines = width as usize;
    let raster = match (options.two_color, options.compression) {
        (false, Ql2Compression::Tiff) => lines
            .checked_mul(3 + packbits_max_len(model.line_bytes))
            .context("打印数据超出上限")?,
        (true, Ql2Compression::Tiff) => lines
            .checked_mul(2 * (3 + packbits_max_len(model.line_bytes)))
            .context("打印数据超出上限")?,
        (false, Ql2Compression::Mode9) => mode9_page_max_bytes(
            lines,
            model.line_bytes,
            model.protocol.mode9_max_compressed_bytes,
            model.protocol.mode9_chunk_bytes,
        )
        .context("打印数据超出上限")?,
        (true, Ql2Compression::Mode9) => unreachable!("validated before planning"),
    };
    per_page_control_len(options)
        .checked_add(raster)
        .and_then(|n| n.checked_add(1)) // 0x0C or 0x1A page terminator
        .context("打印数据超出上限")
}

fn job_framing_bytes(model: &Ql2Model) -> usize {
    model.protocol.invalidate_bytes + 2 // 661 * 0x00 + ESC @
}

const fn max_source_bytes_for(options: &Ql2PrintOptions) -> usize {
    if options.two_color {
        crate::imaging::MAX_COLOR_SOURCE_BYTES
    } else {
        MAX_SOURCE_BYTES
    }
}

/// Validates limits, dimensions, and byte budgets from decoded page metadata
/// `(width, height, source_png_bytes)` without allocating raster buffers.
pub fn plan_job(
    model: &Ql2Model,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
) -> Result<Ql2PlannedJob> {
    options.validate(model, media)?;
    let max_source = max_source_bytes_for(options);
    let max_mib = max_source / (1024 * 1024);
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
    let mut page_lengths = vec![0_usize; pages.len()];
    let mut source_bytes = 0_usize;
    let mut encoded_bytes = job_framing_bytes(model);
    for &index in order {
        let &(width, actual_height, raw_len) = pages.get(index).context("张号无效")?;
        if !seen[index] {
            seen[index] = true;
            ensure!(
                raw_len > 0 && raw_len <= max_source,
                "PNG 文件须在 {max_mib} MB 以内"
            );
            source_bytes = source_bytes
                .checked_add(raw_len)
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= max_source, "图像总大小超过 {max_mib} MB");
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
    Ok(Ql2PlannedJob {
        page_count: count,
        encoded_bytes,
        cut_after: options.cut_plan(count),
        margin_dots,
        raster_height_pins: height,
        raster_length_limits: (minimum, maximum),
    })
}

fn write_page_header(
    out: &mut Vec<u8>,
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    width: u32,
    margin_dots: u16,
    density_byte: u8,
) {
    // 1. Switch dynamic command mode -> Raster (0x01)
    out.extend_from_slice(&[0x1B, 0x69, 0x61, 0x01]);
    // 2. Switch automatic status notification mode (0x00 = Notify, 0x01 = Do not notify)
    out.extend_from_slice(&[0x1B, 0x69, 0x21, u8::from(!options.auto_status_notify)]);
    // 3. Stored-up print mode (0x01 = enabled by default)
    out.extend_from_slice(&[0x1B, 0x69, 0x70, u8::from(options.stored_up_print)]);
    // 4. Print information command (n9 patched per physical page by encode_job)
    let info = build_print_info(media, width, true, options.quality_priority);
    out.extend_from_slice(&info);
    // 5. Advanced / expanded mode (two-color, cut-at-end, 600 dpi)
    out.extend_from_slice(&[0x1B, 0x69, 0x4B, options.expanded_mode_byte()]);
    // 6. Various mode (auto-cut)
    out.extend_from_slice(&[0x1B, 0x69, 0x4D, options.various_mode_byte()]);
    // 7. Cut every N pages (only when auto_cut is active)
    if options.auto_cut {
        out.extend_from_slice(&[0x1B, 0x69, 0x41, options.cut_every]);
    }
    // 8. Dynamic print density (always emitted on QL2)
    out.extend_from_slice(&[0x1B, 0x69, 0x55, 0x68, 0x00, density_byte]);
    // 9. Feed margin in dots LE (0 for die-cut labels)
    out.extend_from_slice(&[0x1B, 0x69, 0x64]);
    out.extend_from_slice(&margin_dots.to_le_bytes());
    // 10. Compression mode (M 02 TIFF or M 06 Mode 9; QL2 never emits 1B 5E 40)
    let compression_byte = match options.compression {
        Ql2Compression::Tiff => 0x02,
        Ql2Compression::Mode9 => 0x06,
    };
    out.extend_from_slice(&[0x4D, compression_byte]);
    // 11. Optional custom record (omitted when None or empty)
    if let Some(record) = options.custom_record_bytes() {
        let len = (record.len() as u16).to_le_bytes();
        out.extend_from_slice(&[0x1B, 0x69, 0x11, 0x53, 0x64, 0x01, len[0], len[1]]);
        out.extend_from_slice(record);
    }
    // 12. Line control (ESC i L) + Color info (ESC i C)
    if options.two_color {
        out.extend_from_slice(&BICOLOR_COLOR_INFO);
    } else {
        out.extend_from_slice(&MONO_COLOR_INFO);
    }
}

fn encode_mono_raster(
    out: &mut Vec<u8>,
    decoded: DynamicImage,
    model: &Ql2Model,
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    width: u32,
) -> EffectivePixelBuffer {
    let height = media.printable_pins;
    let right_margin = media.right_margin_pins;
    let feed_dpi = options.feed(model).map_or(model.head_dpi, |f| f.feed_dpi);
    let mask = (media.shape == Ql2MediaShape::Round)
        .then(|| RoundMask::new(width, height, feed_dpi, model.head_dpi, None))
        .flatten();
    let mut effective = EffectivePixelBuffer::new_mono(width, height);
    let mut line = vec![0_u8; model.line_bytes];
    let mut mode9 = (options.compression == Ql2Compression::Mode9).then(|| {
        Mode9StreamWriter::new(
            model.line_bytes,
            model.protocol.mode9_max_compressed_bytes,
            model.protocol.mode9_chunk_bytes,
        )
    });

    let mut emit_line = |buf: &[u8]| {
        if let Some(writer) = mode9.as_mut() {
            writer.push_line(buf, out);
        } else {
            write_tiff_mono_line(out, buf);
        }
    };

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
                emit_line(&line);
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
                emit_line(&line);
            }
        }
    }

    if let Some(writer) = mode9 {
        writer.finish(out);
    }
    effective
}

fn encode_bicolor_raster(
    out: &mut Vec<u8>,
    decoded: DynamicImage,
    model: &Ql2Model,
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    width: u32,
) -> Result<EffectivePixelBuffer> {
    let height = media.printable_pins;
    let right_margin = media.right_margin_pins;
    let mut effective = EffectivePixelBuffer::new_bicolor(width, height);
    let mut image = decoded.into_rgba8();
    if options.mirror {
        image = image::imageops::flip_horizontal(&image);
    }
    effective.mark_rgba_slice_raw_ink(image.as_raw());
    let sep =
        crate::imaging::separate_bicolor_rgba(image.as_raw(), width, height, options.bicolor_mode)?;
    let mut black = vec![0_u8; model.line_bytes];
    let mut red = vec![0_u8; model.line_bytes];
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
        write_tiff_bicolor_line(out, &black, &red);
    }
    Ok(effective)
}

fn encode_page(
    model: &Ql2Model,
    payload: &[u8],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
) -> Result<EncodedQl2Page> {
    let max_source = max_source_bytes_for(options);
    let max_mib = max_source / (1024 * 1024);
    ensure!(
        !payload.is_empty() && payload.len() <= max_source,
        "PNG 文件须在 {max_mib} MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)?;
    let height = media.printable_pins;
    let margin_dots = options.resolved_margin_dots(model, media)?;
    let density_byte = options.density_byte()?;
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
    write_page_header(&mut bytes, media, options, width, margin_dots, density_byte);
    let effective_pixels = if options.two_color {
        encode_bicolor_raster(&mut bytes, decoded, model, media, options, width)?
    } else {
        encode_mono_raster(&mut bytes, decoded, model, media, options, width)
    };
    bytes.push(0x1A); // Replaced with 0x0C for non-last pages in encode_job.
    Ok(EncodedQl2Page {
        data: bytes,
        width,
        effective_pixels,
    })
}

/// Encodes a single- or multi-page job for `model` and `media`. Copies repeat the full sequence.
pub fn encode_job(
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
) -> Result<Ql2EncodedJob> {
    encode_job_with_options(model, payloads, media, options, false)
}

pub(crate) fn encode_job_with_options(
    model: &Ql2Model,
    payloads: &[&[u8]],
    media: &Ql2Media,
    options: &Ql2PrintOptions,
    capture_previews: bool,
) -> Result<Ql2EncodedJob> {
    options.validate(model, media)?;
    let max_source = max_source_bytes_for(options);
    let max_mib = max_source / (1024 * 1024);
    let count = payloads
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
    let feed_dpi = options.feed(model)?.feed_dpi;
    let margin_dots = options.resolved_margin_dots(model, media)?;
    let mut sources = HashMap::<(usize, usize), usize>::new();
    let mut source_bytes = 0_usize;
    let mut encoded_templates: Vec<CachedQl2Template> = Vec::new();
    let mut source_previews = Vec::new();
    let mut page_map = Vec::with_capacity(payloads.len());
    let mut encoded_bytes = job_framing_bytes(model);
    for (src_pos, payload) in payloads.iter().enumerate() {
        let key = (payload.as_ptr() as usize, payload.len());
        let template_index = if let Some(&index) = sources.get(&key) {
            index
        } else {
            source_bytes = source_bytes
                .checked_add(payload.len())
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= max_source, "图像总大小超过 {max_mib} MB");
            let encoded = encode_page(model, payload, media, options)?;
            let summary = encoded.effective_pixels.summary();
            if capture_previews {
                source_previews.push(encoded.effective_pixels.into_preview(src_pos, false)?);
            }
            let index = encoded_templates.len();
            encoded_templates.push(CachedQl2Template {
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
    let cut_after = options.cut_plan(count);
    let mut pages = Vec::with_capacity(count);
    let mut page_records = Vec::with_capacity(count);
    for (index, &cut) in cut_after.iter().enumerate() {
        let src_pos = index % page_map.len();
        let tpl = &encoded_templates[page_map[src_pos]];
        let mut page = tpl.data.clone();
        debug_assert_eq!(
            &page[ESC_I_Z_TEMPLATE_OFFSET..ESC_I_Z_TEMPLATE_OFFSET + 3],
            &[0x1B, 0x69, 0x7A]
        );
        // Byte n9 of ESC i z: 0 for starting page, 1 for all subsequent pages.
        page[ESC_I_Z_TEMPLATE_OFFSET + 11] = u8::from(index > 0);
        let is_last = index + 1 == count;
        *page.last_mut().expect("page ends with terminator") = if is_last { 0x1A } else { 0x0C };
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
    Ok(Ql2EncodedJob {
        pages,
        encoded_bytes,
        cut_after,
        page_records,
        source_previews,
    })
}
