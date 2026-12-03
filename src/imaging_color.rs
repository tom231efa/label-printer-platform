//! Multi-color image preparation and capability definitions for full-color (RGB24) and
//! black/red two-color label printers.
//!
//! All monochrome 1-bit conversion paths live in `src/imaging.rs` and remain untouched.
use super::{DECODE_BUDGET, MAX_EDGE, MAX_PIXELS, decode, dimensions};
use anyhow::{Result, ensure};
use image::{
    DynamicImage, ImageEncoder, RgbImage,
    imageops::{self, FilterType},
};
use serde::{Deserialize, Serialize};

/// Maximum encoded source payload size for full-color and two-color jobs (40 MiB, D4).
pub const MAX_COLOR_SOURCE_BYTES: usize = 40 * 1024 * 1024;
/// Standard two-color white preview swatch (`#FFFFFF`).
pub const BICOLOR_WHITE_RGB: [u8; 3] = [255, 255, 255];
/// Standard two-color black preview swatch (`#000000`).
pub const BICOLOR_BLACK_RGB: [u8; 3] = [0, 0, 0];
/// Standard two-color red preview swatch (`#D62828`).
pub const BICOLOR_RED_RGB: [u8; 3] = [214, 40, 40];
/// Minimum sRGB chroma (`max(r,g,b) - min(r,g,b)`) required to allow red ink in dither mode.
/// Matches `NEUTRAL_GRAY_CHROMA_THRESHOLD` in `frontend/color-editor/src/model/color-ops.ts`.
pub const NEUTRAL_GRAY_CHROMA_THRESHOLD: u8 = 28;
/// Per-channel error diffusion clamp matching `DITHER_ERROR_CLAMP` in `color-ops.ts`.
pub const DITHER_ERROR_CLAMP: f64 = 128.0;

/// Color capability of a printer model or print profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorCapability {
    #[default]
    #[serde(rename = "monochrome_1bit")]
    Monochrome1Bit,
    #[serde(rename = "bicolor_black_red")]
    BiColorBlackRed,
    #[serde(rename = "full_color_rgb24")]
    FullColorRgb24,
}

impl ColorCapability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monochrome1Bit => "monochrome_1bit",
            Self::BiColorBlackRed => "bicolor_black_red",
            Self::FullColorRgb24 => "full_color_rgb24",
        }
    }

    pub const fn is_monochrome(self) -> bool {
        matches!(self, Self::Monochrome1Bit)
    }

    pub const fn is_color(self) -> bool {
        !self.is_monochrome()
    }

    /// Maximum total encoded source PNG bytes for a native job of this capability.
    pub const fn max_source_bytes(self) -> usize {
        match self {
            Self::Monochrome1Bit => super::MAX_SOURCE_BYTES,
            Self::BiColorBlackRed | Self::FullColorRgb24 => MAX_COLOR_SOURCE_BYTES,
        }
    }
}

/// Returns the catalogued color capability for an `(adapter, model)` pair,
/// defaulting to [`ColorCapability::Monochrome1Bit`] for unknown or legacy entries.
pub fn color_capability_for(adapter: &str, model: &str) -> ColorCapability {
    crate::models::find(adapter, model).map_or(
        ColorCapability::Monochrome1Bit,
        crate::models::Model::color_capability,
    )
}

/// Returns the effective color capability for a configured printer taking both its model and
/// currently loaded (or confirmed) consumable into account:
/// - Brother VC-500W is always [`ColorCapability::FullColorRgb24`].
/// - Brother QL-8xx is [`ColorCapability::BiColorBlackRed`] only when a 62 mm black/red roll is
///   detected by hardware or confirmed by the operator; otherwise [`ColorCapability::Monochrome1Bit`].
/// - Brother QL-21xx (`brother_ql2`) is [`ColorCapability::BiColorBlackRed`] only when a 62 mm
///   continuous black/red roll is automatically confirmed by media chip or status byte 25.
/// - All other printers are [`ColorCapability::Monochrome1Bit`].
pub fn color_capability_for_printer(printer: &crate::model::Printer) -> ColorCapability {
    match printer.config.adapter.as_str() {
        crate::models::ADAPTER_BROTHER_VC500W => ColorCapability::FullColorRgb24,
        crate::models::ADAPTER_BROTHER_QL => crate::print_profiles::ql_color_capability(printer),
        crate::models::ADAPTER_BROTHER_QL2 => crate::print_profiles::ql2_color_capability(printer),
        _ => ColorCapability::Monochrome1Bit,
    }
}

