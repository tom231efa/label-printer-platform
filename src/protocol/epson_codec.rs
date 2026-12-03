//! Pure bounded PNG -> SDK raster conversion; no device access or vendor execution.
use super::super::{
    EpsonStatus, JOB_PREFIX, MAX_PNG_BYTES, PRINT_END, frames, max_length_dots, printable_height,
    profile,
};
use super::{
    CutMode, EncodedJob, EpsonOptions, MAX_ENCODED_BYTES, MAX_INPUT_BYTES, command, precut,
};
use crate::models::{Epson, EpsonFamily};
use crate::protocol::page_record::EffectivePixelBuffer;
use anyhow::{Context, Result, ensure};
use image::{ImageDecoder, Limits};

/// Fixed wire scanline height (dots at 300 dpi = 50.2 mm) used for big-roll die-cut (`TR = 151`).
pub const BIG_ROLL_WIRE_HEIGHT: u32 = 592;

/// Big-roll die-cut specification (`TR = 151`, `BTK = 100..=105`) on `LW-Z5000` / `LW-Z5010`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BigRollDieCutSpec {
    pub btk: u16,
    pub wire_height: u32,
    pub printable_height: u32,
    pub pin_offset: u32,
    pub fixed_length_dots: u32,
    pub label_width_mm: f64,
    pub label_length_mm: f64,
    /// Printable white-zone height across the `cross` axis for self-laminating die-cuts; `None` for shrink tubes.
    pub white_cross_mm: Option<f64>,
    pub each_label_cut_allowed: bool,
}

/// Resolves big-roll die-cut geometry from `BTK` (status bytes 59..61) per 官方驱动行为.
pub const fn big_roll_die_cut_spec(btk: u16) -> Option<BigRollDieCutSpec> {
    match btk {
        100 => Some(BigRollDieCutSpec {
            btk: 100,
            wire_height: BIG_ROLL_WIRE_HEIGHT,
            printable_height: 52,
            pin_offset: 440,
            fixed_length_dots: 128,
            label_width_mm: 19.0,
            label_length_mm: 12.7,
            white_cross_mm: Some(4.3),
            each_label_cut_allowed: false,
        }),
        101 => Some(BigRollDieCutSpec {
            btk: 101,
            wire_height: BIG_ROLL_WIRE_HEIGHT,
            printable_height: 126,
            pin_offset: 341,
            fixed_length_dots: 128,
            label_width_mm: 38.1,
            label_length_mm: 12.7,
            white_cross_mm: Some(10.7),
            each_label_cut_allowed: false,
        }),
        102 => Some(BigRollDieCutSpec {
            btk: 102,
            wire_height: BIG_ROLL_WIRE_HEIGHT,
            printable_height: 126,
            pin_offset: 341,
            fixed_length_dots: 273,
            label_width_mm: 38.1,
            label_length_mm: 25.4,
            white_cross_mm: Some(10.7),
            each_label_cut_allowed: true,
        }),
        103 => Some(BigRollDieCutSpec {
            btk: 103,
            wire_height: BIG_ROLL_WIRE_HEIGHT,
            printable_height: 126,
            pin_offset: 341,
            fixed_length_dots: 417,
            label_width_mm: 38.1,
            label_length_mm: 38.1,
            white_cross_mm: Some(10.7),
            each_label_cut_allowed: true,
        }),
        104 => Some(BigRollDieCutSpec {
            btk: 104,
            wire_height: BIG_ROLL_WIRE_HEIGHT,
            printable_height: 288,
            pin_offset: 164,
            fixed_length_dots: 59,
            label_width_mm: 26.0,
            label_length_mm: 10.0,
            white_cross_mm: None,
            each_label_cut_allowed: true,
        }),
        105 => Some(BigRollDieCutSpec {
            btk: 105,
            wire_height: BIG_ROLL_WIRE_HEIGHT,
            printable_height: 407,
            pin_offset: 98,
            fixed_length_dots: 112,
            label_width_mm: 36.0,
            label_length_mm: 11.0,
            white_cross_mm: None,
            each_label_cut_allowed: true,
        }),
        _ => None,
    }
}

