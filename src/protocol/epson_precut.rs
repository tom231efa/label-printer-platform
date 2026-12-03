//! Shared Epson LabelWorks pre-print leading-blank padding and cut-boundary helpers.
//!
//! When `pre_print_cut` is disabled (`false`), official Epson guidance recommends increasing the
//! leading blank margin of the first label in each native job group to at least the model's
//! head-to-cutter distance while keeping the exact 5 official SDK `C` cut command combinations
//! unchanged.
use super::super::{
    EpsonStatus, MAX_PNG_BYTES, PRINT_END, frames, max_length_dots, printable_height, profile,
};
use super::{
    CutMode, EncodedGroup, EncodedJob, EpsonOptions, MAX_ENCODED_BYTES, MAX_INPUT_BYTES,
    PlannedJob, big_roll_spec_from_status, codec_l2, codec_z900,
};
use crate::models::{Epson, EpsonFamily};
use crate::protocol::page_record::{
    EffectivePagePreview, EffectivePixelBuffer, EffectivePixelSummary, EncodedPageRecord,
};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, GrayImage, ImageDecoder, Limits, RgbaImage};
use std::collections::{HashMap, HashSet};

/// Single encoded Epson page together with its effective printed pixels captured in the same pass.
pub(crate) struct EncodedEpsonPage {
    pub data: Vec<u8>,
    pub extra_pad: u32,
    pub effective_lead: u32,
    pub label_length_mm: f64,
    pub feed_length_mm: f64,
    pub effective_pixels: EffectivePixelBuffer,
}

/// Decoded page pixels ready for both leading-blank scanning and raster column encoding without
/// converting non-grayscale inputs to RGBA8 twice.
pub(crate) enum DecodedPage {
    Luma(GrayImage),
    Rgba(RgbaImage),
}

impl DecodedPage {
    pub(crate) fn from_dynamic(decoded: DynamicImage) -> Self {
        match decoded {
            DynamicImage::ImageLuma8(gray) => Self::Luma(gray),
            other => Self::Rgba(other.into_rgba8()),
        }
    }

    /// Counts leading all-white columns in send order (after horizontal `mirror` and optional
    /// per-media printable masking, matching the wire `T` command).
    pub(crate) fn leading_blank(
        &self,
        profile: &Epson,
        tape_width_mm: u8,
        media_type: u8,
        mirror: bool,
        apply_media_mask: bool,
    ) -> u32 {
        match self {
            Self::Luma(gray) => {
                let (width, height) = gray.dimensions();
                let raw = gray.as_raw();
                let row_stride = width as usize;
                let mut leading_blank = 0_u32;
                for x in 0..width {
                    let source_x = if mirror { width - 1 - x } else { x };
                    let mut column_has_ink = false;
                    for y in 0..height {
                        if raw[y as usize * row_stride + source_x as usize] < 140
                            && (!apply_media_mask
                                || frames::pixel_printable_for_media(
                                    profile,
                                    tape_width_mm,
                                    media_type,
                                    width,
                                    height,
                                    source_x,
                                    y,
                                ))
                        {
                            column_has_ink = true;
                            break;
                        }
                    }
                    if column_has_ink {
                        break;
                    }
                    leading_blank += 1;
                }
                leading_blank
            }
            Self::Rgba(image) => {
                let (width, height) = image.dimensions();
                let mut leading_blank = 0_u32;
                for x in 0..width {
                    let source_x = if mirror { width - 1 - x } else { x };
                    let mut column_has_ink = false;
                    for y in 0..height {
                        let [r, g, b, alpha] = image.get_pixel(source_x, y).0.map(u32::from);
                        let luminance = (299 * r + 587 * g + 114 * b) / 1000;
                        let on_white = (luminance * alpha + 255 * (255 - alpha) + 127) / 255;
                        if on_white < 140
                            && (!apply_media_mask
                                || frames::pixel_printable_for_media(
                                    profile,
                                    tape_width_mm,
                                    media_type,
                                    width,
                                    height,
                                    source_x,
                                    y,
                                ))
                        {
                            column_has_ink = true;
                            break;
                        }
                    }
                    if column_has_ink {
                        break;
                    }
                    leading_blank += 1;
                }
                leading_blank
            }
        }
    }
}

