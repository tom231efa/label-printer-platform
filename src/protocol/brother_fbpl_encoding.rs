//! Pure two-layer FBPL encoder (`plan_job` + `encode_job`); no sockets or device I/O.
//!
//! Pixel polarity follows FBPL Command Reference v14 Section 6.4 (`BITMAP`, pp. 51-52):
//! - MSB-first horizontally (bit 7 = leftmost pixel in each byte).
//! - **`0` = printed black dot, `1` = unprinted white dot** (opposite of Brother ESC/i raster).
//! - Trailing padding bits when `width_px % 8 != 0` are set to `1` (white / unprinted).

use super::{
    models::{FbplModelSpec, find_model},
    options::{
        FbplCutSchedule, FbplDirection, FbplMediaMode, FbplOptions, FbplPostPrint, FbplThermalMode,
    },
};
use crate::protocol::page_record::{
    EffectivePagePreview, EffectivePixelBuffer, EffectivePixelSummary, EncodedPageRecord,
};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, Limits};
use std::collections::HashMap;

/// Maximum physical labels allowed in a single planned or encoded job.
pub const MAX_JOB_PAGES: usize = 1000;
/// Maximum total PNG source bytes accepted for one job.
pub const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
/// Maximum encoded FBPL payload size for one job.
pub const MAX_ENCODED_BYTES: usize = 64 * 1024 * 1024;

/// Raw 1-bit-per-pixel monochrome bitmap input (MSB-first, `1` = black dot, `0` = white).
///
/// The encoder inverts every pixel into FBPL's wire polarity (`0` = black, `1` = white) and forces
/// any trailing padding bits beyond `width_px` to `1` (white).
#[derive(Debug, Clone)]
pub struct FbplRawBitmap<'a> {
    pub width_px: u32,
    pub height_px: u32,
    /// Row-major MSB-first bytes (`1` = black dot), stride = `width_px.div_ceil(8)`.
    pub black_is_one: &'a [u8],
}

/// Validated FBPL job size and cut plan computed without materializing full bitmap payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FbplPlannedJob {
    pub model: &'static str,
    pub header_bytes: usize,
    pub total_labels: usize,
    pub print_commands: usize,
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    pub partial_cut_after: Vec<bool>,
    pub warnings: Vec<String>,
}

/// Complete FBPL job ready to send over TCP 9100, USB, Bluetooth Classic SPP, or BLE Group B.
#[derive(Debug, Clone, PartialEq)]
pub struct FbplEncodedJob {
    pub model: &'static str,
    pub bytes: Vec<u8>,
    pub header_bytes: usize,
    pub total_labels: usize,
    pub print_commands: usize,
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    pub partial_cut_after: Vec<bool>,
    pub warnings: Vec<String>,
    /// Authoritative per-page output records emitted in the same pass as wire bytes.
    pub page_records: Vec<EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<EffectivePagePreview>,
}

struct EncodedFbplPage {
    width_px: u32,
    height_px: u32,
    bitmap_bytes: Vec<u8>,
    summary: EffectivePixelSummary,
}

/// Packs a monochrome image into FBPL `BITMAP` wire bytes (`0` = black dot, `1` = white dot,
/// MSB-first, trailing padding bits forced to `1`).
pub fn pack_bitmap_inverted(
    width_px: u32,
    height_px: u32,
    mut is_black: impl FnMut(u32, u32) -> bool,
) -> Result<Vec<u8>> {
    ensure!(width_px > 0 && height_px > 0, "图像为空或超出上限");
    let width_bytes = width_px.div_ceil(8) as usize;
    let total = width_bytes
        .checked_mul(height_px as usize)
        .context("打印数据超出上限")?;
    ensure!(total <= MAX_ENCODED_BYTES, "打印数据超出上限");
    // Initialize every byte to 0xFF (white) so trailing bits when width_px % 8 != 0 never print.
    let mut out = vec![0xFF_u8; total];
    for y in 0..height_px {
        let row = &mut out[y as usize * width_bytes..(y as usize + 1) * width_bytes];
        for x in 0..width_px {
            if is_black(x, y) {
                row[(x / 8) as usize] &= !(0x80_u8 >> (x % 8));
            }
        }
    }
    Ok(out)
}

