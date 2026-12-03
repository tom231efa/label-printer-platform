//! Pure bounded PNG -> ESC/LW Command Level 5 (Bluetooth Classic BT2 / BLE) encoder;
//! no socket or device access.
//!
//! Adapted from `epson_codec.rs` for the `esclw_l5_bt2_ble` sub-family (`LW-C610`, `LW-C630`,
//! `LW-Z730`, `LW-C650`).
//!
//! Differences from Level 3 / Level 4 (per LW-Print SDK Command Level 5):
//! - Job commands emit `JOB_PREFIX`, `C`, `D`, `G` only (no `Y`, no `v`).
//! - Page header emits `L` and `T` only (18 bytes; omits `H`, `s`, `X`, `o`). Optional `y`
//!   (priority print setting) stays closed pending cartridge-rule override confirmation.
//! - Raster column header uses `(0x00, 0x00)` resolution bytes.
//! - Half-cut is unsupported on all four models; `LW-C610` and `LW-C650` use a 256-dot head on
//!   24 mm tape at 360 dpi, and `LW-C650` is capped at 24 mm per the SDK Appendix.
use super::super::{
    JOB_PREFIX, MAX_PNG_BYTES, PRINT_END, frames, max_length_dots, printable_height, profile,
};
use super::{
    CutMode, EncodedJob, EpsonOptions, MAX_ENCODED_BYTES, MAX_INPUT_BYTES, PlannedJob, command,
    precut,
};
use crate::models::{Epson, EpsonFamily};
use crate::protocol::page_record::EffectivePixelBuffer;
use anyhow::{Context, Result, ensure};
use image::{ImageDecoder, Limits};

const PAGE_HEADER_BYTES: usize = 18; // L (10) + T (8).

fn plain_png(payload: &[u8]) -> Result<()> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_PNG_BYTES,
        "PNG 文件须在 8 MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)
}

fn encoded_page_len(width: u32, height: u32) -> Result<usize> {
    let stride = height.div_ceil(8) as usize;
    let raster = (width as usize)
        .checked_mul(stride + 8)
        .context("打印数据超出上限")?;
    PAGE_HEADER_BYTES
        .checked_add(raster)
        .and_then(|n| n.checked_add(1))
        .context("打印数据超出上限")
}

fn build_job_commands(options: &EpsonOptions) -> Vec<u8> {
    let mut job_commands = JOB_PREFIX.to_vec();
    command(&mut job_commands, b'C', &options.sdk_cut_parameters());
    command(&mut job_commands, b'D', &[(options.density + 5) as u8]);
    command(&mut job_commands, b'G', &[]);
    job_commands
}

fn build_warnings(options: &EpsonOptions) -> Vec<String> {
    let mut warnings = Vec::new();
    if options.cut_mode == CutMode::EveryN {
        warnings.push("间隔切割会在分组间额外走纸".into());
    }
    warnings
}

fn clamp_leading_blank(leading_blank: u32, width: u32) -> u16 {
    leading_blank.min(width).min(u32::from(u16::MAX)) as u16
}

