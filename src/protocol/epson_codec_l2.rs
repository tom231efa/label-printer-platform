//! Pure bounded PNG -> ESC/LW Command Level 2 wide-format encoder; no socket or device access.
//!
//! Adapted from `epson_codec.rs` for the `esclw_l2_pro100_12b` sub-family (`Pro100`,
//! `PEARLabel 400iXL`).
//!
//! Differences from Level 3 / Level 4 (per 官方驱动行为 and LW-Print SDK Command Level 2):
//! - Supports 300 dpi continuous tape widths 24 mm (188 dots), 50 mm (496 dots) and 100 mm
//!   (1088 dots, 136 bytes per column), shrink tubes (`TR = 82`, 24/50 mm), 100 mm pre-cut
//!   (`PRO_OPT & 0x80`, 90×45 mm), and die-cut labels 1–5 (`TR = 84..=88`).
//! - Job commands emit `JOB_PREFIX`, `C`, `D`, `G` only (no `Y`, no `v`).
//! - Page header emits `L`, `T`, `W` (printable height dots, u16 LE), `O` (horizontal head offset,
//!   u16 LE centered on the 1280-dot wide head), and `t` (`[TW, TR, IR]` from device status)
//!   for a 43-byte page header (omits `H`, `s`, `X`, `o`).
//! - Half-cut, speed selection, and borderless mode stay unsupported/closed.
use super::super::{JOB_PREFIX, MAX_PNG_BYTES, PRINT_END, max_length_dots, profile};
use super::{
    CutMode, EncodedJob, EpsonOptions, MAX_ENCODED_BYTES, MAX_INPUT_BYTES, PlannedJob, command,
    precut,
};
use crate::models::{Epson, EpsonFamily};
use crate::protocol::page_record::EffectivePixelBuffer;
use anyhow::{Context, Result, bail, ensure};
use image::{ImageDecoder, Limits};

const PAGE_HEADER_BYTES: usize = 43; // L (10) + T (8) + W (8) + O (8) + t (9).

/// Wide-format Command Level 2 print geometry (`W`, `O`, fixed length, physical dimensions).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pro100MediaSpec {
    pub printable_height: u32,
    pub head_offset: u16,
    pub fixed_length_dots: Option<u32>,
    pub label_width_mm: Option<f64>,
    pub label_length_mm: Option<f64>,
    pub cross_margin_mm: f64,
    pub feed_offset_mm: Option<f64>,
    pub is_tube: bool,
    pub is_die_cut: bool,
}

/// Resolves Command Level 2 `(W, O, L)` parameters per 官方驱动行为 and LW-Print SDK Level 2.
pub fn media_spec(
    tape_width_mm: u8,
    media_type: u8,
    pro_opt_precut: bool,
) -> Result<Pro100MediaSpec> {
    let cont = |h, o, cross_margin_mm, is_tube| Pro100MediaSpec {
        printable_height: h,
        head_offset: o,
        fixed_length_dots: None,
        label_width_mm: None,
        label_length_mm: None,
        cross_margin_mm,
        feed_offset_mm: None,
        is_tube,
        is_die_cut: false,
    };
    let die = |h, o, len, w_mm, l_mm| Pro100MediaSpec {
        printable_height: h,
        head_offset: o,
        fixed_length_dots: Some(len),
        label_width_mm: Some(w_mm),
        label_length_mm: Some(l_mm),
        cross_margin_mm: 4.0,
        feed_offset_mm: Some(5.0),
        is_tube: false,
        is_die_cut: true,
    };
    match (tape_width_mm, media_type, pro_opt_precut) {
        (24, 0, false) => Ok(cont(188, 0x0223, 4.0, false)),
        (50, 0, false) => Ok(cont(496, 0x0189, 4.0, false)),
        (100, 0, false) => Ok(cont(1088, 0x0061, 3.9, false)),
        (100, 0, true) => Ok(die(968, 0x009C, 413, 90.0, 45.0)),
        (24, 82, false) => Ok(cont(188, 0x0223, 4.0, true)),
        (50, 82, false) => Ok(cont(472, 0x0195, 5.0, true)),
        (100, 84, _) => Ok(die(1038, 0x0079, 1654, 96.0, 150.0)),
        (100, 85, _) => Ok(die(1038, 0x0079, 768, 96.0, 75.0)),
        (100, 86, _) => Ok(die(1038, 0x0079, 472, 96.0, 50.0)),
        (100, 87, _) => Ok(die(638, 0x0141, 768, 62.0, 75.0)),
        (50 | 100, 88, _) => Ok(die(200, 0x021C, 472, 25.0, 50.0)),
        (24 | 50 | 100, _, _) => bail!("当前耗材规格不受支持"),
        _ => bail!("仅支持 24/50/100 mm 带宽"),
    }
}

