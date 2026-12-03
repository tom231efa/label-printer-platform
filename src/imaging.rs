//! Deterministic, bounded raster preparation (threshold, Otsu, Sauvola, Floyd–Steinberg, Bayer);
//! no native drivers are executed.

use anyhow::{Context, Result, bail, ensure};
use image::{
    DynamicImage, GrayImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits, Luma,
    imageops,
};
use serde::{Deserialize, Serialize};
use std::{io::Cursor, time::Instant};

pub const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_PIXELS: u64 = 16_000_000;
pub const MAX_EDGE: u32 = 20_000;
pub const DECODE_BUDGET: u64 = 128 * 1024 * 1024;

#[path = "imaging_color.rs"]
mod color;
#[path = "imaging_resample.rs"]
mod resample;

pub use color::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImageSettings {
    pub algorithm: String,
    pub threshold: u8,
    pub brightness: f32,
    pub contrast: f32,
    pub gamma: f32,
    pub invert: bool,
    pub auto_contrast: bool,
    pub sharpen: f32,
    pub adaptive_window: u32,
    pub adaptive_k: f32,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
    pub fit: String,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            algorithm: "threshold".into(),
            threshold: 128,
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            invert: false,
            auto_contrast: false,
            sharpen: 0.0,
            adaptive_window: 31,
            adaptive_k: 0.2,
            target_width: None,
            target_height: None,
            fit: "contain".into(),
        }
    }
}

#[derive(Debug)]
pub struct MonochromeResult {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub threshold_used: u8,
    pub black_ratio: f64,
    pub elapsed_ms: u64,
    pub warnings: Vec<String>,
}

pub fn convert(payload: &[u8], settings: &ImageSettings) -> Result<MonochromeResult> {
    let started = Instant::now();
    validate_settings(settings)?;
    let (gray, mut warnings) = decode_grayscale(payload, MAX_PIXELS)?;
    let mut gray = resize(gray, settings, &mut warnings)?;
    adjust(&mut gray, settings, &mut warnings);
    if settings.sharpen > 0.0 {
        sharpen(&mut gray, settings.sharpen);
    }
    let (width, height) = gray.dimensions();
    let threshold_used = match settings.algorithm.as_str() {
        "threshold" => {
            threshold(gray.as_mut(), settings.threshold);
            settings.threshold
        }
        "otsu" => {
            let (value, flat) = otsu(gray.as_raw());
            if flat {
                warnings.push("原图明暗单一，已改用默认阈值".into());
            }
            threshold(gray.as_mut(), value);
            value
        }
        "sauvola" => sauvola(&mut gray, settings.adaptive_window, settings.adaptive_k),
        "floyd_steinberg" => {
            floyd_steinberg(&mut gray, settings.threshold);
            settings.threshold
        }
        "bayer" => {
            bayer(&mut gray, settings.threshold);
            settings.threshold
        }
        _ => unreachable!("algorithm validated"),
    };
    if settings.invert {
        for pixel in gray.as_mut() {
            *pixel = 255 - *pixel;
        }
    }
    let black = gray.as_raw().iter().filter(|pixel| **pixel == 0).count();
    let black_ratio = black as f64 / gray.as_raw().len() as f64;
    if black_ratio > 0.85 {
        warnings.push("画面偏黑，如为黑底白字可开启反色".into());
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        gray.as_raw(),
        width,
        height,
        image::ExtendedColorType::L8,
    )?;
    Ok(MonochromeResult {
        png,
        width,
        height,
        threshold_used,
        black_ratio,
        elapsed_ms: started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
        warnings,
    })
}

