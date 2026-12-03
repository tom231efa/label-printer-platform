//! Pure two-layer (`plan_job` + `encode_job`) encoder for the Brother `td-g-4000` family
//! (`TD-4000`, `TD-4100N`, 300 dpi, 1296-pin right-aligned print head).
//!
//! Protocol profile (Brother TD-4000 / TD-4100N official driver & ESC/P Reference):
//! - Job header (page 0): 350-byte `0x00` invalidate + `ESC @` (`1B 40`).
//! - Per-page control codes: `ESC i a 01`, optional `ESC i U w 01 <127B>` (page 0), `ESC i z`
//!   (`n1` sets media type, width, optional length, and recovery `0x80`), `ESC i M` (bit 6 auto-cut),
//!   optional `ESC i A` (cut interval when auto-cut is enabled), `ESC i K` (bit 3 cut at end),
//!   `ESC i d`, `M {00|02}`, raster lines (`g 00 <len>` / `Z`), and page terminator (`0x0C` / `0x1A`).
//! - Strictly omits `ESC i !`, `ESC i w`, and job-end `ESC i a FF`.
use super::{
    media::{MEDIA_COMMAND_LEN, MediaSensorMode},
    models::{TdRjFamily, TdRjModel},
    raster::{
        EncodedJob, MAX_ENCODED_BYTES, MAX_JOB_PAGES, MAX_SOURCE_BYTES, PlannedJob, ResolvedMedia,
        TdRjPrintOptions, build_tdrj_page_records, cut_plan, decode_unique_sources,
        max_raster_line_bytes, push_esc_i_z, resolve_media, validate_options,
    },
};
use anyhow::{Context, Result, ensure};

fn ensure_family(model: &TdRjModel) -> Result<()> {
    ensure!(
        model.family == TdRjFamily::TdG4000,
        "机型不属于 TD-4000 协议族"
    );
    Ok(())
}

fn page_control_len(options: &TdRjPrintOptions) -> usize {
    // ESC i a 01 (4) + ESC i z (13) + ESC i M (4) + ESC i K (4) + ESC i d (5) + M (2) + term (1)
    let mut len = 4 + 13 + 4 + 4 + 5 + 2 + 1;
    if options.auto_cut {
        len += 4; // ESC i A (4)
    }
    len
}

fn esc_i_z_n1(resolved: &ResolvedMedia) -> u8 {
    let mut n1 = 0x02 | 0x04 | 0x80; // media type + width + recovery
    if resolved.sensor_mode != MediaSensorMode::Continuous {
        n1 |= 0x08;
    }
    n1
}

const fn esc_i_m_byte(options: &TdRjPrintOptions) -> u8 {
    if options.auto_cut { 0x40 } else { 0x00 }
}

const fn esc_i_k_byte(options: &TdRjPrintOptions) -> u8 {
    if options.auto_cut && options.cut_at_end {
        0x08
    } else {
        0x00
    }
}

/// Validates options, media, and PNG metadata `(width, height, source_png_bytes)` without decoding
/// pixel buffers.
pub fn plan_job(
    model: &TdRjModel,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    options: &TdRjPrintOptions,
) -> Result<PlannedJob> {
    ensure_family(model)?;
    let resolved = resolve_media(model, &options.media)?;
    let (_auto_status, notifications_enabled, min_lines, max_lines) =
        validate_options(model, options, &resolved)?;

    let page_count = order
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&page_count),
        "单次打印须在 1 到 1000 张内"
    );

    let ctrl_len = page_control_len(options);
    let line_max = max_raster_line_bytes(
        usize::from(model.bytes_per_raster_line),
        options.compression,
    );
    let mut seen = vec![false; pages.len()];
    let mut source_bytes = 0_usize;
    let mut unique_page_max = vec![0_usize; pages.len()];
    for &idx in order {
        let &(width, height, raw_len) = pages.get(idx).context("张号无效")?;
        if !seen[idx] {
            seen[idx] = true;
            ensure!(
                raw_len > 0 && raw_len <= MAX_SOURCE_BYTES,
                "PNG 文件须在 20 MB 以内"
            );
            source_bytes = source_bytes
                .checked_add(raw_len)
                .context("图像总大小超出上限")?;
            ensure!(source_bytes <= MAX_SOURCE_BYTES, "图像总大小超过 20 MB");
            ensure!((min_lines..=max_lines).contains(&width), "图像长度超出范围");
            ensure!(
                height == u32::from(resolved.printable_pins),
                "图像高度不匹配"
            );
            let raster_max = (width as usize)
                .checked_mul(line_max)
                .context("打印数据超出上限")?;
            unique_page_max[idx] = ctrl_len
                .checked_add(raster_max)
                .context("打印数据超出上限")?;
        }
    }

    let mut max_encoded_bytes = model
        .invalidate_bytes
        .checked_add(2) // ESC @
        .and_then(|n| {
            n.checked_add(if resolved.media_command.is_some() {
                MEDIA_COMMAND_LEN
            } else {
                0
            })
        })
        .context("打印数据超出上限")?;

    let mut raster_lines_per_page = Vec::with_capacity(page_count);
    for _ in 0..options.copies {
        for &idx in order {
            raster_lines_per_page.push(pages[idx].0);
            max_encoded_bytes = max_encoded_bytes
                .checked_add(unique_page_max[idx])
                .context("打印数据超出上限")?;
        }
    }
    ensure!(max_encoded_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");

    Ok(PlannedJob {
        page_count,
        raster_lines_per_page,
        max_encoded_bytes,
        emits_media_command: resolved.media_command.is_some(),
        emits_mode_restore_trailer: false,
        notifications_enabled,
        cut_after: cut_plan(
            page_count,
            options.auto_cut,
            options.cut_every,
            options.cut_at_end,
        ),
    })
}