/// Converts a conventional 1bpp MSB-first buffer (`1` = black, `0` = white) into FBPL `BITMAP`
/// wire bytes (`0` = black, `1` = white), forcing unused trailing bits in every row to `1`.
pub fn invert_1bpp_to_fbpl(bitmap: &FbplRawBitmap<'_>) -> Result<Vec<u8>> {
    ensure!(
        bitmap.width_px > 0 && bitmap.height_px > 0,
        "图像为空或超出上限"
    );
    let width_bytes = bitmap.width_px.div_ceil(8) as usize;
    let expected = width_bytes
        .checked_mul(bitmap.height_px as usize)
        .context("打印数据超出上限")?;
    ensure!(bitmap.black_is_one.len() == expected, "图像数据长度不匹配");
    let rem = bitmap.width_px % 8;
    let pad_mask: u8 = if rem == 0 { 0 } else { 0xFF_u8 >> rem };
    let mut out = Vec::with_capacity(expected);
    for row in bitmap.black_is_one.chunks_exact(width_bytes) {
        for (idx, &byte) in row.iter().enumerate() {
            let mut inverted = !byte;
            if idx + 1 == width_bytes {
                inverted |= pad_mask;
            }
            out.push(inverted);
        }
    }
    Ok(out)
}

/// Builds the complete FBPL ASCII setup header (`CRLF`-terminated) for one job.
///
/// Every persistent setting (`DIRECTION`, `REFERENCE`, `SET CUTTER`/`SET PARTIAL_CUTTER`,
/// `SET PEEL`, `SET TEAR`) is emitted explicitly so previous device state cannot leak into this job.
pub fn build_job_header(spec: &FbplModelSpec, options: &FbplOptions) -> Result<Vec<u8>> {
    let speed = options.resolved_speed(spec)?;
    let mut header = String::with_capacity(256);

    // 1. Label dimensions (`SIZE`).
    header.push_str("SIZE ");
    header.push_str(&options.label_size.width.format_fbpl());
    header.push(',');
    header.push_str(&options.label_size.length.format_fbpl());
    header.push_str("\r\n");

    // 2. Media sensor mode (`GAP` / `BLINE` / `GAP 0,0`).
    match options.media_mode {
        FbplMediaMode::Continuous => header.push_str("GAP 0,0\r\n"),
        FbplMediaMode::Gap { gap, offset } => {
            header.push_str("GAP ");
            header.push_str(&gap.format_fbpl());
            header.push(',');
            header.push_str(&offset.format_fbpl());
            header.push_str("\r\n");
        }
        FbplMediaMode::BlackMark { height, offset } => {
            header.push_str("BLINE ");
            header.push_str(&height.format_fbpl());
            header.push(',');
            header.push_str(&offset.format_fbpl());
            header.push_str("\r\n");
        }
    }

    // 3. Thermal transfer / direct thermal (`SET RIBBON`, only on dual-mode printers).
    if spec.commands.set_ribbon {
        match options.thermal_mode {
            FbplThermalMode::ThermalTransfer => header.push_str("SET RIBBON ON\r\n"),
            FbplThermalMode::DirectThermal => header.push_str("SET RIBBON OFF\r\n"),
        }
    }

    // 4. Print speed and darkness.
    header.push_str("SPEED ");
    header.push_str(speed.as_fbpl_str());
    header.push_str("\r\n");
    header.push_str(&format!("DENSITY {}\r\n", options.density));

    // 5. Mobile print quality (RJ-x035B/x055WB only).
    if let Some(quality) = options.print_quality {
        header.push_str("SET PRINTQUALITY ");
        header.push_str(quality.as_fbpl_str());
        header.push_str("\r\n");
    }

    // 6. Persistent orientation/mirror and coordinate reference.
    header.push_str(&format!(
        "DIRECTION {},{}\r\n",
        options.direction.code(),
        u8::from(options.mirror)
    ));
    header.push_str(&format!(
        "REFERENCE {},{}\r\n",
        options.reference.0, options.reference.1
    ));

    // 7. Persistent post-print hardware handling (explicitly clear conflicting modes).
    append_post_print_commands(&mut header, spec, options.post_print);

    Ok(header.into_bytes())
}

