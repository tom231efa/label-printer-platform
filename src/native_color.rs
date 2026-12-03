//! Capability-aware source PNG decoding and page validation for multi-color native print jobs.
//!
//! Monochrome (`ColorCapability::Monochrome1Bit`) paths delegate directly to the frozen helpers
//! in `native_pool.rs`, guaranteeing byte-for-byte identical behavior on all existing printers.
use crate::{
    imaging::{ColorCapability, DECODE_BUDGET, MAX_EDGE, MAX_PIXELS},
    native_payload,
    native_pool::{decode_pages_within_budget, validate_binary_page, validate_plain_png},
    print_profiles::PrintProfile,
};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ColorType, DynamicImage, ImageDecoder, ImageFormat, Limits, imageops};
use std::io::Cursor;

/// Decodes base64-encoded PNG pages under the byte budget of `capability`
/// (20 MiB monochrome, 40 MiB bicolor/full-color).
pub fn decode_pages_for_capability(
    values: Vec<String>,
    initial_bytes: usize,
    capability: ColorCapability,
) -> Result<(Vec<Vec<u8>>, usize)> {
    if capability.is_monochrome() {
        return decode_pages_within_budget(values, initial_bytes);
    }
    ensure!(
        (1..=native_payload::MAX_SOURCE_PAGES).contains(&values.len()),
        "标签须在 1 到 100 张内"
    );
    let max_source_bytes = capability.max_source_bytes();
    let max_page_bytes = native_payload::max_page_bytes_for(capability);
    let mut total = initial_bytes;
    let mut pages = Vec::with_capacity(values.len());
    for value in values {
        ensure!(
            value.len() <= max_page_bytes.div_ceil(3) * 4,
            "单张 PNG 超过大小上限"
        );
        let png = STANDARD.decode(value)?;
        total = total
            .checked_add(png.len())
            .filter(|n| *n <= max_source_bytes)
            .ok_or_else(|| anyhow::anyhow!("彩色图像总大小超过 40 MB"))?;
        ensure!(
            !png.is_empty() && png.len() <= max_page_bytes,
            "单张 PNG 超过大小上限"
        );
        pages.push(png);
    }
    Ok((pages, total))
}

/// Validates a single source PNG according to `capability` and `profile`, optionally producing a
/// horizontally mirrored PNG preview.
pub fn validate_page_for_capability(
    bytes: &[u8],
    profile: &PrintProfile,
    capability: ColorCapability,
    mirror_preview: bool,
) -> Result<(u32, u32, Option<Vec<u8>>)> {
    validate_and_prepare_page(
        bytes,
        profile,
        capability,
        mirror_preview,
        mirror_preview,
        false,
    )
}

/// Validates a single source PNG and optionally renders a preview PNG matching the wire output:
/// - Monochrome: mirrored binary PNG only when `with_preview && mirror`.
/// - Full-color: mirrored RGBA PNG only when `with_preview && mirror`.
/// - Black/red two-color: pixel-exact 3-color preview PNG (`#FFFFFF`, `#000000`, `#D62828`)
///   separated with the exact same `mirror` + `separate_bicolor_rgba(mode)` pipeline as `brother_ql`.
pub fn validate_and_prepare_page(
    bytes: &[u8],
    profile: &PrintProfile,
    capability: ColorCapability,
    with_preview: bool,
    mirror: bool,
    bicolor_dither: bool,
) -> Result<(u32, u32, Option<Vec<u8>>)> {
    match capability {
        ColorCapability::Monochrome1Bit => {
            validate_binary_page(bytes, profile, with_preview && mirror)
        }
        ColorCapability::BiColorBlackRed => {
            validate_bicolor_png(bytes, profile, with_preview, mirror, bicolor_dither)
        }
        ColorCapability::FullColorRgb24 => validate_color_png(
            bytes,
            profile,
            profile.dynamic_geometry,
            with_preview && mirror,
        ),
    }
}

fn decode_checked_color_png(
    bytes: &[u8],
    profile: &PrintProfile,
    dynamic_geometry: bool,
) -> Result<(u32, u32, DynamicImage)> {
    validate_plain_png(bytes)?;
    let (max_w, max_h) = if dynamic_geometry {
        (
            profile.max_bitmap_width_dots.unwrap_or(MAX_EDGE),
            profile.max_bitmap_height_dots.unwrap_or(MAX_EDGE),
        )
    } else if profile.upright_bitmap {
        (
            profile
                .max_bitmap_width_dots
                .unwrap_or(profile.printable_height_points),
            profile
                .max_bitmap_height_dots
                .unwrap_or(profile.max_length_dots),
        )
    } else {
        (profile.max_length_dots, profile.printable_height_points)
    };
    let mut limits = Limits::default();
    limits.max_alloc = Some(DECODE_BUDGET);
    limits.max_image_width = Some(max_w);
    limits.max_image_height = Some(max_h);
    let decoder = crate::imaging::open_png_decoder(bytes, limits)?;
    ensure!(
        !decoder
            .is_apng()
            .map_err(|err| crate::imaging::map_image_error(err, "PNG 图像无法读取"))?,
        "不支持动态 PNG"
    );
    let color_type = decoder.color_type();
    ensure!(
        matches!(
            color_type,
            ColorType::L8 | ColorType::La8 | ColorType::Rgb8 | ColorType::Rgba8
        ),
        "仅支持 8 位 PNG 图像"
    );
    let (w, h) = decoder.dimensions();
    if dynamic_geometry || profile.upright_bitmap {
        ensure!(
            w >= 1 && w <= max_w && h >= 1 && h <= max_h,
            "图像尺寸超出标签范围"
        );
    } else {
        ensure!(
            w >= profile.min_length_dots
                && w <= profile.max_length_dots
                && h == profile.printable_height_points,
            "图像尺寸与设备设置不符"
        );
    }
    ensure!(
        u64::from(w) * u64::from(h) <= MAX_PIXELS && decoder.total_bytes() <= DECODE_BUDGET,
        "图像超出大小限制"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;
    Ok((w, h, decoded))
}

fn validate_bicolor_png(
    bytes: &[u8],
    profile: &PrintProfile,
    with_preview: bool,
    mirror: bool,
    bicolor_dither: bool,
) -> Result<(u32, u32, Option<Vec<u8>>)> {
    let (w, h, decoded) = decode_checked_color_png(bytes, profile, false)?;
    if !with_preview {
        return Ok((w, h, None));
    }
    let rgba = if mirror {
        imageops::flip_horizontal(&decoded.into_rgba8())
    } else {
        decoded.into_rgba8()
    };
    let mode = if bicolor_dither {
        crate::imaging::BicolorSeparationMode::Dither
    } else {
        crate::imaging::BicolorSeparationMode::Threshold
    };
    let sep = crate::imaging::separate_bicolor_rgba(rgba.as_raw(), w, h, mode)?;
    let png = crate::imaging::encode_bicolor_preview_png(&sep)?;
    Ok((w, h, Some(png)))
}

fn validate_color_png(
    bytes: &[u8],
    profile: &PrintProfile,
    dynamic_geometry: bool,
    mirror_preview: bool,
) -> Result<(u32, u32, Option<Vec<u8>>)> {
    let (w, h, decoded) = decode_checked_color_png(bytes, profile, dynamic_geometry)?;
    let mirrored = if mirror_preview {
        let flipped = imageops::flip_horizontal(&decoded.into_rgba8());
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(flipped).write_to(&mut out, ImageFormat::Png)?;
        Some(out.into_inner())
    } else {
        None
    };
    Ok((w, h, mirrored))
}