/// Returns the effective color capability for a specific native print job on `printer`, ensuring
/// monochrome jobs on dual-capable QL / QL2 printers keep monochrome limits and binary validation.
pub fn job_color_capability(
    printer: &crate::model::Printer,
    settings: &crate::print_settings::PrintSettings,
) -> ColorCapability {
    match printer.config.adapter.as_str() {
        crate::models::ADAPTER_BROTHER_VC500W => ColorCapability::FullColorRgb24,
        crate::models::ADAPTER_BROTHER_QL | crate::models::ADAPTER_BROTHER_QL2
            if settings.two_color == Some(true) =>
        {
            ColorCapability::BiColorBlackRed
        }
        _ => ColorCapability::Monochrome1Bit,
    }
}

/// Separation strategy for black/red two-color printers (Brother QL-8xx + DK-2251).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BicolorSeparationMode {
    /// Pixel-exact match with `brother_ql::classify_two_color_pixel`.
    #[default]
    Threshold,
    /// Serpentine Floyd-Steinberg 3-color error diffusion with neutral-gray protection.
    Dither,
}

/// Output ink swatch for one pixel on a black/red two-color roll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BicolorInk {
    White,
    Black,
    Red,
}

impl BicolorInk {
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::White => BICOLOR_WHITE_RGB,
            Self::Black => BICOLOR_BLACK_RGB,
            Self::Red => BICOLOR_RED_RGB,
        }
    }
}

/// Result of separating an RGBA image into mutually exclusive black and red ink planes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BicolorSeparation {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGB8 preview bytes (`width * height * 3`), using only `#FFFFFF`, `#000000`, `#D62828`.
    pub preview_rgb: Vec<u8>,
    /// Row-major `width * height` mask where `1` means black ink fires (mutually exclusive with `red_plane`).
    pub black_plane: Vec<u8>,
    /// Row-major `width * height` mask where `1` means red ink fires (mutually exclusive with `black_plane`).
    pub red_plane: Vec<u8>,
}

/// Composites an RGBA pixel over opaque white (`#FFFFFF`) using the exact integer rounding
/// formula shared by `brother_ql_encoding::classify_two_color_pixel` and `color-ops.ts`.
#[inline]
pub fn composite_over_white(rgba: [u8; 4]) -> [u8; 3] {
    let [r, g, b, a] = rgba.map(u32::from);
    if a == 255 {
        return [rgba[0], rgba[1], rgba[2]];
    }
    let inv = 255 - a;
    [
        ((r * a + 255 * inv + 127) / 255) as u8,
        ((g * a + 255 * inv + 127) / 255) as u8,
        ((b * a + 255 * inv + 127) / 255) as u8,
    ]
}

#[inline]
fn pick_dither_ink(r: f64, g: f64, b: f64, allow_red: bool) -> BicolorInk {
    let dw_r = r - f64::from(BICOLOR_WHITE_RGB[0]);
    let dw_g = g - f64::from(BICOLOR_WHITE_RGB[1]);
    let dw_b = b - f64::from(BICOLOR_WHITE_RGB[2]);
    let dist_white = dw_r * dw_r + dw_g * dw_g + dw_b * dw_b;

    let dist_black = r * r + g * g + b * b;

    let mut best_ink = if dist_black < dist_white {
        BicolorInk::Black
    } else {
        BicolorInk::White
    };
    let best_dist = dist_black.min(dist_white);

    if allow_red {
        let dr_r = r - f64::from(BICOLOR_RED_RGB[0]);
        let dr_g = g - f64::from(BICOLOR_RED_RGB[1]);
        let dr_b = b - f64::from(BICOLOR_RED_RGB[2]);
        let dist_red = dr_r * dr_r + dr_g * dr_g + dr_b * dr_b;
        if dist_red < best_dist {
            best_ink = BicolorInk::Red;
        }
    }
    best_ink
}