fn append_post_print_commands(
    header: &mut String,
    spec: &FbplModelSpec,
    post_print: FbplPostPrint,
) {
    match post_print {
        FbplPostPrint::TearOn => {
            if spec.commands.set_cutter {
                header.push_str("SET CUTTER OFF\r\n");
            }
            if spec.commands.set_peel {
                header.push_str("SET PEEL OFF\r\n");
            }
            header.push_str("SET TEAR ON\r\n");
        }
        FbplPostPrint::TearOff => {
            if spec.commands.set_cutter {
                header.push_str("SET CUTTER OFF\r\n");
            }
            if spec.commands.set_peel {
                header.push_str("SET PEEL OFF\r\n");
            }
            header.push_str("SET TEAR OFF\r\n");
        }
        FbplPostPrint::Peel => {
            header.push_str("SET CUTTER OFF\r\n");
            header.push_str("SET TEAR OFF\r\n");
            header.push_str("SET PEEL ON\r\n");
        }
        FbplPostPrint::FullCutter {
            schedule,
            backfeed_after_cut,
        } => {
            header.push_str("SET PEEL OFF\r\n");
            header.push_str("SET TEAR OFF\r\n");
            header.push_str("SET CUTTER ");
            header.push_str(&schedule.format_fbpl());
            header.push_str("\r\n");
            if let Some(back) = backfeed_after_cut {
                header.push_str(if back {
                    "SET BACK ON\r\n"
                } else {
                    "SET BACK OFF\r\n"
                });
            }
        }
        FbplPostPrint::PartialCutter { schedule } => {
            header.push_str("SET PEEL OFF\r\n");
            header.push_str("SET TEAR OFF\r\n");
            header.push_str("SET PARTIAL_CUTTER ");
            header.push_str(&schedule.format_fbpl());
            header.push_str("\r\n");
        }
    }
}

fn validate_bitmap_bounds(
    spec: &FbplModelSpec,
    options: &FbplOptions,
    width_px: u32,
    height_px: u32,
) -> Result<()> {
    ensure!(width_px > 0 && height_px > 0, "图像为空或超出上限");
    let max_head_dots = spec.confirmed_max_width_dots();
    let label_w_dots = options.label_size.width_dots(spec);
    let label_h_dots = options.label_size.length_dots(spec);
    let right = options
        .bitmap_origin
        .0
        .checked_add(width_px)
        .context("图像尺寸超出标签范围")?;
    let bottom = options
        .bitmap_origin
        .1
        .checked_add(height_px)
        .context("图像尺寸超出标签范围")?;
    ensure!(right <= max_head_dots, "图像尺寸超出打印宽度");
    ensure!(
        right <= label_w_dots && bottom <= label_h_dots,
        "图像尺寸超出标签范围"
    );
    Ok(())
}

/// Computes `(total_labels, print_commands, batch_sequence)` where each entry in `batch_sequence`
/// is `(page_slot_index, batch_copies)`.
fn build_batch_schedule(
    order: &[usize],
    copies: u16,
    collate: bool,
) -> Result<(usize, Vec<(usize, u16)>)> {
    ensure!(!order.is_empty(), "单次打印须在 1 到 1000 张内");
    let total_labels = order
        .len()
        .checked_mul(usize::from(copies))
        .context("单次打印须在 1 到 1000 张内")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&total_labels),
        "单次打印须在 1 到 1000 张内"
    );
    let schedule = if order.len() == 1 {
        // Single distinct page always uses one hardware `PRINT 1,{copies}` command.
        vec![(order[0], copies)]
    } else if !collate || copies == 1 {
        // Uncollated multi-page uses one `PRINT 1,{copies}` command per page.
        order.iter().map(|&idx| (idx, copies)).collect()
    } else {
        // Collated multi-page repeats the page sequence `copies` times with `PRINT 1,1`.
        let mut seq = Vec::with_capacity(total_labels);
        for _ in 0..copies {
            for &idx in order {
                seq.push((idx, 1));
            }
        }
        seq
    };
    Ok((total_labels, schedule))
}

fn page_block_len(
    origin: (u32, u32),
    width_px: u32,
    height_px: u32,
    batch_copies: u16,
) -> Result<usize> {
    let width_bytes = width_px.div_ceil(8) as usize;
    let payload_len = width_bytes
        .checked_mul(height_px as usize)
        .context("打印数据超出上限")?;
    let prefix = format!(
        "CLS\r\nBITMAP {},{},{},{},0,",
        origin.0, origin.1, width_bytes, height_px
    );
    let suffix = format!("\r\nPRINT 1,{batch_copies}\r\n");
    prefix
        .len()
        .checked_add(payload_len)
        .and_then(|n| n.checked_add(suffix.len()))
        .context("打印数据超出上限")
}