/// Encodes one or more PNG pages into a `td-g-4000` raster print job.
pub fn encode_job(
    model: &TdRjModel,
    payloads: &[&[u8]],
    options: &TdRjPrintOptions,
) -> Result<EncodedJob> {
    encode_job_with_options(model, payloads, options, false)
}

pub(crate) fn encode_job_with_options(
    model: &TdRjModel,
    payloads: &[&[u8]],
    options: &TdRjPrintOptions,
    capture_previews: bool,
) -> Result<EncodedJob> {
    ensure_family(model)?;
    let resolved = resolve_media(model, &options.media)?;
    let (_auto_status, notifications_enabled, min_lines, max_lines) =
        validate_options(model, options, &resolved)?;

    let page_count = payloads
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&page_count),
        "单次打印须在 1 到 1000 张内"
    );

    let (unique_raster, page_order, source_previews) = decode_unique_sources(
        payloads,
        model,
        &resolved,
        min_lines,
        max_lines,
        options,
        capture_previews,
    )?;

    let ctrl_len = page_control_len(options);
    let n1 = esc_i_z_n1(&resolved);
    let mode_byte = esc_i_m_byte(options);
    let expanded_byte = esc_i_k_byte(options);
    let margin_le = options.margin_dots.to_le_bytes();
    let comp_byte = options.compression.to_byte();

    let mut pages = Vec::with_capacity(page_count);
    let mut encoded_bytes = 0_usize;
    let mut physical_index = 0_usize;

    for _ in 0..options.copies {
        for &src_idx in &page_order {
            let src = &unique_raster[src_idx];
            let raster_lines = src.raster_lines;
            let raster_bytes = &src.raster_bytes;
            let is_first = physical_index == 0;
            let is_last = physical_index + 1 == page_count;
            let extra_first = if is_first {
                model.invalidate_bytes + 2 + resolved.media_command.map_or(0, |_| MEDIA_COMMAND_LEN)
            } else {
                0
            };
            let mut page = Vec::with_capacity(extra_first + ctrl_len + raster_bytes.len());
            if is_first {
                page.resize(model.invalidate_bytes, 0x00);
                page.extend_from_slice(&[0x1B, 0x40]);
            }
            page.extend_from_slice(&[0x1B, 0x69, 0x61, 0x01]);
            if is_first && let Some(cmd) = resolved.media_command {
                page.extend_from_slice(&cmd);
            }
            push_esc_i_z(&mut page, n1, &resolved, raster_lines, physical_index);
            page.extend_from_slice(&[0x1B, 0x69, 0x4D, mode_byte]);
            if options.auto_cut {
                page.extend_from_slice(&[0x1B, 0x69, 0x41, options.cut_every]);
            }
            page.extend_from_slice(&[0x1B, 0x69, 0x4B, expanded_byte]);
            page.extend_from_slice(&[0x1B, 0x69, 0x64, margin_le[0], margin_le[1]]);
            page.extend_from_slice(&[0x4D, comp_byte]);
            page.extend_from_slice(raster_bytes);
            page.push(if is_last { 0x1A } else { 0x0C });

            encoded_bytes = encoded_bytes
                .checked_add(page.len())
                .context("打印数据超出上限")?;
            ensure!(encoded_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
            pages.push(page);
            physical_index += 1;
        }
    }

    let cut_after = cut_plan(
        page_count,
        options.auto_cut,
        options.cut_every,
        options.cut_at_end,
    );
    let page_records = build_tdrj_page_records(
        model,
        &resolved,
        options,
        &unique_raster,
        &page_order,
        &cut_after,
    );
    Ok(EncodedJob {
        pages,
        job_trailer: Vec::new(),
        encoded_bytes,
        media_width_mm: resolved.width_mm,
        media_length_mm: resolved.length_mm,
        sensor_mode: resolved.sensor_mode,
        notifications_enabled,
        cut_after,
        page_records,
        source_previews,
    })
}