/// Extracts the big-roll die-cut spec when `status` reports `TR = 151` with a known `BTK` on 50 mm big roll.
pub fn big_roll_spec_from_status(status: &EpsonStatus) -> Option<BigRollDieCutSpec> {
    if !status.is_big_roll || status.media_type != 151 || status.media_width_mm != Some(50) {
        return None;
    }
    let btk = status
        .raw_fields
        .get("BTK")
        .copied()
        .and_then(|v| u16::try_from(v).ok())?;
    big_roll_die_cut_spec(btk)
}

/// Validated raster size, cut plan, and warnings computed without materializing page buffers.
#[derive(Debug)]
pub struct PlannedJob {
    pub encoded_bytes: usize,
    pub cut_after: Vec<bool>,
    pub half_cut_after: Vec<Option<bool>>,
    /// Extra leading all-white columns prepended to each output page when `pre_print_cut` is off.
    pub leading_pad_dots: Vec<u32>,
    /// Whether the firmware will perform a pre-print leading-tape cut before each output page.
    pub pre_print_cut_before: Vec<bool>,
    pub warnings: Vec<String>,
}

fn plain_png(payload: &[u8]) -> Result<()> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_PNG_BYTES,
        "PNG 文件须在 8 MB 以内"
    );
    crate::native_pool::validate_plain_png(payload)
}

fn encoded_page_len(profile: &Epson, width: u32, height: u32) -> Result<usize> {
    let stride = height.div_ceil(8) as usize;
    let header_bytes: usize = if profile.command_level == 4 { 47 } else { 32 };
    let raster = (width as usize)
        .checked_mul(stride + 8)
        .context("打印数据超出上限")?;
    header_bytes
        .checked_add(raster)
        .and_then(|n| n.checked_add(1))
        .context("打印数据超出上限")
}

fn build_job_commands(
    profile: &Epson,
    options: &EpsonOptions,
    emit_die_cut_align: bool,
) -> Result<Vec<u8>> {
    let mut job_commands = JOB_PREFIX.to_vec();
    command(&mut job_commands, b'C', &options.sdk_cut_parameters());
    if profile.drop_stop {
        // Job command Y (Drop stop / "智能感应裁切") is emitted right after C on every job.
        // Drop stop is also a front-panel setting (LW-Z5000 User's Guide p.19), so send both
        // Y=0 and Y=1 explicitly to prevent an earlier job or panel setting from leaking.
        command(&mut job_commands, b'Y', &[u8::from(options.drop_stop)]);
    }
    if profile.half_cut_error_detection {
        // Job command v (half-cut error / full-cut detection).
        // Send both values explicitly so a previous group's setting cannot leak.
        command(
            &mut job_commands,
            b'v',
            &[u8::from(options.half_cut_error_detection)],
        );
    }
    command(&mut job_commands, b'D', &[(options.density + 5) as u8]);
    if profile.family == EpsonFamily::L4_78b
        && (emit_die_cut_align
            || options.die_cut_width_offset != 0
            || options.die_cut_length_offset != 0)
    {
        // Official driver emits die-cut alignment `l` right after `D` and before `G`.
        let align = frames::encode_die_cut_alignment(
            options.die_cut_width_offset,
            options.die_cut_length_offset,
        )?;
        job_commands.extend_from_slice(&align);
    }
    command(&mut job_commands, b'G', &[]);
    Ok(job_commands)
}

fn build_warnings(options: &EpsonOptions) -> Vec<String> {
    let mut warnings = Vec::new();
    if options.cut_mode == CutMode::EveryN {
        warnings.push("间隔切割会在分组间额外走纸".into());
    }
    if options.drop_stop {
        warnings.push("每裁切一张将暂停等待取下标签".into());
    }
    warnings
}