/// Separates an RGBA8 buffer into mutually exclusive black and red planes plus a 3-color preview.
///
/// - [`BicolorSeparationMode::Threshold`] delegates directly to
///   [`crate::protocol::brother_ql::classify_two_color_pixel`].
/// - [`BicolorSeparationMode::Dither`] matches `separateBicolorImage(..., "dither")` in
///   `frontend/color-editor/src/model/color-ops.ts` pixel-for-pixel.
pub fn separate_bicolor_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    mode: BicolorSeparationMode,
) -> Result<BicolorSeparation> {
    dimensions(width, height)?;
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| anyhow::anyhow!("图像尺寸超出限制"))?;
    let expected_len = pixel_count
        .checked_mul(4)
        .ok_or_else(|| anyhow::anyhow!("图像尺寸超出限制"))?;
    ensure!(rgba.len() == expected_len, "图片数据长度不匹配");

    let mut preview_rgb = vec![0_u8; pixel_count * 3];
    let mut black_plane = vec![0_u8; pixel_count];
    let mut red_plane = vec![0_u8; pixel_count];

    if mode == BicolorSeparationMode::Threshold {
        for (i, &pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let (is_black, is_red) = crate::protocol::brother_ql::classify_two_color_pixel(pixel);
            let ink = if is_red {
                BicolorInk::Red
            } else if is_black {
                BicolorInk::Black
            } else {
                BicolorInk::White
            };
            let rgb = ink.rgb();
            let dst = i * 3;
            preview_rgb[dst..dst + 3].copy_from_slice(&rgb);
            black_plane[i] = u8::from(is_black);
            red_plane[i] = u8::from(is_red);
        }
        return Ok(BicolorSeparation {
            width,
            height,
            preview_rgb,
            black_plane,
            red_plane,
        });
    }

    // Serpentine Floyd-Steinberg error diffusion in white-composited sRGB space.
    let mut work_r = vec![0.0_f64; pixel_count];
    let mut work_g = vec![0.0_f64; pixel_count];
    let mut work_b = vec![0.0_f64; pixel_count];
    let mut allow_red_mask = vec![0_u8; pixel_count];

    for (i, &pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        let [rw, gw, bw] = composite_over_white(pixel);
        work_r[i] = f64::from(rw);
        work_g[i] = f64::from(gw);
        work_b[i] = f64::from(bw);
        let max_ch = rw.max(gw).max(bw);
        let min_ch = rw.min(gw).min(bw);
        allow_red_mask[i] = u8::from(max_ch - min_ch >= NEUTRAL_GRAY_CHROMA_THRESHOLD);
    }

    let w = width as usize;
    let h = height as usize;
    for y in 0..h {
        let left_to_right = y % 2 == 0;
        let step_x: isize = if left_to_right { 1 } else { -1 };
        for step in 0..w {
            let x = if left_to_right { step } else { w - 1 - step };
            let idx = y * w + x;
            let r = work_r[idx];
            let g = work_g[idx];
            let b = work_b[idx];
            let ink = pick_dither_ink(r, g, b, allow_red_mask[idx] == 1);
            let target = ink.rgb();
            let dst = idx * 3;
            preview_rgb[dst..dst + 3].copy_from_slice(&target);
            black_plane[idx] = u8::from(ink == BicolorInk::Black);
            red_plane[idx] = u8::from(ink == BicolorInk::Red);

            let err_r = (r - f64::from(target[0])).clamp(-DITHER_ERROR_CLAMP, DITHER_ERROR_CLAMP);
            let err_g = (g - f64::from(target[1])).clamp(-DITHER_ERROR_CLAMP, DITHER_ERROR_CLAMP);
            let err_b = (b - f64::from(target[2])).clamp(-DITHER_ERROR_CLAMP, DITHER_ERROR_CLAMP);

            for (dx, dy, weight) in [
                (step_x, 0_isize, 7.0 / 16.0),
                (-step_x, 1_isize, 3.0 / 16.0),
                (0_isize, 1_isize, 5.0 / 16.0),
                (step_x, 1_isize, 1.0 / 16.0),
            ] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && (nx as usize) < w && ny >= 0 && (ny as usize) < h {
                    let nidx = (ny as usize) * w + (nx as usize);
                    work_r[nidx] = (work_r[nidx] + err_r * weight).clamp(0.0, 255.0);
                    work_g[nidx] = (work_g[nidx] + err_g * weight).clamp(0.0, 255.0);
                    work_b[nidx] = (work_b[nidx] + err_b * weight).clamp(0.0, 255.0);
                }
            }
        }
    }

    Ok(BicolorSeparation {
        width,
        height,
        preview_rgb,
        black_plane,
        red_plane,
    })
}