/// Preserve real gray levels for consumers such as HybridBinarizer. Decode and
/// white-background compositing are shared with the print-preview pipeline.
pub(crate) fn decode_grayscale(
    payload: &[u8],
    max_pixels: u64,
) -> Result<(GrayImage, Vec<String>)> {
    ensure!((1..=MAX_PIXELS).contains(&max_pixels), "图片尺寸参数无效");
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_SOURCE_BYTES,
        "图片大小须在 20 MB 以内"
    );
    let mut warnings = Vec::new();
    let decoded = decode(payload, &mut warnings, max_pixels)?;
    // image 0.25 sRGB luma coefficients, alpha composited BEFORE resampling.
    let gray = match decoded {
        DynamicImage::ImageLuma8(gray) => gray,
        DynamicImage::ImageLumaA8(la) => {
            let (width, height) = la.dimensions();
            let raw = la
                .as_raw()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[luma, a]| {
                    let luma = u32::from(luma);
                    let a = u32::from(a);
                    ((luma * a + 255 * (255 - a) + 127) / 255) as u8
                })
                .collect();
            GrayImage::from_raw(width, height, raw).expect("luma buffer matches image dimensions")
        }
        DynamicImage::ImageRgb8(rgb) => {
            let (width, height) = rgb.dimensions();
            let raw = rgb
                .as_raw()
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[r, g, b]| {
                    let r = u32::from(r);
                    let g = u32::from(g);
                    let b = u32::from(b);
                    ((r * 2126 + g * 7152 + b * 722 + 5000) / 10000) as u8
                })
                .collect();
            GrayImage::from_raw(width, height, raw).expect("luma buffer matches image dimensions")
        }
        other => {
            let rgba = other.into_rgba8();
            let (width, height) = rgba.dimensions();
            let raw = rgba
                .as_raw()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&[r, g, b, a]| {
                    let r = u32::from(r);
                    let g = u32::from(g);
                    let b = u32::from(b);
                    let a = u32::from(a);
                    let luma = (r * 2126 + g * 7152 + b * 722 + 5000) / 10000;
                    ((luma * a + 255 * (255 - a) + 127) / 255) as u8
                })
                .collect();
            GrayImage::from_raw(width, height, raw).expect("luma buffer matches image dimensions")
        }
    };
    Ok((gray, warnings))
}

fn validate_settings(s: &ImageSettings) -> Result<()> {
    ensure!(
        ["threshold", "otsu", "sauvola", "floyd_steinberg", "bayer"]
            .contains(&s.algorithm.as_str()),
        "未知黑白算法"
    );
    ensure!(
        ["contain", "cover", "stretch"].contains(&s.fit.as_str()),
        "未知缩放方式"
    );
    for (name, value, low, high) in [
        ("亮度", s.brightness, -1.0, 1.0),
        ("对比度", s.contrast, 0.1, 3.0),
        ("伽马", s.gamma, 0.2, 4.0),
        ("锐化", s.sharpen, 0.0, 2.0),
        ("自适应系数", s.adaptive_k, 0.0, 1.0),
    ] {
        ensure!(
            value.is_finite() && (low..=high).contains(&value),
            "{name}超出范围"
        );
    }
    ensure!(
        (3..=101).contains(&s.adaptive_window) && s.adaptive_window % 2 == 1,
        "局部窗口须为 3–101 的奇数"
    );
    for edge in [s.target_width, s.target_height].into_iter().flatten() {
        ensure!((1..=MAX_EDGE).contains(&edge), "目标尺寸超出上限");
    }
    if let (Some(w), Some(h)) = (s.target_width, s.target_height) {
        dimensions(w, h)?;
    }
    Ok(())
}

pub(super) fn dimensions(width: u32, height: u32) -> Result<()> {
    ensure!(
        width > 0 && height > 0 && width <= MAX_EDGE && height <= MAX_EDGE,
        "图片尺寸过大"
    );
    ensure!(
        u64::from(width) * u64::from(height) <= MAX_PIXELS,
        "图片尺寸过大"
    );
    Ok(())
}

/// Maps a raw `image` crate error into a concise Chinese user-facing error while logging the
/// underlying technical error detail.
pub fn map_image_error(err: image::ImageError, fallback: &'static str) -> anyhow::Error {
    eprintln!("image decode error ({fallback}): {err}");
    match err {
        image::ImageError::Limits(_) => anyhow::anyhow!("图像尺寸超出上限"),
        _ => anyhow::anyhow!("{fallback}"),
    }
}

/// Opens a bounded PNG decoder and converts raw crate errors into concise Chinese messages.
pub fn open_png_decoder(
    payload: &[u8],
    limits: Limits,
) -> Result<image::codecs::png::PngDecoder<Cursor<&[u8]>>> {
    image::codecs::png::PngDecoder::with_limits(Cursor::new(payload), limits)
        .map_err(|err| map_image_error(err, "PNG 图像无法读取"))
}

/// Decodes a `DynamicImage` from an open decoder with concise Chinese errors and diagnostic logs.
pub fn finish_image_decode<D: ImageDecoder>(decoder: D) -> Result<DynamicImage> {
    DynamicImage::from_decoder(decoder).map_err(|err| map_image_error(err, "PNG 图像解码失败"))
}