fn plain_png(payload: &[u8]) -> Result<()> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_PNG_BYTES,
        "PNG 文件须在 8 MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)
}

pub(crate) fn tape_width_code(tape_width_mm: u8) -> Result<u8> {
    match tape_width_mm {
        24 => Ok(0x22),
        50 => Ok(0x21),
        100 => Ok(0x23),
        _ => bail!("仅支持 24/50/100 mm 带宽"),
    }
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

#[allow(clippy::too_many_arguments)]
fn encode_page(
    profile: &Epson,
    payload: &[u8],
    tape_width_mm: u8,
    options: &EpsonOptions,
    tape_kind: u8,
    ink_ribbon: u8,
    pro_opt_precut: bool,
    min_lead_dots: u32,
) -> Result<precut::EncodedEpsonPage> {
    plain_png(payload)?;
    let spec = media_spec(tape_width_mm, tape_kind, pro_opt_precut)?;
    let height = spec.printable_height;
    let tw = tape_width_code(tape_width_mm)?;
    let offset = spec.head_offset;
    let max_length = max_length_dots(profile);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_length);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    if let Some(fixed) = spec.fixed_length_dots {
        ensure!(width == fixed, "模切标签长度不匹配");
    } else {
        ensure!((1..=max_length).contains(&width), "图像长度超出范围");
    }
    ensure!(actual_height == height, "图像高度不匹配");
    let decoded = precut::DecodedPage::from_dynamic(crate::imaging::finish_image_decode(decoder)?);
    let extra_pad = if min_lead_dots > 0 && spec.fixed_length_dots.is_none() {
        let existing =
            decoded.leading_blank(profile, tape_width_mm, tape_kind, options.mirror, false);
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
    command(&mut output, b'W', &(height as u16).to_le_bytes());
    command(&mut output, b'O', &offset.to_le_bytes());
    command(&mut output, b't', &[tw, tape_kind, ink_ribbon]);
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
                        if v < 140 {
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
                    if on_white < 140 {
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
    let label_length_mm = spec
        .label_length_mm
        .unwrap_or_else(|| f64::from(final_width) * 25.4 / f64::from(profile.resolution_dpi));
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
        false,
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
    tape_kind: u8,
    pro_opt_precut: bool,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    let profile = profile(model)?;
    ensure!(
        profile.family == EpsonFamily::L2Pro100_12b,
        "不支持该机型打印"
    );
    let total_pages = options.validate(copies, order.len())?;
    options.validate_model(profile)?;
    let _ = tape_width_code(tape_width_mm)?;
    let spec = media_spec(tape_width_mm, tape_kind, pro_opt_precut)?;
    if spec.fixed_length_dots.is_some() {
        ensure!(options.pre_print_cut, "模切耗材不支持关闭打印前裁切");
    }
    let height = spec.printable_height;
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
        if let Some(fixed) = spec.fixed_length_dots {
            ensure!(width == fixed, "模切标签长度不匹配");
        } else {
            ensure!((1..=max_length).contains(&width), "图像长度超出范围");
        }
        ensure!(actual_height == height, "图像高度不匹配");
        let len = encoded_page_len(width, height)?;
        source_bytes = source_bytes.checked_add(len).context("打印数据超出上限")?;
        ensure!(source_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
    }
    let group_overhead = build_job_commands(options).len() + PRINT_END.len();
    let head_to_cutter_dots =
        precut::group_first_head_to_cutter_dots(profile, options, spec.fixed_length_dots.is_some());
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

/// Encodes Command Level 2 pages with explicit `(TR, IR, pro_opt_precut)` status bytes.
#[allow(clippy::too_many_arguments)]
pub fn encode_pages_with_media(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    tape_kind: u8,
    ink_ribbon: u8,
    pro_opt_precut: bool,
) -> Result<EncodedJob> {
    encode_pages_with_media_options(
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        tape_kind,
        ink_ribbon,
        pro_opt_precut,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_pages_with_media_options(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    tape_kind: u8,
    ink_ribbon: u8,
    pro_opt_precut: bool,
    capture_previews: bool,
) -> Result<EncodedJob> {
    let profile = profile(model)?;
    ensure!(
        profile.family == EpsonFamily::L2Pro100_12b,
        "不支持该机型打印"
    );
    let total_pages = options.validate(copies, pages.len())?;
    options.validate_model(profile)?;
    let spec = media_spec(tape_width_mm, tape_kind, pro_opt_precut)?;
    if spec.fixed_length_dots.is_some() {
        ensure!(options.pre_print_cut, "模切耗材不支持关闭打印前裁切");
    }
    let job_commands = build_job_commands(options);
    let head_to_cutter_dots =
        precut::group_first_head_to_cutter_dots(profile, options, spec.fixed_length_dots.is_some());
    precut::assemble_encoded_job(
        pages,
        copies,
        total_pages,
        options,
        &job_commands,
        head_to_cutter_dots,
        build_warnings(options),
        capture_previews,
        |page, min_lead| {
            encode_page(
                profile,
                page,
                tape_width_mm,
                options,
                tape_kind,
                ink_ribbon,
                pro_opt_precut,
                min_lead,
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::epson::{self, options::EpsonOptions};
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn test_png(width: u32, height: u32) -> Vec<u8> {
        let mut img = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
        img.put_pixel(0, height - 1, Rgba([0, 0, 0, 255]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn frame(op: u8, params: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        command(&mut out, op, params);
        out
    }

    #[test]
    fn pro100_precut_shrink_tube_and_die_cut_encode_exact_w_o_l_and_match_planner() {
        type ProCase = (u8, u8, u8, u8, u32, u16, Option<u32>);
        let cases: &[ProCase] = &[
            (0x23, 100, 0, 0x80, 968, 0x009C, Some(413)),
            (0x22, 24, 82, 0x00, 188, 0x0223, None),
            (0x21, 50, 82, 0x00, 472, 0x0195, None),
            (0x23, 100, 84, 0x00, 1038, 0x0079, Some(1654)),
            (0x23, 100, 85, 0x00, 1038, 0x0079, Some(768)),
            (0x23, 100, 86, 0x00, 1038, 0x0079, Some(472)),
            (0x23, 100, 87, 0x00, 638, 0x0141, Some(768)),
            (0x21, 50, 88, 0x00, 200, 0x021C, Some(472)),
        ];
        for &(tw, mm, tr, pro_opt, w_dots, o_dots, fixed_l) in cases {
            let st = epson::parse_status_12b(
                "Pro100",
                &[12, 0, 0, tw, tr, 0, 0, 0, pro_opt, 0x05, 0, 0],
            )
            .unwrap();
            st.validate_ready(mm).unwrap();
            let len = fixed_l.unwrap_or(16);
            let img = test_png(len, w_dots);
            let opts = EpsonOptions::default();
            let wire =
                epson::encode_pages_with_status("Pro100", &[&img], mm, 1, &opts, &st).unwrap();
            let plan = epson::options::plan_pages_with_status(
                "Pro100",
                &[(len, w_dots, img.len())],
                &[0],
                mm,
                1,
                &opts,
                &st,
            )
            .unwrap();
            assert_eq!(plan.encoded_bytes, wire.encoded_bytes);
            let data = &wire.groups[0].data;
            let w_f = frame(b'W', &(w_dots as u16).to_le_bytes());
            let o_f = frame(b'O', &o_dots.to_le_bytes());
            let t_f = frame(b't', &[tw, tr, 0x05]);
            assert!(data.windows(w_f.len()).any(|w| w == w_f));
            assert!(data.windows(o_f.len()).any(|w| w == o_f));
            assert!(data.windows(t_f.len()).any(|w| w == t_f));
            if let Some(l) = fixed_l {
                let bad = test_png(l + 1, w_dots);
                assert!(
                    epson::encode_pages_with_status("Pro100", &[&bad], mm, 1, &opts, &st).is_err()
                );
            }
        }
    }
}