fn encode_page(
    profile: &Epson,
    payload: &[u8],
    tape_width_mm: u8,
    options: &EpsonOptions,
    media_type: u8,
    big_roll_spec: Option<BigRollDieCutSpec>,
    min_lead_dots: u32,
) -> Result<precut::EncodedEpsonPage> {
    plain_png(payload)?;
    let (input_height, wire_height, pin_offset, fixed_length) = if let Some(spec) = big_roll_spec {
        (
            spec.printable_height,
            spec.wire_height,
            spec.pin_offset,
            Some(spec.fixed_length_dots),
        )
    } else {
        let h = printable_height(profile, tape_width_mm)?;
        (h, h, 0, None)
    };
    let max_length = max_length_dots(profile);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max_length);
    limits.max_image_height = Some(input_height);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let decoder = crate::imaging::open_png_decoder(payload, limits)?;
    let (width, actual_height) = decoder.dimensions();
    if let Some(expected_len) = fixed_length {
        ensure!(width == expected_len, "模切标签长度不匹配");
    } else {
        ensure!((1..=max_length).contains(&width), "图像长度超出范围");
    }
    ensure!(actual_height == input_height, "图像高度不匹配");
    let decoded = precut::DecodedPage::from_dynamic(crate::imaging::finish_image_decode(decoder)?);
    let extra_pad = if min_lead_dots > 0 && fixed_length.is_none() {
        let existing =
            decoded.leading_blank(profile, tape_width_mm, media_type, options.mirror, true);
        precut::compute_extra_lead_dots(existing, min_lead_dots, width, max_length)?
    } else {
        0
    };
    let final_width = width + extra_pad;
    let stride = wire_height.div_ceil(8) as usize;
    let mut output = Vec::with_capacity(encoded_page_len(profile, final_width, wire_height)?);
    command(&mut output, b'L', &final_width.to_le_bytes());
    // Matches the vendor driver: T is the number of leading all-white columns in send order.
    // Reserve T here and patch once columns are encoded.
    let t_offset = output.len();
    command(&mut output, b'T', &[0, 0]);
    // Official software behavior: Command Levels 3 and 4 send the fixed H and the speed s.
    command(&mut output, b'H', &[5]);
    command(&mut output, b's', &[options.speed.wire_value()]);
    if profile.command_level == 4 {
        command(&mut output, b'X', &[u8::from(options.half_cut_continuous)]);
        // Priority print setting 'y' is deliberately not exposed: cartridge-rule override semantics unverified.
        command(&mut output, b'o', &[0, 0]); // Image path; QR/barcodes are already rasterized.
    }
    precut::write_leading_blank_columns(&mut output, extra_pad, [0, 0], wire_height, stride);
    let mut leading_blank = 0_u32;
    let mut in_leading_blank = true;
    let mut effective = EffectivePixelBuffer::new_mono(width, input_height);
    match decoded {
        precut::DecodedPage::Luma(gray) => {
            let raw = gray.as_raw();
            let row_stride = width as usize;
            for x in 0..width {
                output.extend_from_slice(&[
                    0x1b,
                    b'.',
                    0,
                    0,
                    0,
                    1,
                    wire_height as u8,
                    (wire_height >> 8) as u8,
                ]);
                let start = output.len();
                output.resize(start + stride, 0);
                let col = &mut output[start..start + stride];
                let source_x = if options.mirror { width - 1 - x } else { x } as usize;
                let mut column_has_ink = false;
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
                            let pin = (input_height - 1 - y) + pin_offset;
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
                    0,
                    0,
                    1,
                    wire_height as u8,
                    (wire_height >> 8) as u8,
                ]);
                let start = output.len();
                output.resize(start + stride, 0);
                let col = &mut output[start..start + stride];
                let source_x = if options.mirror { width - 1 - x } else { x };
                let mut column_has_ink = false;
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
                        let pin = (input_height - 1 - y) + pin_offset;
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
    output.push(12); // One FF per page. PrintEnd is emitted only at the native group boundary.
    let label_length_mm = big_roll_spec.map_or_else(
        || f64::from(final_width) * 25.4 / f64::from(profile.resolution_dpi),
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

pub(super) fn clamp_leading_blank(leading_blank: u32, width: u32) -> u16 {
    leading_blank.min(width).min(u32::from(u16::MAX)) as u16
}

/// Validates limits and computes the exact encoded byte count, cut plan, and warnings for
/// already-decoded page metadata `(width, height, source_png_bytes)`, without rasterizing pages.
#[cfg(test)]
pub fn plan_pages(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<PlannedJob> {
    plan_pages_with_leading(model, pages, order, tape_width_mm, copies, options, None)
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
    plan_pages_inner(
        model,
        pages,
        order,
        tape_width_mm,
        copies,
        options,
        None,
        leading_blanks,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn plan_pages_with_status_and_leading(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    status: &EpsonStatus,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    let spec = (profile(model)?.family == EpsonFamily::L4_78b)
        .then(|| big_roll_spec_from_status(status))
        .flatten();
    plan_pages_inner(
        model,
        pages,
        order,
        tape_width_mm,
        copies,
        options,
        spec,
        leading_blanks,
    )
}

#[allow(clippy::too_many_arguments)]
fn plan_pages_inner(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    big_roll_spec: Option<BigRollDieCutSpec>,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    let profile = profile(model)?;
    ensure!(matches!(profile.command_level, 3 | 4), "不支持该机型打印");
    let total_pages = options.validate(copies, order.len())?;
    options.validate_model(profile)?;
    let (input_height, wire_height, fixed_length) = if let Some(spec) = big_roll_spec {
        ensure!(options.pre_print_cut, "模切耗材不支持关闭打印前裁切");
        (
            spec.printable_height,
            spec.wire_height,
            Some(spec.fixed_length_dots),
        )
    } else {
        let h = printable_height(profile, tape_width_mm)?;
        (h, h, None)
    };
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
        if let Some(expected_len) = fixed_length {
            ensure!(width == expected_len, "模切标签长度不匹配");
        } else {
            ensure!((1..=max_length).contains(&width), "图像长度超出范围");
        }
        ensure!(actual_height == input_height, "图像高度不匹配");
        let len = encoded_page_len(profile, width, wire_height)?;
        source_bytes = source_bytes.checked_add(len).context("打印数据超出上限")?;
        ensure!(source_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
    }
    let group_overhead =
        build_job_commands(profile, options, big_roll_spec.is_some())?.len() + PRINT_END.len();
    let head_to_cutter_dots =
        precut::group_first_head_to_cutter_dots(profile, options, fixed_length.is_some());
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
        |src_idx, extra| encoded_page_len(profile, pages[src_idx].0 + extra, wire_height),
    )
}

/// Ordered image pages, collated copies (SDK order A,B,A,B), optional reversed source order.
/// A caller that has already applied copies/collation/reversal passes copies=1 and reverse_order=false.
/// EachLabel/AfterJob/None keep every page in one native print job. EveryN uses bounded AfterJob
/// groups within the caller's single ownership/TCP session, including the final short group.
pub fn encode_pages(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<EncodedJob> {
    encode_pages_options(model, pages, tape_width_mm, copies, options, false)
}

pub(crate) fn encode_pages_options(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    capture_previews: bool,
) -> Result<EncodedJob> {
    encode_pages_inner(
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        options.expected_media_type.unwrap_or(0),
        None,
        capture_previews,
    )
}

pub(crate) fn encode_pages_with_status_options(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    status: &EpsonStatus,
    capture_previews: bool,
) -> Result<EncodedJob> {
    let spec = (profile(model)?.family == EpsonFamily::L4_78b)
        .then(|| big_roll_spec_from_status(status))
        .flatten();
    encode_pages_inner(
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        status.media_type,
        spec,
        capture_previews,
    )
}

#[allow(clippy::too_many_arguments)]
fn encode_pages_inner(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    media_type: u8,
    big_roll_spec: Option<BigRollDieCutSpec>,
    capture_previews: bool,
) -> Result<EncodedJob> {
    let profile = profile(model)?;
    ensure!(matches!(profile.command_level, 3 | 4), "不支持该机型打印");
    let total_pages = options.validate(copies, pages.len())?;
    options.validate_model(profile)?;
    if big_roll_spec.is_some() {
        ensure!(options.pre_print_cut, "模切耗材不支持关闭打印前裁切");
    }
    let job_commands = build_job_commands(profile, options, big_roll_spec.is_some())?;
    let head_to_cutter_dots =
        precut::group_first_head_to_cutter_dots(profile, options, big_roll_spec.is_some());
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
                media_type,
                big_roll_spec,
                min_lead,
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn make_png(width: u32, height: u32, marks: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
        let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
        for &(x, y, pixel) in marks {
            image.put_pixel(x, y, Rgba(pixel));
        }
        let mut output = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(image)
            .write_to(&mut output, ImageFormat::Png)
            .unwrap();
        output.into_inner()
    }

    fn page_l_and_t(encoded: &[u8]) -> (u32, u16) {
        // LW-Z5000 job header: JOB_PREFIX(16) + C(10) + Y(7) + v(7) + D(7) + G(6) = 53 bytes.
        // Page header begins with L (10 bytes: 1B 7B 07 'L' u32_le cksum 7D)
        // followed by T (8 bytes: 1B 7B 05 'T' u16_le cksum 7D).
        assert_eq!(&encoded[53..57], b"\x1b{\x07L");
        let l = u32::from_le_bytes(encoded[57..61].try_into().unwrap());
        assert_eq!(&encoded[63..67], b"\x1b{\x05T");
        let t = u16::from_le_bytes(encoded[67..69].try_into().unwrap());
        let expected_cksum = b'T'.wrapping_add(encoded[67]).wrapping_add(encoded[68]);
        assert_eq!(encoded[69], expected_cksum);
        assert_eq!(encoded[70], b'}');
        (l, t)
    }

    #[test]
    fn page_t_matches_leading_blank_columns_in_send_order() {
        // No leading blank: black dot in column 0 -> T = 0.
        let flush = make_png(10, 240, &[(0, 120, [0, 0, 0, 255])]);
        let plan = encode_pages("LW-Z5000", &[&flush], 24, 1, &EpsonOptions::default()).unwrap();
        assert_eq!(page_l_and_t(&plan.groups[0].data), (10, 0));

        // 4 leading blank columns (including a fully transparent black pixel at x=2 that renders white) -> T = 4.
        let padded = make_png(
            10,
            240,
            &[
                (2, 10, [0, 0, 0, 0]),
                (4, 10, [0, 0, 0, 255]),
                (7, 200, [0, 0, 0, 255]),
            ],
        );
        let plan = encode_pages("LW-Z5000", &[&padded], 24, 1, &EpsonOptions::default()).unwrap();
        assert_eq!(page_l_and_t(&plan.groups[0].data), (10, 4));

        // Mirrored: send order reverses columns 0..10, so x=7 becomes column 2 -> 2 leading blank columns.
        let mirrored = EpsonOptions {
            mirror: true,
            ..EpsonOptions::default()
        };
        let plan = encode_pages("LW-Z5000", &[&padded], 24, 1, &mirrored).unwrap();
        assert_eq!(page_l_and_t(&plan.groups[0].data), (10, 2));

        // Whole page all white -> T = width.
        let blank = make_png(15, 240, &[]);
        let plan = encode_pages("LW-Z5000", &[&blank], 24, 1, &EpsonOptions::default()).unwrap();
        assert_eq!(page_l_and_t(&plan.groups[0].data), (15, 15));

        // Clamp upper bound: min(width, u16::MAX).
        assert_eq!(clamp_leading_blank(100, 50), 50);
        assert_eq!(clamp_leading_blank(70_000, 70_000), u16::MAX);
        assert_eq!(clamp_leading_blank(65_535, 70_000), u16::MAX);
    }

    #[test]
    fn plan_pages_matches_encode_pages_for_level_3_and_4_and_every_n() {
        for (model, width, height, options) in [
            (
                "LW-Z5000",
                24u8,
                240u32,
                EpsonOptions {
                    cut_mode: CutMode::EveryN,
                    cut_every_n: Some(2),
                    ..EpsonOptions::default()
                },
            ),
            ("LW-1000P", 24u8, 288u32, EpsonOptions::default()),
        ] {
            let p1 = make_png(30, height, &[(5, 10, [0, 0, 0, 255])]);
            let p2 = make_png(45, height, &[(10, 20, [0, 0, 0, 255])]);
            let order = vec![0, 1, 0, 1, 0];
            let refs: Vec<&[u8]> = order
                .iter()
                .map(|&i| if i == 0 { p1.as_slice() } else { p2.as_slice() })
                .collect();
            let encoded = encode_pages(model, &refs, width, 1, &options).unwrap();
            let planned = plan_pages(
                model,
                &[(30, height, p1.len()), (45, height, p2.len())],
                &order,
                width,
                1,
                &options,
            )
            .unwrap();
            assert_eq!(planned.encoded_bytes, encoded.encoded_bytes, "{model}");
            assert_eq!(planned.cut_after, encoded.cut_after, "{model}");
            assert_eq!(planned.half_cut_after, encoded.half_cut_after, "{model}");
            assert_eq!(planned.warnings, encoded.warnings, "{model}");
        }
    }
}