/// Whether the loaded or selected media on `profile` has a fixed physical label length (die-cut /
/// pre-cut), where leading blank padding cannot extend the label.
pub fn is_fixed_length_media(
    profile: &Epson,
    width_mm: u8,
    media_type: u8,
    status: Option<&EpsonStatus>,
) -> bool {
    match profile.family {
        EpsonFamily::L4_78b => {
            media_type == 151 || status.and_then(big_roll_spec_from_status).is_some()
        }
        EpsonFamily::Usb20bZ900 => {
            matches!(media_type, 96..=98)
                || codec_z900::die_cut_spec(width_mm, media_type).is_some()
        }
        EpsonFamily::L2Pro100_12b => {
            if matches!(media_type, 84..=88) {
                return true;
            }
            let pro_opt_precut = media_type == 0
                && status
                    .is_some_and(|s| s.raw_fields.get("PRO_OPT").is_some_and(|v| v & 0x80 != 0));
            codec_l2::media_spec(width_mm, media_type, pro_opt_precut)
                .is_ok_and(|spec| spec.fixed_length_dots.is_some())
        }
        _ => false,
    }
}

/// Effective head-to-cutter threshold for pre-print cut evaluation on group-first pages; returns
/// `0` when cutting is disabled or media has a fixed physical length.
pub fn group_first_head_to_cutter_dots(
    profile: &Epson,
    options: &EpsonOptions,
    fixed_length: bool,
) -> u32 {
    if options.cut_mode == CutMode::None || fixed_length {
        0
    } else {
        profile.head_to_cutter_dots()
    }
}

/// Minimum leading blank columns required on the first page of each native print group when
/// `pre_print_cut` is disabled; returns `0` when pre-print cutting is active, cut mode is `None`,
/// or the media has a fixed physical length.
pub fn group_first_min_lead_dots(
    profile: &Epson,
    options: &EpsonOptions,
    fixed_length: bool,
) -> u32 {
    if options.pre_print_cut {
        0
    } else {
        group_first_head_to_cutter_dots(profile, options, fixed_length)
    }
}

/// Whether the firmware will perform a pre-print leading-tape cut before the first page of each
/// native print group.
pub const fn group_first_triggers_pre_print_cut(options: &EpsonOptions) -> bool {
    options.pre_print_cut && !matches!(options.cut_mode, CutMode::None)
}

/// Computes extra leading all-white columns to prepend so total leading blank is at least
/// `min_lead_dots`, ensuring the padded label length remains within `max_length`.
pub(crate) fn compute_extra_lead_dots(
    existing_leading_blank: u32,
    min_lead_dots: u32,
    width: u32,
    max_length: u32,
) -> Result<u32> {
    if min_lead_dots == 0 {
        return Ok(0);
    }
    let extra = min_lead_dots.saturating_sub(existing_leading_blank);
    let padded_width = width.checked_add(extra).context("图像长度超出范围")?;
    ensure!(padded_width <= max_length, "关闭打印前裁切后标签超长");
    Ok(extra)
}

/// Appends `extra_cols` all-white raster columns (`1B 2E 00 <v> <h> 01 <h_lo> <h_hi> 00..`)
/// before the original page columns.
pub(crate) fn write_leading_blank_columns(
    output: &mut Vec<u8>,
    extra_cols: u32,
    raster_vh: [u8; 2],
    wire_height: u32,
    stride: usize,
) {
    if extra_cols == 0 {
        return;
    }
    let [v_res, h_res] = raster_vh;
    let mut blank_col = vec![0_u8; 8 + stride];
    blank_col[0] = 0x1b;
    blank_col[1] = b'.';
    blank_col[3] = v_res;
    blank_col[4] = h_res;
    blank_col[5] = 1;
    blank_col[6] = wire_height as u8;
    blank_col[7] = (wire_height >> 8) as u8;
    for _ in 0..extra_cols {
        output.extend_from_slice(&blank_col);
    }
}