fn compute_cut_plans(
    post_print: FbplPostPrint,
    total_labels: usize,
) -> (Vec<bool>, Vec<bool>, Vec<String>) {
    let mut full = vec![false; total_labels];
    let mut partial = vec![false; total_labels];
    let mut warnings = Vec::new();
    let apply_schedule =
        |target: &mut [bool], schedule: FbplCutSchedule, warns: &mut Vec<String>| match schedule {
            FbplCutSchedule::EachLabel => target.fill(true),
            FbplCutSchedule::AfterBatch => {
                if let Some(last) = target.last_mut() {
                    *last = true;
                }
            }
            FbplCutSchedule::EveryN(n) => {
                let step = usize::from(n);
                for (i, slot) in target.iter_mut().enumerate() {
                    if (i + 1).is_multiple_of(step) {
                        *slot = true;
                    }
                }
                if !total_labels.is_multiple_of(step) {
                    warns.push("末组不足间隔张数时不自动裁切".to_owned());
                }
            }
        };
    match post_print {
        FbplPostPrint::FullCutter { schedule, .. } => {
            apply_schedule(&mut full, schedule, &mut warnings);
        }
        FbplPostPrint::PartialCutter { schedule } => {
            apply_schedule(&mut partial, schedule, &mut warnings);
        }
        FbplPostPrint::TearOn | FbplPostPrint::TearOff | FbplPostPrint::Peel => {}
    }
    (full, partial, warnings)
}

/// Validates limits and computes the exact encoded byte count and cut plan from decoded PNG page
/// metadata `(width_px, height_px, source_png_bytes)`, without allocating raster buffers.
pub fn plan_job(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    options: &FbplOptions,
) -> Result<FbplPlannedJob> {
    let spec = find_model(model).context("不支持该机型")?;
    let (total_labels, schedule) = build_batch_schedule(order, options.copies, options.collate)?;
    options.validate(spec, schedule.len())?;

    let header = build_job_header(spec, options)?;
    let header_bytes = header.len();
    let mut seen = vec![false; pages.len()];
    let mut source_bytes = 0_usize;
    let mut encoded_bytes = header_bytes;

    for &(index, batch_copies) in &schedule {
        let &(width_px, height_px, raw_len) = pages.get(index).context("张号无效")?;
        if !seen[index] {
            seen[index] = true;
            ensure!(
                raw_len > 0 && raw_len <= MAX_SOURCE_BYTES,
                "图像为空或超出上限"
            );
            source_bytes = source_bytes
                .checked_add(raw_len)
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= MAX_SOURCE_BYTES, "图像总大小超出上限");
            validate_bitmap_bounds(spec, options, width_px, height_px)?;
        }
        let block_len = page_block_len(options.bitmap_origin, width_px, height_px, batch_copies)?;
        encoded_bytes = encoded_bytes
            .checked_add(block_len)
            .context("打印数据超出上限")?;
        ensure!(encoded_bytes <= MAX_ENCODED_BYTES, "打印数据超出上限");
    }

    let (cut_after, partial_cut_after, warnings) =
        compute_cut_plans(options.post_print, total_labels);
    Ok(FbplPlannedJob {
        model: spec.name,
        header_bytes,
        total_labels,
        print_commands: schedule.len(),
        encoded_bytes,
        cut_after,
        partial_cut_after,
        warnings,
    })
}