/// Encodes a [`BicolorSeparation`] into a lossless 8-bit RGB PNG whose pixels are exclusively
/// `#FFFFFF`, `#000000`, and `#D62828` (accepted directly by `brother_ql::encode_job`).
pub fn encode_bicolor_preview_png(sep: &BicolorSeparation) -> Result<Vec<u8>> {
    encode_rgb8_png(&sep.preview_rgb, sep.width, sep.height)
}

fn encode_rgb8_png(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgb,
        width,
        height,
        image::ExtendedColorType::Rgb8,
    )?;
    Ok(png)
}

fn composite_dynamic_to_rgb8(decoded: DynamicImage) -> RgbImage {
    match decoded {
        DynamicImage::ImageRgb8(rgb) => rgb,
        DynamicImage::ImageLuma8(gray) => DynamicImage::ImageLuma8(gray).into_rgb8(),
        other => {
            let rgba = other.into_rgba8();
            let (width, height) = rgba.dimensions();
            let mut raw = Vec::with_capacity((width as usize) * (height as usize) * 3);
            for &pixel in rgba.as_raw().as_chunks::<4>().0 {
                raw.extend_from_slice(&composite_over_white(pixel));
            }
            RgbImage::from_raw(width, height, raw).expect("rgb8 buffer matches image dimensions")
        }
    }
}

fn resolve_target_dims(
    sw: u32,
    sh: u32,
    target_width: Option<u32>,
    target_height: Option<u32>,
) -> Result<(u32, u32)> {
    let (w, h) = match (target_width, target_height) {
        (None, None) => (sw, sh),
        (Some(w), None) => (
            w,
            ((u64::from(sh) * u64::from(w) + u64::from(sw) / 2) / u64::from(sw)).max(1) as u32,
        ),
        (None, Some(h)) => (
            ((u64::from(sw) * u64::from(h) + u64::from(sh) / 2) / u64::from(sh)).max(1) as u32,
            h,
        ),
        (Some(w), Some(h)) => (w, h),
    };
    dimensions(w, h)?;
    Ok((w, h))
}

/// Options for preparing a full-color RGB24 image for printing (e.g., Brother VC-500W).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorImageOptions {
    /// Rotate 90 degrees clockwise after EXIF orientation normalization.
    pub rotate_90_cw: bool,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
}

/// Prepared full-color RGB24 bitmap plus lossless RGB8 PNG.
#[derive(Debug)]
pub struct ColorImageResult {
    pub png: Vec<u8>,
    pub rgb24: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub warnings: Vec<String>,
}