/// Computes per-output-page `leading_pad_dots` and `pre_print_cut_before` vectors across native
/// groups during planning, validating padded lengths against `max_length`.
///
/// `pre_print_cut_before` is only true when `triggers_pre_print_cut`, `head_to_cutter_dots > 0`,
/// and the page's measured send-order leading blank is strictly smaller than `head_to_cutter_dots`.
/// When `leading_blanks` is absent (unknown), firmware action cannot be inferred and stays `false`.
pub(crate) fn plan_group_precut(
    groups: &[&[usize]],
    pages: &[(u32, u32, usize)],
    leading_blanks: Option<&[u32]>,
    head_to_cutter_dots: u32,
    min_lead_dots: u32,
    max_length: u32,
    triggers_pre_print_cut: bool,
) -> Result<(Vec<u32>, Vec<bool>)> {
    let total: usize = groups.iter().map(|g| g.len()).sum();
    let mut pad_dots = Vec::with_capacity(total);
    let mut pre_cut_before = Vec::with_capacity(total);
    for group in groups {
        for (pos, &src_idx) in group.iter().enumerate() {
            let is_first = pos == 0;
            let measured = leading_blanks.and_then(|blanks| blanks.get(src_idx).copied());
            let will_pre_cut = is_first
                && triggers_pre_print_cut
                && head_to_cutter_dots > 0
                && measured.is_some_and(|lead| lead < head_to_cutter_dots);
            pre_cut_before.push(will_pre_cut);
            if is_first && min_lead_dots > 0 {
                let width = pages[src_idx].0;
                let existing = measured.unwrap_or(0);
                let extra = compute_extra_lead_dots(existing, min_lead_dots, width, max_length)?;
                pad_dots.push(extra);
            } else {
                pad_dots.push(0);
            }
        }
    }
    Ok((pad_dots, pre_cut_before))
}

/// Partitions an expanded output order into native print groups (one group except for `EveryN`,
/// which splits into bounded `AfterJob` groups honoring optional continuation `cut_first_group_n`).
pub(crate) fn partition_groups<'a>(
    order: &'a [usize],
    options: &EpsonOptions,
) -> Result<Vec<&'a [usize]>> {
    if options.cut_mode != CutMode::EveryN {
        return Ok(vec![order]);
    }
    let group_size = usize::from(options.cut_every_n.context("缺少间隔切割张数")?);
    let mut groups = Vec::new();
    let rest = if let Some(first) = options.cut_first_group_n {
        let head_len = usize::from(first).min(order.len());
        groups.push(&order[..head_len]);
        &order[head_len..]
    } else {
        order
    };
    groups.extend(rest.chunks(group_size));
    Ok(groups)
}

/// Shared planner assembly across all 6 Epson sub-family codecs. Computes exact `encoded_bytes`,
/// `cut_after`, `half_cut_after`, `leading_pad_dots`, and `pre_print_cut_before` while enforcing
/// `MAX_ENCODED_BYTES` and `max_length`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble_planned_job<F>(
    pages: &[(u32, u32, usize)],
    order: &[usize],
    copies: u16,
    total_pages: usize,
    options: &EpsonOptions,
    group_overhead: usize,
    leading_blanks: Option<&[u32]>,
    head_to_cutter_dots: u32,
    max_length: u32,
    warnings: Vec<String>,
    mut page_encoded_len: F,
) -> Result<PlannedJob>
where
    F: FnMut(usize, u32) -> Result<usize>,
{
    let expanded: Vec<usize> = (0..usize::from(copies))
        .flat_map(|_| {
            let mut indexes = order.to_vec();
            if options.reverse_order {
                indexes.reverse();
            }
            indexes
        })
        .collect();
    let groups = partition_groups(&expanded, options)?;
    let triggers_pre_cut = group_first_triggers_pre_print_cut(options);
    let min_lead_dots = if options.pre_print_cut {
        0
    } else {
        head_to_cutter_dots
    };
    let (leading_pad_dots, pre_print_cut_before) = plan_group_precut(
        &groups,
        pages,
        leading_blanks,
        head_to_cutter_dots,
        min_lead_dots,
        max_length,
        triggers_pre_cut,
    )?;
    let mut encoded_bytes = 0_usize;
    let mut cut_after = Vec::with_capacity(total_pages);
    let mut out_offset = 0_usize;
    for indexes in groups {
        let mut body_bytes = 0_usize;
        for (pos, &src_idx) in indexes.iter().enumerate() {
            let extra = leading_pad_dots[out_offset + pos];
            let page_bytes = page_encoded_len(src_idx, extra)?;
            body_bytes = body_bytes
                .checked_add(page_bytes)
                .context("打印数据超出上限")?;
        }
        out_offset += indexes.len();
        let group_bytes = body_bytes
            .checked_add(group_overhead)
            .context("打印数据超出上限")?;
        encoded_bytes = encoded_bytes
            .checked_add(group_bytes)
            .context("打印数据超出上限")?;
        ensure!(
            encoded_bytes <= MAX_ENCODED_BYTES,
            "打印数据超过 64 MB，请减少张数"
        );
        cut_after.extend((0..indexes.len()).map(|i| match options.cut_mode {
            CutMode::EachLabel => true,
            CutMode::AfterJob | CutMode::EveryN => i + 1 == indexes.len(),
            CutMode::None => false,
        }));
    }
    Ok(PlannedJob {
        encoded_bytes,
        cut_after,
        half_cut_after: vec![if options.half_cut { None } else { Some(false) }; total_pages],
        leading_pad_dots,
        pre_print_cut_before,
        warnings,
    })
}