fn decode_png_to_fbpl_bitmap(
    spec: &FbplModelSpec,
    options: &FbplOptions,
    payload: &[u8],
) -> Result<(u32, u32, Vec<u8>, EffectivePixelBuffer)> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_SOURCE_BYTES,
        "图像为空或超出上限"
    );
    crate::native_pool::validate_plain_png(payload)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(spec.confirmed_max_width_dots());
    limits.max_image_height = Some(options.label_size.length_dots(spec));
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width_px, height_px) = decoder.dimensions();
    validate_bitmap_bounds(spec, options, width_px, height_px)?;
    ensure!(
        decoder.total_bytes() <= 64 * 1024 * 1024,
        "打印数据超出上限"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;
    let mut effective = EffectivePixelBuffer::new_mono(width_px, height_px);
    let bytes = match decoded {
        DynamicImage::ImageLuma8(gray) => {
            let raw = gray.as_raw();
            let stride = width_px as usize;
            pack_bitmap_inverted(width_px, height_px, |x, y| {
                let v = raw[y as usize * stride + x as usize];
                if v < 255 {
                    effective.mark_raw_ink();
                }
                let black = v < 128;
                if black {
                    effective.set_mono_black(x, y);
                }
                black
            })?
        }
        other => {
            let rgba = other.into_rgba8();
            pack_bitmap_inverted(width_px, height_px, |x, y| {
                let px = rgba.get_pixel(x, y).0;
                effective.mark_rgba_raw_ink(px[0], px[1], px[2], px[3]);
                let [r, g, b, alpha] = px.map(u32::from);
                let luminance = (299 * r + 587 * g + 114 * b + 500) / 1000;
                let on_white = (luminance * alpha + 255 * (255 - alpha) + 127) / 255;
                let black = on_white < 128;
                if black {
                    effective.set_mono_black(x, y);
                }
                black
            })?
        }
    };
    effective.apply_hardware_transform(
        options.mirror,
        options.direction == FbplDirection::Rotated180,
    );
    Ok((width_px, height_px, bytes, effective))
}

/// Encodes one or more monochrome PNG pages into a complete FBPL job byte stream.
pub fn encode_job(
    model: &str,
    payloads: &[&[u8]],
    options: &FbplOptions,
) -> Result<FbplEncodedJob> {
    encode_job_with_options(model, payloads, options, false)
}

pub(crate) fn encode_job_with_options(
    model: &str,
    payloads: &[&[u8]],
    options: &FbplOptions,
    capture_previews: bool,
) -> Result<FbplEncodedJob> {
    let spec = find_model(model).context("不支持该机型")?;
    let order: Vec<usize> = (0..payloads.len()).collect();
    let (total_labels, schedule) = build_batch_schedule(&order, options.copies, options.collate)?;
    options.validate(spec, schedule.len())?;

    let mut cache = HashMap::<(usize, usize), usize>::new();
    let mut decoded_pages: Vec<EncodedFbplPage> = Vec::new();
    let mut source_previews = Vec::new();
    let mut slot_map = Vec::with_capacity(payloads.len());
    let mut source_bytes = 0_usize;

    for (src_pos, payload) in payloads.iter().enumerate() {
        let key = (payload.as_ptr() as usize, payload.len());
        if let Some(&idx) = cache.get(&key) {
            slot_map.push(idx);
            continue;
        }
        source_bytes = source_bytes
            .checked_add(payload.len())
            .context("图像总大小超出上限")?;
        ensure!(source_bytes <= MAX_SOURCE_BYTES, "图像总大小超出上限");
        let (width_px, height_px, bitmap_bytes, effective) =
            decode_png_to_fbpl_bitmap(spec, options, payload)?;
        let summary = effective.summary();
        if capture_previews {
            source_previews.push(effective.into_preview(src_pos, false)?);
        }
        let idx = decoded_pages.len();
        decoded_pages.push(EncodedFbplPage {
            width_px,
            height_px,
            bitmap_bytes,
            summary,
        });
        cache.insert(key, idx);
        slot_map.push(idx);
    }

    let remapped_schedule: Vec<(usize, usize, u16)> = schedule
        .into_iter()
        .map(|(slot, copies)| (slot, slot_map[slot], copies))
        .collect();
    assemble_encoded_job(
        spec,
        options,
        &decoded_pages,
        &remapped_schedule,
        total_labels,
        source_previews,
    )
}

