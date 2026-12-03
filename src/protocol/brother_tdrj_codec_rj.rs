//! Pure two-layer (`plan_job` + `encode_job`) encoder for the Brother `rj-g` family
//! (16 mobile 203 dpi models: `RJ-2xxx`, `RJ-3150(Ai)`, `RJ-32xx`, `RJ-42xx`).
//!
//! Protocol profile (Raster Command Reference RJ-2031..RJ-4255WB v1.06 p.11-51):
//! - Job header (page 0): 350-byte (`RJ-3150(Ai)/3230B/3250WB/4230B/4250WB`) or 661-byte
//!   (`RJ-2xxx/3235B/3255WB/4235B/4255WB`) `0x00` invalidate + `ESC @` (`1B 40`).
//! - Per-page control codes: `ESC i a 01`, conditional `ESC i ! {00|01}` (only `RJ-32xx/42xx`;
//!   note split factory defaults `RJ-32xx = 01` vs `RJ-42xx = 00`, strictly omitted on
//!   `RJ-2xxx/3150(Ai)`), optional `ESC i U w 01 <127B>` (page 0), `ESC i z`, `ESC i M` (bit 3
//!   rotate 180°, bit 4 peeler on `RJ-3230B/3250WB/4235B/4255WB` only; no auto-cut), conditional
//!   `ESC i w` (only `RJ-32xx/4235B/4255WB`), `ESC i d`, `M {00|02}`.
//! - Critical `ESC i z` rule (Ref v1.06 p.45 note `*1`): on `RJ-32xx / RJ-42xx`, bit 7 (`0x80`)
//!   of `n1` suppresses all automatic print/completion/phase/cooling notifications and MUST remain
//!   cleared (`n1 & 0x80 == 0`).
//! - Mandatory job trailer: `ESC i a FF` (`1B 69 61 FF`) to restore default command mode.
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

const MODE_RESTORE_TRAILER: [u8; 4] = [0x1B, 0x69, 0x61, 0xFF];

fn ensure_family(model: &TdRjModel) -> Result<()> {
    ensure!(model.family == TdRjFamily::RjG, "机型不属于 RJ 协议族");
    Ok(())
}

fn emits_esc_i_m(model: &TdRjModel) -> bool {
    model.capabilities.supports_rotate_180
        || model.capabilities.supports_peeler
        || model.capabilities.supports_auto_cut
}

fn page_control_len(
    model: &TdRjModel,
    has_auto_status_cmd: bool,
    options: &TdRjPrintOptions,
) -> usize {
    // ESC i a 01 (4) + ESC i z (13) + optional ESC i M (4) + ESC i d (5) + M (2) + term (1)
    let mut len = 4 + 13 + 5 + 2 + 1;
    if emits_esc_i_m(model) {
        len += 4;
    }
    if has_auto_status_cmd {
        len += 4; // ESC i ! (4)
    }
    if options.wait_tenths_sec > 0 {
        len += 4; // ESC i w (4)
    }
    len
}

fn esc_i_z_n1(model: &TdRjModel, resolved: &ResolvedMedia) -> u8 {
    let mut n1 = 0x02 | 0x04; // media type + width
    if resolved.sensor_mode != MediaSensorMode::Continuous {
        n1 |= 0x08;
    }
    // RJ-32xx / RJ-42xx suppress all automatic status notifications when bit 7 (0x80) is set.
    if !model.capabilities.suppresses_notifications_on_recovery_flag {
        n1 |= 0x80;
    }
    n1
}

fn esc_i_m_byte(options: &TdRjPrintOptions) -> u8 {
    let mut byte = 0_u8;
    if options.rotate_180 {
        byte |= 0x08;
    }
    if options.peeler {
        byte |= 0x10;
    }
    byte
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
    let (auto_status, notifications_enabled, min_lines, max_lines) =
        validate_options(model, options, &resolved)?;

    let page_count = order
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&page_count),
        "单次打印须在 1 到 1000 张内"
    );

    let ctrl_len = page_control_len(model, auto_status.is_some(), options);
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

    let trailer_len = if model.capabilities.requires_mode_restore_trailer {
        MODE_RESTORE_TRAILER.len()
    } else {
        0
    };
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
        .and_then(|n| n.checked_add(trailer_len))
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
        emits_mode_restore_trailer: model.capabilities.requires_mode_restore_trailer,
        notifications_enabled,
        cut_after: cut_plan(page_count, false, 1, true),
    })
}

/// Encodes one or more PNG pages into an `rj-g` raster print job.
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
    let (auto_status, notifications_enabled, min_lines, max_lines) =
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

    let ctrl_len = page_control_len(model, auto_status.is_some(), options);
    let n1 = esc_i_z_n1(model, &resolved);
    let mode_byte = esc_i_m_byte(options);
    let margin_le = options.margin_dots.to_le_bytes();
    let comp_byte = options.compression.to_byte();

    let trailer: Vec<u8> = if model.capabilities.requires_mode_restore_trailer {
        MODE_RESTORE_TRAILER.to_vec()
    } else {
        Vec::new()
    };
    let mut pages = Vec::with_capacity(page_count);
    let mut encoded_bytes = trailer.len();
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
            if let Some(status_mode) = auto_status {
                page.extend_from_slice(&[0x1B, 0x69, 0x21, status_mode.to_byte()]);
            }
            if is_first && let Some(cmd) = resolved.media_command {
                page.extend_from_slice(&cmd);
            }
            push_esc_i_z(&mut page, n1, &resolved, raster_lines, physical_index);
            if emits_esc_i_m(model) {
                page.extend_from_slice(&[0x1B, 0x69, 0x4D, mode_byte]);
            }
            if options.wait_tenths_sec > 0 {
                page.extend_from_slice(&[0x1B, 0x69, 0x77, options.wait_tenths_sec]);
            }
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

    let cut_after = cut_plan(page_count, false, 1, true);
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
        job_trailer: trailer,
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