/// Shared encoder assembly across all 6 Epson sub-family codecs. Caches encoded pages by
/// `(ptr, len, pad_lead)` so a source page reused at both group-start and non-start positions is
/// padded only where the firmware would otherwise pre-print cut.
#[allow(clippy::too_many_arguments)]
pub(crate) fn assemble_encoded_job<F>(
    pages: &[&[u8]],
    copies: u16,
    total_pages: usize,
    options: &EpsonOptions,
    job_commands: &[u8],
    head_to_cutter_dots: u32,
    warnings: Vec<String>,
    capture_previews: bool,
    mut encode_one: F,
) -> Result<EncodedJob>
where
    F: FnMut(&[u8], u32) -> Result<EncodedEpsonPage>,
{
    let mut seen_input: HashSet<(usize, usize)> = HashSet::with_capacity(pages.len());
    let mut total_input = 0_usize;
    for page in pages {
        let identity = (page.as_ptr() as usize, page.len());
        if seen_input.insert(identity) {
            total_input = total_input
                .checked_add(page.len())
                .context("图像总大小超出上限")?;
            ensure!(total_input <= MAX_INPUT_BYTES, "图像总大小超过 20 MB");
        }
    }
    let order: Vec<usize> = (0..usize::from(copies))
        .flat_map(|_| {
            let mut indexes: Vec<usize> = (0..pages.len()).collect();
            if options.reverse_order {
                indexes.reverse();
            }
            indexes
        })
        .collect();
    let groups = partition_groups(&order, options)?;
    let triggers_pre_cut = group_first_triggers_pre_print_cut(options);
    let min_lead_dots = if options.pre_print_cut {
        0
    } else {
        head_to_cutter_dots
    };
    struct CachedEpsonPage {
        data: Vec<u8>,
        extra_pad: u32,
        effective_lead: u32,
        label_length_mm: f64,
        feed_length_mm: f64,
        summary: EffectivePixelSummary,
    }
    let mut cache: HashMap<(usize, usize, bool), usize> = HashMap::new();
    let mut preview_seen: HashSet<(usize, usize)> = HashSet::new();
    let mut source_previews: Vec<EffectivePagePreview> = Vec::new();
    let mut encoded_pages: Vec<CachedEpsonPage> = Vec::new();
    let mut source_bytes = 0_usize;
    let mut encoded_groups = Vec::with_capacity(groups.len());
    let mut encoded_bytes = 0_usize;
    let mut cut_after = Vec::with_capacity(total_pages);
    let mut leading_pad_dots = Vec::with_capacity(total_pages);
    let mut pre_print_cut_before = Vec::with_capacity(total_pages);
    let mut page_records = Vec::with_capacity(total_pages);
    let half_cut_value = if options.half_cut { None } else { Some(false) };
    for indexes in groups {
        let mut group_slots = Vec::with_capacity(indexes.len());
        let mut body_bytes = 0_usize;
        for (pos, &page_idx) in indexes.iter().enumerate() {
            let is_first = pos == 0;
            let pad = is_first && min_lead_dots > 0;
            let page = pages[page_idx];
            let ptr_key = (page.as_ptr() as usize, page.len());
            let key = (ptr_key.0, ptr_key.1, pad);
            let slot = if let Some(&existing) = cache.get(&key) {
                existing
            } else {
                let encoded = encode_one(page, if pad { min_lead_dots } else { 0 })?;
                source_bytes = source_bytes
                    .checked_add(encoded.data.len())
                    .context("打印数据超出上限")?;
                ensure!(source_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
                let summary = encoded.effective_pixels.summary();
                if capture_previews && preview_seen.insert(ptr_key) {
                    source_previews.push(encoded.effective_pixels.into_preview(page_idx, false)?);
                }
                let idx = encoded_pages.len();
                cache.insert(key, idx);
                encoded_pages.push(CachedEpsonPage {
                    data: encoded.data,
                    extra_pad: encoded.extra_pad,
                    effective_lead: encoded.effective_lead,
                    label_length_mm: encoded.label_length_mm,
                    feed_length_mm: encoded.feed_length_mm,
                    summary,
                });
                idx
            };
            let entry = &encoded_pages[slot];
            body_bytes = body_bytes
                .checked_add(entry.data.len())
                .context("打印数据超出上限")?;
            let pre_cut = is_first
                && triggers_pre_cut
                && head_to_cutter_dots > 0
                && entry.effective_lead < head_to_cutter_dots;
            let page_cut = match options.cut_mode {
                CutMode::EachLabel => true,
                CutMode::AfterJob | CutMode::EveryN => pos + 1 == indexes.len(),
                CutMode::None => false,
            };
            leading_pad_dots.push(entry.extra_pad);
            pre_print_cut_before.push(pre_cut);
            cut_after.push(page_cut);
            page_records.push(EncodedPageRecord {
                source_page_index: page_idx,
                pixel_digest: entry.summary.pixel_digest.clone(),
                pixel_format: entry.summary.pixel_format,
                width_dots: entry.summary.width_dots,
                height_dots: entry.summary.height_dots,
                raw_has_ink: entry.summary.raw_has_ink,
                effective_has_ink: entry.summary.effective_has_ink,
                pre_print_cut_before: pre_cut,
                leading_pad_dots: entry.extra_pad,
                cut_after: page_cut,
                half_cut_after: half_cut_value,
                label_length_mm: entry.label_length_mm,
                feed_length_mm: entry.feed_length_mm,
            });
            group_slots.push(slot);
        }
        let group_bytes = body_bytes
            .checked_add(job_commands.len() + PRINT_END.len())
            .context("打印数据超出上限")?;
        encoded_bytes = encoded_bytes
            .checked_add(group_bytes)
            .context("打印数据超出上限")?;
        ensure!(
            encoded_bytes <= MAX_ENCODED_BYTES,
            "打印数据超过 64 MB，请减少张数"
        );
        let mut data = Vec::with_capacity(group_bytes);
        data.extend_from_slice(job_commands);
        for slot in group_slots {
            data.extend_from_slice(&encoded_pages[slot].data);
        }
        data.extend_from_slice(PRINT_END);
        encoded_groups.push(EncodedGroup {
            data,
            expected_pages: indexes.len() as u16,
            page_indices: indexes.to_vec(),
        });
    }
    Ok(EncodedJob {
        groups: encoded_groups,
        total_pages: total_pages as u16,
        encoded_bytes,
        cut_after,
        half_cut_after: vec![half_cut_value; total_pages],
        half_cut_requested: options.half_cut,
        leading_pad_dots,
        pre_print_cut_before,
        page_records,
        source_previews,
        warnings,
    })
}

/// Measures existing leading blank columns in send order for each source PNG so `plan_pages` can
/// match `encode_pages` byte-for-byte when `pre_print_cut` is disabled.
pub fn measure_pages_leading_blanks(
    model: &str,
    pages: &[Vec<u8>],
    tape_width_mm: u8,
    options: &EpsonOptions,
    status: Option<&EpsonStatus>,
) -> Result<Vec<u32>> {
    let device = profile(model)?;
    let media_type = status
        .map(|s| s.media_type)
        .or(options.expected_media_type)
        .unwrap_or(0);
    let apply_media_mask = device.family != EpsonFamily::L2Pro100_12b;
    let height = if device.family == EpsonFamily::L2Pro100_12b {
        let pro_opt_precut = media_type == 0
            && status.is_some_and(|s| s.raw_fields.get("PRO_OPT").is_some_and(|v| v & 0x80 != 0));
        codec_l2::media_spec(tape_width_mm, media_type, pro_opt_precut)?.printable_height
    } else {
        printable_height(device, tape_width_mm)?
    };
    let max_length = max_length_dots(device);
    let mut blanks = Vec::with_capacity(pages.len());
    for payload in pages {
        ensure!(
            !payload.is_empty() && payload.len() <= MAX_PNG_BYTES,
            "PNG 文件须在 8 MB 以内"
        );
        crate::native_pool::validate_plain_png(payload)?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(max_length);
        limits.max_image_height = Some(height);
        limits.max_alloc = Some(64 * 1024 * 1024);
        let decoder = crate::imaging::open_png_decoder(payload, limits)?;
        let (w, h) = decoder.dimensions();
        ensure!((1..=max_length).contains(&w), "图像长度超出范围");
        ensure!(h == height, "图像高度不匹配");
        let decoded = DecodedPage::from_dynamic(crate::imaging::finish_image_decode(decoder)?);
        blanks.push(decoded.leading_blank(
            device,
            tape_width_mm,
            media_type,
            options.mirror,
            apply_media_mask,
        ));
    }
    Ok(blanks)
}