/// Encodes already-rasterized 1bpp monochrome pages (`1` = black dot, MSB-first) into an FBPL job.
pub fn encode_raw_bitmap_job(
    model: &str,
    pages: &[FbplRawBitmap<'_>],
    options: &FbplOptions,
) -> Result<FbplEncodedJob> {
    let spec = find_model(model).context("不支持该机型")?;
    let order: Vec<usize> = (0..pages.len()).collect();
    let (total_labels, schedule) = build_batch_schedule(&order, options.copies, options.collate)?;
    options.validate(spec, schedule.len())?;

    let mut inverted_pages = Vec::with_capacity(pages.len());
    for page in pages {
        validate_bitmap_bounds(spec, options, page.width_px, page.height_px)?;
        let bytes = invert_1bpp_to_fbpl(page)?;
        let mut effective = EffectivePixelBuffer::new_mono(page.width_px, page.height_px);
        let width_bytes = page.width_px.div_ceil(8) as usize;
        for y in 0..page.height_px {
            let row = &page.black_is_one[y as usize * width_bytes..(y as usize + 1) * width_bytes];
            for x in 0..page.width_px {
                if row[(x / 8) as usize] & (0x80_u8 >> (x % 8)) != 0 {
                    effective.set_mono_black(x, y);
                }
            }
        }
        effective.apply_hardware_transform(
            options.mirror,
            options.direction == FbplDirection::Rotated180,
        );
        inverted_pages.push(EncodedFbplPage {
            width_px: page.width_px,
            height_px: page.height_px,
            bitmap_bytes: bytes,
            summary: effective.summary(),
        });
    }
    let expanded_schedule: Vec<(usize, usize, u16)> = schedule
        .into_iter()
        .map(|(slot, copies)| (slot, slot, copies))
        .collect();
    assemble_encoded_job(
        spec,
        options,
        &inverted_pages,
        &expanded_schedule,
        total_labels,
        Vec::new(),
    )
}

fn assemble_encoded_job(
    spec: &FbplModelSpec,
    options: &FbplOptions,
    pages: &[EncodedFbplPage],
    schedule: &[(usize, usize, u16)],
    total_labels: usize,
    source_previews: Vec<EffectivePagePreview>,
) -> Result<FbplEncodedJob> {
    let header = build_job_header(spec, options)?;
    let header_bytes = header.len();
    let mut total_bytes = header_bytes;
    for &(_src_slot, page_idx, batch_copies) in schedule {
        let p = &pages[page_idx];
        let block_len =
            page_block_len(options.bitmap_origin, p.width_px, p.height_px, batch_copies)?;
        total_bytes = total_bytes
            .checked_add(block_len)
            .context("打印数据超出上限")?;
        ensure!(total_bytes <= MAX_ENCODED_BYTES, "打印数据超出上限");
    }

    let mut out = Vec::with_capacity(total_bytes);
    out.extend_from_slice(&header);
    for &(_src_slot, page_idx, batch_copies) in schedule {
        let p = &pages[page_idx];
        let width_bytes = p.width_px.div_ceil(8);
        let prefix = format!(
            "CLS\r\nBITMAP {},{},{},{},0,",
            options.bitmap_origin.0, options.bitmap_origin.1, width_bytes, p.height_px
        );
        out.extend_from_slice(prefix.as_bytes());
        out.extend_from_slice(&p.bitmap_bytes);
        out.extend_from_slice(format!("\r\nPRINT 1,{batch_copies}\r\n").as_bytes());
    }
    debug_assert_eq!(out.len(), total_bytes);

    let (cut_after, partial_cut_after, warnings) =
        compute_cut_plans(options.post_print, total_labels);
    let label_length_mm = f64::from(options.label_size.length.to_mm_hundredths()) / 100.0;
    let feed_length_mm = match options.media_mode {
        FbplMediaMode::Gap { gap, .. } => {
            label_length_mm + f64::from(gap.to_mm_hundredths()) / 100.0
        }
        FbplMediaMode::Continuous | FbplMediaMode::BlackMark { .. } => label_length_mm,
    };
    let is_partial = matches!(options.post_print, FbplPostPrint::PartialCutter { .. });
    let mut page_records = Vec::with_capacity(total_labels);
    let mut pos = 0_usize;
    for &(src_slot, page_idx, batch_copies) in schedule {
        let summary = &pages[page_idx].summary;
        for _ in 0..batch_copies {
            page_records.push(EncodedPageRecord {
                source_page_index: src_slot,
                pixel_digest: summary.pixel_digest.clone(),
                pixel_format: summary.pixel_format,
                width_dots: summary.width_dots,
                height_dots: summary.height_dots,
                raw_has_ink: summary.raw_has_ink,
                effective_has_ink: summary.effective_has_ink,
                pre_print_cut_before: false,
                leading_pad_dots: 0,
                cut_after: cut_after[pos],
                half_cut_after: Some(if is_partial {
                    partial_cut_after[pos]
                } else {
                    false
                }),
                label_length_mm,
                feed_length_mm,
            });
            pos += 1;
        }
    }
    Ok(FbplEncodedJob {
        model: spec.name,
        encoded_bytes: out.len(),
        bytes: out,
        header_bytes,
        total_labels,
        print_commands: schedule.len(),
        cut_after,
        partial_cut_after,
        warnings,
        page_records,
        source_previews,
    })
}