fn encode_page(
    profile: &Epson,
    payload: &[u8],
    tape_width_mm: u8,
    options: &EpsonOptions,
    media_type: u8,
    min_lead_dots: u32,
) -> Result<precut::EncodedEpsonPage> {
    plain_png(payload)?;
    let height = printable_height(profile, tape_width_mm)?;
    let max_length = max_length_dots(profile);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_length);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    ensure!((1..=max_length).contains(&width), "图像长度超出范围");
    ensure!(actual_height == height, "图像高度不匹配");
    let decoded = precut::DecodedPage::from_dynamic(crate::imaging::finish_image_decode(decoder)?);
    let extra_pad = if min_lead_dots > 0 {
        let existing =
            decoded.leading_blank(profile, tape_width_mm, media_type, options.mirror, true);
        precut::compute_extra_lead_dots(existing, min_lead_dots, width, max_length)?
    } else {
        0
    };
    let final_width = width + extra_pad;
    let stride = height.div_ceil(8) as usize;
    let [v_res, h_res] = profile.raster_vh;
    let mut output = Vec::with_capacity(encoded_page_len(final_width, height)?);
    command(&mut output, b'L', &final_width.to_le_bytes());
    let t_offset = output.len();
    command(&mut output, b'T', &[0, 0]);
    precut::write_leading_blank_columns(&mut output, extra_pad, profile.raster_vh, height, stride);
    let mut leading_blank = 0_u32;
    let mut in_leading_blank = true;
    let mut effective = EffectivePixelBuffer::new_mono(width, height);
    match decoded {
        precut::DecodedPage::Luma(gray) => {
            let raw = gray.as_raw();
            let row_stride = width as usize;
            for x in 0..width {
                output.extend_from_slice(&[
                    0x1b,
                    b'.',
                    0,
                    v_res,
                    h_res,
                    1,
                    height as u8,
                    (height >> 8) as u8,
                ]);
                let start = output.len();
                output.resize(start + stride, 0);
                let col = &mut output[start..start + stride];
                let source_x = if options.mirror { width - 1 - x } else { x } as usize;
                let mut column_has_ink = false;
                for y in 0..height {
                    let v = raw[y as usize * row_stride + source_x];
                    if v < 255 {
                        effective.mark_raw_ink();
                        if v < 140
                            && frames::pixel_printable_for_media(
                                profile,
                                tape_width_mm,
                                media_type,
                                width,
                                height,
                                source_x as u32,
                                y,
                            )
                        {
                            let pin = height - 1 - y;
                            col[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                            effective.set_mono_black(x, y);
                            column_has_ink = true;
                        }
                    }
                }
                if in_leading_blank {
                    if column_has_ink {
                        in_leading_blank = false;
                    } else {
                        leading_blank += 1;
                    }
                }
            }
        }
        precut::DecodedPage::Rgba(image) => {
            for x in 0..width {
                output.extend_from_slice(&[
                    0x1b,
                    b'.',
                    0,
                    v_res,
                    h_res,
                    1,
                    height as u8,
                    (height >> 8) as u8,
                ]);
                let start = output.len();
                output.resize(start + stride, 0);
                let col = &mut output[start..start + stride];
                let source_x = if options.mirror { width - 1 - x } else { x };
                let mut column_has_ink = false;
                for y in 0..height {
                    let px = image.get_pixel(source_x, y).0;
                    effective.mark_rgba_raw_ink(px[0], px[1], px[2], px[3]);
                    let [r, g, b, alpha] = px.map(u32::from);
                    let luminance = (299 * r + 587 * g + 114 * b) / 1000;
                    let on_white = (luminance * alpha + 255 * (255 - alpha) + 127) / 255;
                    if on_white < 140
                        && frames::pixel_printable_for_media(
                            profile,
                            tape_width_mm,
                            media_type,
                            width,
                            height,
                            source_x,
                            y,
                        )
                    {
                        let pin = height - 1 - y;
                        col[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                        effective.set_mono_black(x, y);
                        column_has_ink = true;
                    }
                }
                if in_leading_blank {
                    if column_has_ink {
                        in_leading_blank = false;
                    } else {
                        leading_blank += 1;
                    }
                }
            }
        }
    }
    let t_value = clamp_leading_blank(extra_pad + leading_blank, final_width);
    let mut t_command = Vec::with_capacity(8);
    command(&mut t_command, b'T', &t_value.to_le_bytes());
    output[t_offset..t_offset + t_command.len()].copy_from_slice(&t_command);
    output.push(12);
    let label_length_mm = f64::from(final_width) * 25.4 / f64::from(profile.resolution_dpi);
    Ok(precut::EncodedEpsonPage {
        data: output,
        extra_pad,
        effective_lead: extra_pad + leading_blank,
        label_length_mm,
        feed_length_mm: label_length_mm,
        effective_pixels: effective,
    })
}

pub fn plan_pages_with_leading(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    let profile = profile(model)?;
    ensure!(profile.family == EpsonFamily::L5Bt2Ble, "不支持该机型打印");
    let total_pages = options.validate(copies, order.len())?;
    options.validate_model(profile)?;
    let height = printable_height(profile, tape_width_mm)?;
    let max_length = max_length_dots(profile);
    let mut seen = vec![false; pages.len()];
    let mut total_input = 0_usize;
    let mut source_bytes = 0_usize;
    for &index in order {
        let &(width, actual_height, raw_len) = pages.get(index).context("张号无效")?;
        if seen[index] {
            continue;
        }
        seen[index] = true;
        ensure!(
            raw_len > 0 && raw_len <= MAX_PNG_BYTES,
            "PNG 文件须在 8 MB 以内"
        );
        total_input = total_input
            .checked_add(raw_len)
            .context("图像总大小超出上限")?;
        ensure!(total_input <= MAX_INPUT_BYTES, "图像总大小超过 20 MB");
        ensure!((1..=max_length).contains(&width), "图像长度超出范围");
        ensure!(actual_height == height, "图像高度不匹配");
        let len = encoded_page_len(width, height)?;
        source_bytes = source_bytes.checked_add(len).context("打印数据超出上限")?;
        ensure!(source_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
    }
    let group_overhead = build_job_commands(options).len() + PRINT_END.len();
    let head_to_cutter_dots = precut::group_first_head_to_cutter_dots(profile, options, false);
    precut::assemble_planned_job(
        pages,
        order,
        copies,
        total_pages,
        options,
        group_overhead,
        leading_blanks,
        head_to_cutter_dots,
        max_length,
        build_warnings(options),
        |src_idx, extra| encoded_page_len(pages[src_idx].0 + extra, height),
    )
}

pub fn encode_pages(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<EncodedJob> {
    encode_pages_with_media(
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        options.expected_media_type.unwrap_or(0),
    )
}

pub fn encode_pages_with_media(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    media_type: u8,
) -> Result<EncodedJob> {
    encode_pages_with_media_options(
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        media_type,
        false,
    )
}

pub(crate) fn encode_pages_with_media_options(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    media_type: u8,
    capture_previews: bool,
) -> Result<EncodedJob> {
    let profile = profile(model)?;
    ensure!(profile.family == EpsonFamily::L5Bt2Ble, "不支持该机型打印");
    let total_pages = options.validate(copies, pages.len())?;
    options.validate_model(profile)?;
    let job_commands = build_job_commands(options);
    let head_to_cutter_dots = precut::group_first_head_to_cutter_dots(profile, options, false);
    precut::assemble_encoded_job(
        pages,
        copies,
        total_pages,
        options,
        &job_commands,
        head_to_cutter_dots,
        build_warnings(options),
        capture_previews,
        |page, min_lead| encode_page(profile, page, tape_width_mm, options, media_type, min_lead),
    )
}