pub(super) fn decode(
    payload: &[u8],
    warnings: &mut Vec<String>,
    max_pixels: u64,
) -> Result<DynamicImage> {
    let format = image::guess_format(payload).context("无法识别图片格式")?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::Bmp
                | ImageFormat::Tiff
                | ImageFormat::WebP
        ),
        "仅支持 PNG、JPEG、GIF、BMP、TIFF、WebP"
    );
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(DECODE_BUDGET);
    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        ImageFormat::Png => {
            let decoder = open_png_decoder(payload, limits.clone())?;
            ensure!(
                !decoder
                    .is_apng()
                    .map_err(|err| map_image_error(err, "PNG 图像无法读取"))?,
                "不支持动态 PNG，请改用静态图"
            );
            Box::new(decoder)
        }
        ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(payload))
                .map_err(|err| map_image_error(err, "图片无法读取"))?;
            ensure!(!decoder.has_animation(), "不支持动态 WebP，请改用静态图");
            Box::new(decoder)
        }
        _ => {
            if format == ImageFormat::Gif {
                warnings.push("GIF 仅使用首帧".into());
            }
            if format == ImageFormat::Tiff {
                warnings.push("TIFF 仅使用首页".into());
            }
            let mut reader = ImageReader::with_format(Cursor::new(payload), format);
            reader.limits(limits.clone());
            Box::new(
                reader
                    .into_decoder()
                    .map_err(|err| map_image_error(err, "图片无法读取"))?,
            )
        }
    };
    let (width, height) = decoder.dimensions();
    dimensions(width, height)?;
    ensure!(
        u64::from(width) * u64::from(height) <= max_pixels,
        "图片尺寸过大，请裁剪后重试"
    );
    let decoded_bytes = decoder.total_bytes();
    ensure!(decoded_bytes <= DECODE_BUDGET, "图片解码内存超出限制");
    // The library documents max_alloc as best effort. Reserve the destination
    // buffer as well; this is not an OS-level hard RSS limit.
    limits
        .reserve(decoded_bytes)
        .map_err(|err| map_image_error(err, "图片解码内存超出限制"))?;
    decoder
        .set_limits(limits)
        .map_err(|err| map_image_error(err, "图片解码内存超出限制"))?;
    let orientation = decoder.orientation().context("图片方向信息无效")?;
    let mut image =
        DynamicImage::from_decoder(decoder).map_err(|err| map_image_error(err, "图片解码失败"))?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn resize(gray: GrayImage, s: &ImageSettings, warnings: &mut Vec<String>) -> Result<GrayImage> {
    let (sw, sh) = gray.dimensions();
    let (width, height) = match (s.target_width, s.target_height) {
        (None, None) => return Ok(gray),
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
    dimensions(width, height)?;
    if (sw, sh) == (width, height) {
        return Ok(gray);
    }
    if width > sw || height > sh {
        warnings.push("图片已放大，清晰度会下降".into());
    }
    match s.fit.as_str() {
        "stretch" => resample::resize(&gray, width, height),
        "cover" => {
            // Crop BEFORE resampling: a 20000×1 input must never create an
            // enormous intermediate image to cover a narrow portrait canvas.
            let (cw, ch) = if u64::from(sw) * u64::from(height) > u64::from(sh) * u64::from(width) {
                (
                    ((u64::from(sh) * u64::from(width)) / u64::from(height)).max(1) as u32,
                    sh,
                )
            } else {
                (
                    sw,
                    ((u64::from(sw) * u64::from(height)) / u64::from(width)).max(1) as u32,
                )
            };
            let cropped =
                imageops::crop_imm(&gray, (sw - cw) / 2, (sh - ch) / 2, cw, ch).to_image();
            resample::resize(&cropped, width, height)
        }
        "contain" => {
            let scale = (f64::from(width) / f64::from(sw)).min(f64::from(height) / f64::from(sh));
            let rw = (f64::from(sw) * scale).round().clamp(1.0, f64::from(width)) as u32;
            let rh = (f64::from(sh) * scale)
                .round()
                .clamp(1.0, f64::from(height)) as u32;
            let resized = resample::resize(&gray, rw, rh)?;
            let mut canvas = GrayImage::from_pixel(width, height, Luma([255]));
            imageops::replace(
                &mut canvas,
                &resized,
                i64::from((width - rw) / 2),
                i64::from((height - rh) / 2),
            );
            Ok(canvas)
        }
        _ => bail!("未知缩放方式"),
    }
}

fn adjust(gray: &mut GrayImage, s: &ImageSettings, warnings: &mut Vec<String>) {
    if !s.auto_contrast && s.brightness == 0.0 && s.contrast == 1.0 && s.gamma == 1.0 {
        return;
    }
    let (mut low, mut high) = (0_u8, 255_u8);
    if s.auto_contrast {
        let hist = histogram(gray.as_raw());
        let clip = gray.as_raw().len() as u64 / 200; // 0.5% per tail, project-defined.
        let mut cumulative = 0;
        for (i, n) in hist.iter().enumerate() {
            cumulative += n;
            if cumulative > clip {
                low = i as u8;
                break;
            }
        }
        cumulative = 0;
        for (i, n) in hist.iter().enumerate().rev() {
            cumulative += n;
            if cumulative > clip {
                high = i as u8;
                break;
            }
        }
        if high <= low {
            warnings.push("原图明暗单一，已跳过自动对比度".into());
            (low, high) = (0, 255);
        }
    }
    let mut lookup = [0_u8; 256];
    for (value, mapped) in lookup.iter_mut().enumerate() {
        let normalized = ((value as f32 - f32::from(low)) / f32::from(high - low)).clamp(0.0, 1.0);
        let adjusted = ((normalized - 0.5) * s.contrast + 0.5 + s.brightness).clamp(0.0, 1.0);
        *mapped = (255.0 * adjusted.powf(1.0 / s.gamma))
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    for pixel in gray.as_mut() {
        *pixel = lookup[usize::from(*pixel)];
    }
}

fn sharpen(gray: &mut GrayImage, amount: f32) {
    let source = gray.clone();
    let (width, height) = (source.width() as usize, source.height() as usize);
    let src = source.as_raw();
    let dst = gray.as_mut();
    let apply = |orig: u8, blurred: u32| -> u8 {
        let original = f32::from(orig);
        let detail = original - blurred as f32 / 16.0;
        // Ignore sub-two-level noise; cap enhancement to avoid strong halos.
        let correction = if detail.abs() < 2.0 {
            0.0
        } else {
            (detail * amount).clamp(-48.0, 48.0)
        };
        (original + correction).round().clamp(0.0, 255.0) as u8
    };
    let last_x = width - 1;
    let last_y = height - 1;
    for y in 0..height {
        let row_top = &src[y.saturating_sub(1) * width..(y.saturating_sub(1) + 1) * width];
        let row_mid = &src[y * width..(y + 1) * width];
        let row_bot = &src[(y + 1).min(last_y) * width..((y + 1).min(last_y) + 1) * width];
        let out = &mut dst[y * width..(y + 1) * width];
        let border = |x: usize| {
            let xl = x.saturating_sub(1);
            let xr = (x + 1).min(last_x);
            let blurred = u32::from(row_top[xl])
                + 2 * u32::from(row_top[x])
                + u32::from(row_top[xr])
                + 2 * u32::from(row_mid[xl])
                + 4 * u32::from(row_mid[x])
                + 2 * u32::from(row_mid[xr])
                + u32::from(row_bot[xl])
                + 2 * u32::from(row_bot[x])
                + u32::from(row_bot[xr]);
            apply(row_mid[x], blurred)
        };
        out[0] = border(0);
        if width > 1 {
            for x in 1..last_x {
                let blurred = u32::from(row_top[x - 1])
                    + 2 * u32::from(row_top[x])
                    + u32::from(row_top[x + 1])
                    + 2 * u32::from(row_mid[x - 1])
                    + 4 * u32::from(row_mid[x])
                    + 2 * u32::from(row_mid[x + 1])
                    + u32::from(row_bot[x - 1])
                    + 2 * u32::from(row_bot[x])
                    + u32::from(row_bot[x + 1]);
                out[x] = apply(row_mid[x], blurred);
            }
            out[last_x] = border(last_x);
        }
    }
}

fn histogram(pixels: &[u8]) -> [u64; 256] {
    let mut counts = [0; 256];
    for pixel in pixels {
        counts[usize::from(*pixel)] += 1;
    }
    counts
}

fn threshold(pixels: &mut [u8], value: u8) {
    for pixel in pixels {
        *pixel = if *pixel < value { 0 } else { 255 };
    }
}

fn otsu(pixels: &[u8]) -> (u8, bool) {
    let hist = histogram(pixels);
    if hist.iter().filter(|n| **n != 0).count() <= 1 {
        return (128, true);
    }
    let total = pixels.len() as f64;
    let sum: f64 = hist
        .iter()
        .enumerate()
        .map(|(i, n)| i as f64 * *n as f64)
        .sum();
    let (mut count, mut partial, mut best, mut value) = (0.0, 0.0, -1.0, 128);
    for (i, n) in hist.iter().enumerate().take(255) {
        count += *n as f64;
        partial += i as f64 * *n as f64;
        let other = total - count;
        if count == 0.0 || other == 0.0 {
            continue;
        }
        let delta = partial / count - (sum - partial) / other;
        let variance = count * other * delta * delta;
        if variance > best {
            best = variance;
            value = (i + 1) as u8;
        }
    }
    (value, false)
}

fn floyd_steinberg(gray: &mut GrayImage, threshold: u8) {
    let (width, height) = gray.dimensions();
    let width = width as usize;
    let mut current = vec![0_f32; width + 2];
    let mut next = vec![0_f32; width + 2];
    for y in 0..height as usize {
        let direction: isize = if y % 2 == 0 { 1 } else { -1 };
        for step in 0..width {
            let x = if direction == 1 {
                step
            } else {
                width - step - 1
            };
            let index = x + 1;
            let value =
                (f32::from(gray.as_raw()[y * width + x]) + current[index]).clamp(0.0, 255.0);
            let new = if value >= f32::from(threshold) {
                255
            } else {
                0
            };
            gray.as_mut()[y * width + x] = new;
            let error = value - f32::from(new);
            current[(index as isize + direction) as usize] += error * (7.0 / 16.0);
            next[(index as isize - direction) as usize] += error * (3.0 / 16.0);
            next[index] += error * (5.0 / 16.0);
            next[(index as isize + direction) as usize] += error * (1.0 / 16.0);
        }
        std::mem::swap(&mut current, &mut next);
        next.fill(0.0);
    }
}

fn bayer(gray: &mut GrayImage, threshold: u8) {
    const MATRIX: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    for (x, y, pixel) in gray.enumerate_pixels_mut() {
        let ordered = (f32::from(MATRIX[y as usize % 4][x as usize % 4]) + 0.5) * 255.0 / 16.0;
        pixel[0] = if f32::from(pixel[0]) >= ordered + f32::from(threshold) - 128.0 {
            255
        } else {
            0
        };
    }
}

fn sauvola(gray: &mut GrayImage, window: u32, k: f32) -> u8 {
    let source = gray.clone();
    let (width, height) = (gray.width() as usize, gray.height() as usize);
    let radius = window as usize / 2;
    // Sliding vertical sums plus horizontal prefixes are a rolling summed-area
    // table: O(N) work and 4*(width+1)*8 bytes, independent of image height.
    let mut sums = vec![0_u64; width];
    let mut squares = vec![0_u64; width];
    let mut prefix = vec![0_u64; width + 1];
    let mut squared_prefix = vec![0_u64; width + 1];
    let mut sum_thresholds = 0.0;
    let src = source.as_raw();
    let dst = gray.as_mut();
    for y in 0..height {
        let start = if y == 0 { 0 } else { (y + radius).min(height) };
        let end = (y + radius + 1).min(height);
        for row in start..end {
            let row_pixels = &src[row * width..(row + 1) * width];
            for x in 0..width {
                let value = u64::from(row_pixels[x]);
                sums[x] += value;
                squares[x] += value * value;
            }
        }
        if y > radius {
            let old_row = &src[(y - radius - 1) * width..(y - radius) * width];
            for x in 0..width {
                let value = u64::from(old_row[x]);
                sums[x] -= value;
                squares[x] -= value * value;
            }
        }
        for x in 0..width {
            prefix[x + 1] = prefix[x] + sums[x];
            squared_prefix[x + 1] = squared_prefix[x] + squares[x];
        }
        let rows = (y + radius + 1).min(height) - y.saturating_sub(radius);
        let cur_row = &src[y * width..(y + 1) * width];
        let out_row = &mut dst[y * width..(y + 1) * width];
        for x in 0..width {
            let (left, right) = (x.saturating_sub(radius), (x + radius + 1).min(width));
            let count = ((right - left) * rows) as f64;
            let mean = (prefix[right] - prefix[left]) as f64 / count;
            let variance = ((squared_prefix[right] - squared_prefix[left]) as f64 / count
                - mean * mean)
                .max(0.0);
            let local =
                (mean * (1.0 + f64::from(k) * (variance.sqrt() / 128.0 - 1.0))).clamp(1.0, 254.999);
            sum_thresholds += local;
            out_row[x] = if f64::from(cur_row[x]) < local {
                0
            } else {
                255
            };
        }
    }
    (sum_thresholds / (width * height) as f64).round() as u8
}

#[cfg(test)]
#[path = "imaging_tests.rs"]
mod tests;
