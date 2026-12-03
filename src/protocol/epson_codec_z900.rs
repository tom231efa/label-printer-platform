//! Pure bounded PNG -> ESC/LW USB 20-byte-status 360 dpi encoder for `LW-Z900` / `LW-PX900`;
//! no socket or device access.
//!
//! Adapted from `epson_codec_20b_nospeed.rs` to match the official desktop driver wire sequence
//! for the USB-only `esclw_20b_z900` sub-family (`LW-Z900`, `LW-PX900`), which is absent from
//! the mobile SDK:
//! - Job commands emit `JOB_PREFIX`, `C`, `D`, alignment `l([width+5, length+5])`, job-level speed
//!   `s([0])`, and `G` (no `Y`, no `v`).
//! - Page header emits `L` and `T` only (18 bytes; omits `H`, page-level `s`, `X`, `o`).
//! - Raster column header uses 360 dpi resolution bytes `(0x0A, 0x0A)`.
//! - Half-cut is supported via `C`; print speed is fixed; 36 mm die-cut circle/oval/rectangle
//!   (`TR = 96/97/98`) enforce fixed feed lengths and mask outside circle/oval outlines.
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

/// Fixed geometry for `LW-Z900` / `LW-PX900` 36 mm die-cut cartridges (`TR = 96/97/98`).
///
/// The official driver sends a padded raster window (`382×382` for 1" circle, `382×566` for
/// 1"×1.5" oval/rect inside 48-byte / 384-bit columns) that includes ~1 mm bleed on all four
/// sides, while official label editing constrains content to the `25.0×25.0 mm` / `25.0×38.0 mm`
/// printable canvas (`354×354` / `354×538` dots at 360 dpi) centered with 14 dots of padding per
/// side so content never prints outside the physical die-cut label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Z900DieCutSpec {
    pub media_type: u8,
    pub printable_height: u32,
    pub fixed_length_dots: u32,
    pub wire_height_dots: u32,
    pub wire_active_height_dots: u32,
    pub wire_length_dots: u32,
    pub cross_pad_dots: u32,
    pub feed_pad_dots: u32,
    pub label_width_mm: f64,
    pub label_length_mm: f64,
}

/// Resolves 36 mm die-cut specifications for `LW-Z900` / `LW-PX900`.
pub const fn die_cut_spec(tape_width_mm: u8, media_type: u8) -> Option<Z900DieCutSpec> {
    if tape_width_mm != 36 {
        return None;
    }
    match media_type {
        96 => Some(Z900DieCutSpec {
            media_type: 96,
            printable_height: 354,
            fixed_length_dots: 354,
            wire_height_dots: 384,
            wire_active_height_dots: 382,
            wire_length_dots: 382,
            cross_pad_dots: 14,
            feed_pad_dots: 14,
            label_width_mm: 25.4,
            label_length_mm: 25.4,
        }),
        97 => Some(Z900DieCutSpec {
            media_type: 97,
            printable_height: 354,
            fixed_length_dots: 538,
            wire_height_dots: 384,
            wire_active_height_dots: 382,
            wire_length_dots: 566,
            cross_pad_dots: 14,
            feed_pad_dots: 14,
            label_width_mm: 25.4,
            label_length_mm: 38.1,
        }),
        98 => Some(Z900DieCutSpec {
            media_type: 98,
            printable_height: 354,
            fixed_length_dots: 538,
            wire_height_dots: 384,
            wire_active_height_dots: 382,
            wire_length_dots: 566,
            cross_pad_dots: 14,
            feed_pad_dots: 14,
            label_width_mm: 25.4,
            label_length_mm: 38.1,
        }),
        _ => None,
    }
}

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