/// Decodes, EXIF-normalizes, white-composites, and optionally rotates/resizes a full-color image
/// without applying grayscale conversion, thresholding, dithering, sharpening, or inversion.
pub fn prepare_fullcolor_image(
    payload: &[u8],
    options: &ColorImageOptions,
) -> Result<ColorImageResult> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_COLOR_SOURCE_BYTES,
        "图片大小须在 40 MB 以内"
    );
    let mut warnings = Vec::new();
    let decoded = decode(payload, &mut warnings, MAX_PIXELS)?;
    let mut rgb = composite_dynamic_to_rgb8(decoded);
    if options.rotate_90_cw {
        rgb = imageops::rotate90(&rgb);
    }
    let (sw, sh) = rgb.dimensions();
    let (tw, th) = resolve_target_dims(sw, sh, options.target_width, options.target_height)?;
    if let Some(max_w) = options.max_width {
        ensure!(tw <= max_w && tw <= MAX_EDGE, "图像宽度超出限制");
    }
    if let Some(max_h) = options.max_height {
        ensure!(th <= max_h && th <= MAX_EDGE, "图像高度超出限制");
    }
    if (tw, th) != (sw, sh) {
        ensure!(
            u64::from(tw) * u64::from(th) * 3 <= DECODE_BUDGET,
            "图像解码内存超出限制"
        );
        rgb = imageops::resize(&rgb, tw, th, FilterType::Triangle);
    }
    let (width, height) = rgb.dimensions();
    let rgb24 = rgb.into_raw();
    let png = encode_rgb8_png(&rgb24, width, height)?;
    Ok(ColorImageResult {
        png,
        rgb24,
        width,
        height,
        warnings,
    })
}

/// Options for preparing a black/red two-color image (Brother QL-8xx + DK-2251).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BicolorImageOptions {
    pub mode: BicolorSeparationMode,
    pub rotate_90_cw: bool,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
}

/// Prepared two-color image containing the 3-color preview PNG and mutually exclusive ink planes.
#[derive(Debug)]
pub struct BicolorImageResult {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub black_plane: Vec<u8>,
    pub red_plane: Vec<u8>,
    pub black_ratio: f64,
    pub red_ratio: f64,
    pub warnings: Vec<String>,
}

/// Decodes, EXIF-normalizes, white-composites, optionally rotates/resizes, and separates an image
/// into mutually exclusive black and red planes plus a lossless 3-color preview PNG.
pub fn prepare_bicolor_image(
    payload: &[u8],
    options: &BicolorImageOptions,
) -> Result<BicolorImageResult> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_COLOR_SOURCE_BYTES,
        "图片大小须在 40 MB 以内"
    );
    let mut warnings = Vec::new();
    let decoded = decode(payload, &mut warnings, MAX_PIXELS)?;
    // Preserve RGBA through rotation/resize so alpha compositing happens consistently with threshold/dither.
    let mut rgba = decoded.into_rgba8();
    if options.rotate_90_cw {
        rgba = imageops::rotate90(&rgba);
    }
    let (sw, sh) = rgba.dimensions();
    let (tw, th) = resolve_target_dims(sw, sh, options.target_width, options.target_height)?;
    if (tw, th) != (sw, sh) {
        ensure!(
            u64::from(tw) * u64::from(th) * 4 <= DECODE_BUDGET,
            "图像解码内存超出限制"
        );
        rgba = imageops::resize(&rgba, tw, th, FilterType::Triangle);
    }
    let (width, height) = rgba.dimensions();
    let sep = separate_bicolor_rgba(rgba.as_raw(), width, height, options.mode)?;
    let png = encode_bicolor_preview_png(&sep)?;
    let total = (width as usize * height as usize) as f64;
    let black_ratio = sep.black_plane.iter().filter(|&&b| b != 0).count() as f64 / total;
    let red_ratio = sep.red_plane.iter().filter(|&&r| r != 0).count() as f64 / total;
    Ok(BicolorImageResult {
        png,
        width,
        height,
        black_plane: sep.black_plane,
        red_plane: sep.red_plane,
        black_ratio,
        red_ratio,
        warnings,
    })
}