fn build_job_commands(options: &EpsonOptions) -> Result<Vec<u8>> {
    let mut job_commands = JOB_PREFIX.to_vec();
    command(&mut job_commands, b'C', &options.sdk_cut_parameters());
    command(&mut job_commands, b'D', &[(options.density + 5) as u8]);
    // Official desktop driver unconditionally emits alignment `l([w+5, l+5])`
    // (neutral `(0, 0)` -> `[5, 5]`) followed by job-level speed `s([0])` before `G`.
    let align = frames::encode_die_cut_alignment(
        options.die_cut_width_offset,
        options.die_cut_length_offset,
    )?;
    job_commands.extend_from_slice(&align);
    command(&mut job_commands, b's', &[0]);
    command(&mut job_commands, b'G', &[]);
    Ok(job_commands)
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
    let tape_height = printable_height(profile, tape_width_mm)?;
    let die_cut = die_cut_spec(tape_width_mm, media_type);
    let input_height = die_cut.map_or(tape_height, |spec| spec.printable_height);
    let max_length = max_length_dots(profile);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_length);
    limits.max_image_height = Some(input_height);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    if let Some(spec) = die_cut {
        ensure!(width == spec.fixed_length_dots, "模切标签长度不匹配");
    } else {
        ensure!((1..=max_length).contains(&width), "图像长度超出范围");
    }
    ensure!(actual_height == input_height, "图像高度不匹配");
    let decoded = precut::DecodedPage::from_dynamic(crate::imaging::finish_image_decode(decoder)?);
    let extra_pad = if min_lead_dots > 0 && die_cut.is_none() {
        let existing =
            decoded.leading_blank(profile, tape_width_mm, media_type, options.mirror, true);
        precut::compute_extra_lead_dots(existing, min_lead_dots, width, max_length)?
    } else {
        0
    };
    let (wire_width, wire_height, wire_active_height, feed_pad, cross_pad) =
        if let Some(spec) = die_cut {
            (
                spec.wire_length_dots,
                spec.wire_height_dots,
                spec.wire_active_height_dots,
                spec.feed_pad_dots,
                spec.cross_pad_dots,
            )
        } else {
            (width, tape_height, tape_height, 0, 0)
        };
    let final_wire_width = wire_width + extra_pad;
    let stride = wire_height.div_ceil(8) as usize;
    let [v_res, h_res] = profile.raster_vh;
    let mut output = Vec::with_capacity(encoded_page_len(final_wire_width, wire_height)?);
    command(&mut output, b'L', &final_wire_width.to_le_bytes());
    let t_offset = output.len();
    command(&mut output, b'T', &[0, 0]);
    precut::write_leading_blank_columns(
        &mut output,
        extra_pad,
        profile.raster_vh,
        wire_height,
        stride,
    );
    let mut leading_blank = 0_u32;
    let mut in_leading_blank = true;
    let mut effective = EffectivePixelBuffer::new_mono(width, input_height);
    match decoded {
        precut::DecodedPage::Luma(gray) => {
            let raw = gray.as_raw();
            let row_stride = width as usize;
            for wire_x in 0..wire_width {
                output.extend_from_slice(&[
                    0x1b,
                    b'.',
                    0,
                    v_res,
                    h_res,
                    1,
                    wire_height as u8,
                    (wire_height >> 8) as u8,
                ]);
                let start = output.len();
                output.resize(start + stride, 0);
                let col = &mut output[start..start + stride];
                let mut column_has_ink = false;
                if wire_x >= feed_pad && wire_x < feed_pad + width {
                    let png_x = wire_x - feed_pad;
                    let source_x = if options.mirror {
                        width - 1 - png_x
                    } else {
                        png_x
                    } as usize;
                    for y in 0..input_height {
                        let v = raw[y as usize * row_stride + source_x];
                        if v < 255 {
                            effective.mark_raw_ink();
                            if v < 140
                                && frames::pixel_printable_for_media(
                                    profile,
                                    tape_width_mm,
                                    media_type,
                                    width,
                                    input_height,
                                    source_x as u32,
                                    y,
                                )
                            {
                                let pin = wire_active_height - 1 - (cross_pad + y);
                                col[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                                effective.set_mono_black(png_x, y);
                                column_has_ink = true;
                            }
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
            for wire_x in 0..wire_width {
                output.extend_from_slice(&[
                    0x1b,
                    b'.',
                    0,
                    v_res,
                    h_res,
                    1,
                    wire_height as u8,
                    (wire_height >> 8) as u8,
                ]);
                let start = output.len();
                output.resize(start + stride, 0);
                let col = &mut output[start..start + stride];
                let mut column_has_ink = false;
                if wire_x >= feed_pad && wire_x < feed_pad + width {
                    let png_x = wire_x - feed_pad;
                    let source_x = if options.mirror {
                        width - 1 - png_x
                    } else {
                        png_x
                    };
                    for y in 0..input_height {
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
                                input_height,
                                source_x,
                                y,
                            )
                        {
                            let pin = wire_active_height - 1 - (cross_pad + y);
                            col[(pin / 8) as usize] |= 0x80 >> (pin % 8);
                            effective.set_mono_black(png_x, y);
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
    }
    let t_value = clamp_leading_blank(extra_pad + leading_blank, final_wire_width);
    let mut t_command = Vec::with_capacity(8);
    command(&mut t_command, b'T', &t_value.to_le_bytes());
    output[t_offset..t_offset + t_command.len()].copy_from_slice(&t_command);
    output.push(12);
    let label_length_mm = die_cut.map_or_else(
        || f64::from(final_wire_width) * 25.4 / f64::from(profile.resolution_dpi),
        |spec| spec.label_length_mm,
    );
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
    plan_pages_with_media_and_leading(
        model,
        pages,
        order,
        tape_width_mm,
        copies,
        options,
        options.expected_media_type.unwrap_or(0),
        leading_blanks,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn plan_pages_with_media_and_leading(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    media_type: u8,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    let profile = profile(model)?;
    ensure!(
        profile.family == EpsonFamily::Usb20bZ900,
        "不支持该机型打印"
    );
    let total_pages = options.validate(copies, order.len())?;
    options.validate_model(profile)?;
    let tape_height = printable_height(profile, tape_width_mm)?;
    let die_cut = die_cut_spec(tape_width_mm, media_type);
    if die_cut.is_some() {
        ensure!(options.pre_print_cut, "模切耗材不支持关闭打印前裁切");
    }
    let input_height = die_cut.map_or(tape_height, |spec| spec.printable_height);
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
        let (wire_width, wire_height) = if let Some(spec) = die_cut {
            ensure!(width == spec.fixed_length_dots, "模切标签长度不匹配");
            (spec.wire_length_dots, spec.wire_height_dots)
        } else {
            ensure!((1..=max_length).contains(&width), "图像长度超出范围");
            (width, tape_height)
        };
        ensure!(actual_height == input_height, "图像高度不匹配");
        let len = encoded_page_len(wire_width, wire_height)?;
        source_bytes = source_bytes.checked_add(len).context("打印数据超出上限")?;
        ensure!(source_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
    }
    let group_overhead = build_job_commands(options)?.len() + PRINT_END.len();
    let head_to_cutter_dots =
        precut::group_first_head_to_cutter_dots(profile, options, die_cut.is_some());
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
        |src_idx, extra| {
            let (wire_width, wire_height) = if let Some(spec) = die_cut {
                (spec.wire_length_dots, spec.wire_height_dots)
            } else {
                (pages[src_idx].0 + extra, tape_height)
            };
            encoded_page_len(wire_width, wire_height)
        },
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
    ensure!(
        profile.family == EpsonFamily::Usb20bZ900,
        "不支持该机型打印"
    );
    let total_pages = options.validate(copies, pages.len())?;
    options.validate_model(profile)?;
    let die_cut = die_cut_spec(tape_width_mm, media_type);
    if die_cut.is_some() {
        ensure!(options.pre_print_cut, "模切耗材不支持关闭打印前裁切");
    }
    let job_commands = build_job_commands(options)?;
    let head_to_cutter_dots =
        precut::group_first_head_to_cutter_dots(profile, options, die_cut.is_some());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::epson::{self, options::EpsonOptions};
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn test_png(width: u32, height: u32, pts: &[(u32, u32)]) -> Vec<u8> {
        let mut img = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
        for &(x, y) in pts {
            img.put_pixel(x, y, Rgba([0, 0, 0, 255]));
        }
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn z900_die_cut_enforces_fixed_length_alignment_and_outline_mask() {
        for (tr, expected_len, wire_len, masked_corner) in [
            (96u8, 354u32, 382u32, true),
            (97, 538, 566, true),
            (98, 538, 566, false),
        ] {
            let mut status_bytes = [0u8; 20];
            status_bytes[0] = 20;
            status_bytes[3] = 6; // 36 mm
            status_bytes[4] = tr;
            let st = epson::parse_status_20_78("LW-Z900", &status_bytes).unwrap();
            st.validate_ready(36).unwrap();
            assert!(
                st.validate_ready_with_options(
                    36,
                    &EpsonOptions {
                        half_cut: true,
                        ..Default::default()
                    }
                )
                .is_err()
            );
            let opts = EpsonOptions {
                die_cut_width_offset: -2,
                die_cut_length_offset: 3,
                ..Default::default()
            };
            let img = test_png(expected_len, 354, &[(0, 0), (expected_len / 2, 177)]);
            let wire =
                epson::encode_pages_with_status("LW-Z900", &[&img], 36, 1, &opts, &st).unwrap();
            let plan = epson::options::plan_pages_with_status(
                "LW-Z900",
                &[(expected_len, 354, img.len())],
                &[0],
                36,
                1,
                &opts,
                &st,
            )
            .unwrap();
            assert_eq!(plan.encoded_bytes, wire.encoded_bytes);
            let align = frames::encode_die_cut_alignment(-2, 3).unwrap();
            assert!(wire.groups[0].data.windows(8).any(|w| w == align));
            // Wire L command sends official padded raster length (382 / 566 dots).
            let mut l_cmd = Vec::new();
            command(&mut l_cmd, b'L', &wire_len.to_le_bytes());
            assert!(
                wire.groups[0].data.windows(l_cmd.len()).any(|w| w == l_cmd),
                "TR={tr} wire L must match {wire_len}"
            );
            // Wire raster columns keep 384-bit (48B) headers with 14 blank bleed columns each end.
            let col_hdr = [0x1b, b'.', 0, 0x0a, 0x0a, 1, 0x80, 0x01];
            let first_pos = wire.groups[0]
                .data
                .windows(8)
                .position(|w| w == col_hdr)
                .unwrap();
            let col_stride = 8 + 48;
            let col_at = |idx: usize| {
                &wire.groups[0].data
                    [first_pos + idx * col_stride + 8..first_pos + idx * col_stride + 56]
            };
            for bleed_idx in (0..14).chain((wire_len as usize - 14)..(wire_len as usize)) {
                assert!(
                    col_at(bleed_idx).iter().all(|&b| b == 0),
                    "TR={tr} bleed column {bleed_idx} must stay blank"
                );
            }
            // First canvas column (wire x = 14) masks corner (0,0) on circle/oval, keeps it on rect.
            let first_canvas_col = col_at(14);
            assert_eq!(
                first_canvas_col.iter().any(|&b| b != 0),
                !masked_corner,
                "TR={tr}"
            );
            // Center pixel lands inside centered window and never sets the 2 trailing unused bits.
            let center_col = col_at(14 + (expected_len / 2) as usize);
            assert!(center_col.iter().any(|&b| b != 0), "TR={tr} center ink");
            assert_eq!(center_col[47] & 0x03, 0, "TR={tr} trailing 2 bits unused");

            let bad_len = test_png(expected_len + 1, 354, &[]);
            assert!(
                epson::encode_pages_with_status("LW-Z900", &[&bad_len], 36, 1, &opts, &st).is_err()
            );
            let bad_h = test_png(expected_len, 384, &[]);
            assert!(
                epson::encode_pages_with_status("LW-Z900", &[&bad_h], 36, 1, &opts, &st).is_err()
            );
        }
    }
}
