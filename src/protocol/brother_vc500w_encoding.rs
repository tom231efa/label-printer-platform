//! Pure two-layer job planner, full-color RGB image preparation, and wire job encoder for
//! Brother VC-500W.
//!
//! Zero socket or device I/O. Follows official application behavior strictly:
//! - Accepts arbitrary RGB24, RGBA32, or encoded raster image bytes (PNG/JPEG/GIF/BMP/TIFF/WebP).
//! - Composites transparency over pure white (`#FFFFFF`).
//! - Rotates landscape labels 90° clockwise; leaves portrait labels unrotated.
//! - Scales anisotropically with pixel-center bilinear interpolation to `(dst_width, dst_height)`.
//! - Packs uncompressed 24-bit interleaved `[R, G, B]` top-to-bottom, left-to-right (no mirror,
//!   no sharpening, no dithering, no ICC/contrast remapping).
//! - Expands multi-label and multi-copy (`1..=99`) jobs in collated order and forces
//!   `<cutmode>half</cutmode>` on every non-last physical label.
use super::{
    config::{Vc500wConfig, Vc500wResolvedMode},
    geometry::{
        MAX_SOURCE_EDGE, MAX_SOURCE_PIXELS, Vc500wGeometry, Vc500wOrientation,
        compute_geometry_with_bleed, validate_source_dimensions,
    },
    models::{
        VC500W_MAX_ADJUSTMENT_STEP, VC500W_MAX_COPIES, VC500W_MIN_ADJUSTMENT_STEP,
        VC500W_MIN_COPIES, Vc500wRoll,
    },
    xml::{Vc500wCutMode, Vc500wPrintCommandParams, Vc500wPrintMode, build_print_command},
};
use crate::protocol::page_record::{EffectivePagePreview, EffectivePixelBuffer, EncodedPageRecord};
use anyhow::{Context, Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::HashSet, io::Cursor};

/// Platform safety cap on unique source labels per batch.
pub const MAX_SOURCE_LABELS_PER_JOB: usize = 100;
/// Platform safety cap on total expanded physical labels (`labels * copies`) per job.
pub const MAX_TOTAL_DISPATCHES: usize = 1_000;
/// Platform safety cap on a single encoded source image payload (20 MiB).
pub const MAX_SOURCE_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// Platform safety cap on total unique encoded RGB24 buffer memory per job (64 MiB).
pub const MAX_JOB_UNIQUE_ENCODED_BYTES: usize = 64 * 1024 * 1024;

const DECODE_BUDGET_BYTES: u64 = 128 * 1024 * 1024;

/// Print options exposed by the official VC-500W application UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Vc500wPrintOptions {
    /// `vivid` (default) or `color` (`Standard`).
    pub mode: Vc500wPrintMode,
    /// Brightness step in `-3..=3` (maps via `step / 6.0` to `-0.5..=0.5`).
    pub brightness_step: i8,
    /// Red color balance step in `-3..=3`.
    pub red_step: i8,
    /// Green color balance step in `-3..=3`.
    pub green_step: i8,
    /// Blue color balance step in `-3..=3`.
    pub blue_step: i8,
    /// Final-label cut mode: `Full` (automatic cut, default) or `Half` (manual swipe-to-cut).
    /// Non-last physical labels in a multi-label/multi-copy batch are always forced to `Half`.
    pub cut_mode: Vc500wCutMode,
    /// Client-side collated copy count (`1..=99`).
    pub copies: u8,
}

impl Default for Vc500wPrintOptions {
    fn default() -> Self {
        Self {
            mode: Vc500wPrintMode::Vivid,
            brightness_step: 0,
            red_step: 0,
            green_step: 0,
            blue_step: 0,
            cut_mode: Vc500wCutMode::Full,
            copies: 1,
        }
    }
}

impl Vc500wPrintOptions {
    /// Validates option ranges against official application limits.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (VC500W_MIN_COPIES..=VC500W_MAX_COPIES).contains(&self.copies),
            "份数须在 1 到 99 之间"
        );
        for step in [
            self.brightness_step,
            self.red_step,
            self.green_step,
            self.blue_step,
        ] {
            ensure!(
                (VC500W_MIN_ADJUSTMENT_STEP..=VC500W_MAX_ADJUSTMENT_STEP).contains(&step),
                "调节挡位须在 -3 到 3 之间"
            );
        }
        Ok(())
    }

    /// Returns the wire `<cutmode>` for dispatch `dispatch_index` out of `total_dispatches`.
    /// Matches official behavior: every non-last physical label is forced to `Half`.
    pub const fn effective_cut_mode(
        &self,
        dispatch_index: usize,
        total_dispatches: usize,
    ) -> Vc500wCutMode {
        if dispatch_index + 1 < total_dispatches {
            Vc500wCutMode::Half
        } else {
            self.cut_mode
        }
    }
}

/// Source image input accepted by the VC-500W encoder.
#[derive(Debug, Clone, Copy)]
pub enum Vc500wImageInput<'a> {
    /// Raw 24-bit interleaved `[R, G, B]` buffer, top-to-bottom, left-to-right.
    Rgb24 {
        width: u32,
        height: u32,
        pixels: &'a [u8],
    },
    /// Raw 32-bit interleaved `[R, G, B, A]` buffer, composited over white (`#FFFFFF`).
    Rgba32 {
        width: u32,
        height: u32,
        pixels: &'a [u8],
    },
    /// Encoded static image bytes (PNG, JPEG, GIF, BMP, TIFF, or WebP).
    Encoded(&'a [u8]),
}

/// Dimension-only page specification for the zero-allocation planning layer (`plan_job`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vc500wPageSpec {
    pub width: u32,
    pub height: u32,
    pub orientation: Vc500wOrientation,
    /// Optional design roll width when narrower than the loaded cassette (`None` = loaded roll).
    pub design_roll: Option<&'static Vc500wRoll>,
    /// True when the source image's cross-web edge already includes horizontal overprint bleed.
    pub includes_overprint_bleed: bool,
}

impl Vc500wPageSpec {
    pub const fn new(width: u32, height: u32, orientation: Vc500wOrientation) -> Self {
        Self {
            width,
            height,
            orientation,
            design_roll: None,
            includes_overprint_bleed: false,
        }
    }
}

/// Full page input for the encoding layer (`encode_job`).
#[derive(Debug, Clone, Copy)]
pub struct Vc500wPageInput<'a> {
    pub image: Vc500wImageInput<'a>,
    pub orientation: Vc500wOrientation,
    /// Optional design roll width when narrower than the loaded cassette (`None` = loaded roll).
    pub design_roll: Option<&'static Vc500wRoll>,
    /// True when the source image's cross-web edge already includes horizontal overprint bleed.
    pub includes_overprint_bleed: bool,
}

impl<'a> Vc500wPageInput<'a> {
    pub const fn new(image: Vc500wImageInput<'a>, orientation: Vc500wOrientation) -> Self {
        Self {
            image,
            orientation,
            design_roll: None,
            includes_overprint_bleed: false,
        }
    }
}

/// Planned geometry for one unique source label.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Vc500wPlannedPage {
    pub geometry: Vc500wGeometry,
}

/// One physical `<print>` dispatch in collated transmission order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Vc500wPlannedDispatch {
    /// Index into `pages` (`dispatch_index % unique_label_count`).
    pub source_page_index: usize,
    /// Effective `<cutmode>` emitted in `xml_command`.
    pub cut_mode: Vc500wCutMode,
    /// Complete UTF-8 `<print>...</print>` XML control frame for this physical label.
    pub xml_command: String,
    /// Exact length of the accompanying `rawrgb` payload in bytes.
    pub raw_rgb_bytes: usize,
}

/// Validated job plan produced without decoding or allocating pixel buffers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vc500wPlannedJob {
    pub roll: &'static Vc500wRoll,
    pub resolved_mode: Vc500wResolvedMode,
    pub crossweb_dpi: u32,
    pub pages: Vec<Vc500wPlannedPage>,
    pub dispatches: Vec<Vc500wPlannedDispatch>,
    /// Total unique RGB24 buffer bytes required in memory.
    pub unique_rgb_bytes: usize,
    /// Total RGB24 bytes transferred over TCP 9100 across all dispatches.
    pub total_wire_rgb_bytes: u64,
}

/// Encoded raw RGB24 buffer for one unique source label.
#[derive(Debug, Clone, PartialEq)]
pub struct Vc500wEncodedPage {
    pub geometry: Vc500wGeometry,
    pub raw_rgb: Vec<u8>,
}

/// Complete encoded print job ready for sequential short-connection TCP 9100 transmission.
///
/// Unique RGB24 buffers are stored once in `pages` and referenced by index from `plan.dispatches`,
/// avoiding redundant memory copies when printing up to 99 copies.
#[derive(Debug, Clone, PartialEq)]
pub struct Vc500wEncodedJob {
    pub plan: Vc500wPlannedJob,
    pub pages: Vec<Vc500wEncodedPage>,
    /// Authoritative per-page output records emitted in the same pass as wire RGB24 buffers.
    pub page_records: Vec<EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<EffectivePagePreview>,
}

impl Vc500wEncodedJob {
    /// Total number of physical labels (`unique_labels * copies`) to transmit.
    pub fn total_dispatches(&self) -> usize {
        self.plan.dispatches.len()
    }

    /// Returns `(xml_command, raw_rgb_bytes)` for physical dispatch `dispatch_index`.
    pub fn dispatch_payload(&self, dispatch_index: usize) -> Option<(&str, &[u8])> {
        let dispatch = self.plan.dispatches.get(dispatch_index)?;
        let page = self.pages.get(dispatch.source_page_index)?;
        Some((dispatch.xml_command.as_str(), page.raw_rgb.as_slice()))
    }
}

/// Layer 1 (pure planning): validates `/config.xml`, options, per-page geometry, length bounds,
/// memory budgets, and collated cut-mode expansion without allocating image buffers.
pub fn plan_job(
    config: &Vc500wConfig,
    pages: &[Vc500wPageSpec],
    options: &Vc500wPrintOptions,
) -> Result<Vc500wPlannedJob> {
    options.validate()?;
    ensure!(!pages.is_empty(), "缺少打印内容");
    ensure!(
        pages.len() <= MAX_SOURCE_LABELS_PER_JOB,
        "单次打印标签数超出上限"
    );

    let total_dispatches = pages
        .len()
        .checked_mul(usize::from(options.copies))
        .context("打印张数超出上限")?;
    ensure!(
        (1..=MAX_TOTAL_DISPATCHES).contains(&total_dispatches),
        "单次打印总张数超出上限"
    );

    let roll = match config.media_feature.cassette_type.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            config.loaded_roll().context("不支持的标签卷规格")?
        }
        _ => anyhow::bail!("未装标签卷"),
    };
    ensure!(config.crossweb_dpi > 0, "设备未报告有效分辨率");
    let resolved_mode = config.resolve_mode(options.mode)?;

    let mut planned_pages = Vec::with_capacity(pages.len());
    let mut unique_rgb_bytes = 0_usize;
    for spec in pages {
        let geometry = compute_geometry_with_bleed(
            roll,
            spec.design_roll,
            spec.width,
            spec.height,
            spec.orientation,
            config.crossweb_dpi,
            resolved_mode.lpi,
            spec.includes_overprint_bleed,
        )?;
        unique_rgb_bytes = unique_rgb_bytes
            .checked_add(geometry.raw_rgb_bytes)
            .context("打印数据超出内存上限")?;
        ensure!(
            unique_rgb_bytes <= MAX_JOB_UNIQUE_ENCODED_BYTES,
            "打印数据超出内存上限"
        );
        planned_pages.push(Vc500wPlannedPage { geometry });
    }

    let mut dispatches = Vec::with_capacity(total_dispatches);
    let mut total_wire_rgb_bytes = 0_u64;
    let unique_count = planned_pages.len();
    for dispatch_index in 0..total_dispatches {
        let source_page_index = dispatch_index % unique_count;
        let geom = planned_pages[source_page_index].geometry;
        let cut_mode = options.effective_cut_mode(dispatch_index, total_dispatches);
        let xml_command = build_print_command(&Vc500wPrintCommandParams {
            mode: resolved_mode.mode,
            speed: resolved_mode.speed,
            lpi: resolved_mode.lpi,
            width: geom.dst_width,
            height: geom.dst_height,
            data_size: geom.raw_rgb_bytes,
            cut_mode,
            brightness_step: options.brightness_step,
            red_step: options.red_step,
            green_step: options.green_step,
            blue_step: options.blue_step,
        })?;
        total_wire_rgb_bytes = total_wire_rgb_bytes
            .checked_add(geom.raw_rgb_bytes as u64)
            .context("打印数据超出上限")?;
        dispatches.push(Vc500wPlannedDispatch {
            source_page_index,
            cut_mode,
            xml_command,
            raw_rgb_bytes: geom.raw_rgb_bytes,
        });
    }

    Ok(Vc500wPlannedJob {
        roll,
        resolved_mode,
        crossweb_dpi: config.crossweb_dpi,
        pages: planned_pages,
        dispatches,
        unique_rgb_bytes,
        total_wire_rgb_bytes,
    })
}

/// Layer 2 (pure encoding): validates inputs, plans the job, decodes/normalizes each unique source
/// image onto a white background, rotates landscape labels 90° clockwise, scales anisotropically
/// via bilinear interpolation, and packs uncompressed 24-bit `[R, G, B]` payloads.
pub fn encode_job(
    config: &Vc500wConfig,
    pages: &[Vc500wPageInput<'_>],
    options: &Vc500wPrintOptions,
) -> Result<Vc500wEncodedJob> {
    encode_job_with_options(config, pages, options, false)
}

struct NormalizedVcPage<'a> {
    width: u32,
    height: u32,
    rgb: Cow<'a, [u8]>,
    ptr_key: Option<(usize, usize)>,
}

pub(crate) fn encode_job_with_options(
    config: &Vc500wConfig,
    pages: &[Vc500wPageInput<'_>],
    options: &Vc500wPrintOptions,
    capture_previews: bool,
) -> Result<Vc500wEncodedJob> {
    options.validate()?;
    ensure!(!pages.is_empty(), "缺少打印内容");
    ensure!(
        pages.len() <= MAX_SOURCE_LABELS_PER_JOB,
        "单次打印标签数超出上限"
    );

    let mut normalized = Vec::with_capacity(pages.len());
    let mut specs = Vec::with_capacity(pages.len());
    for page in pages {
        let ptr_key = match page.image {
            Vc500wImageInput::Encoded(b) => Some((b.as_ptr() as usize, b.len())),
            _ => None,
        };
        let (width, height, rgb) = normalize_to_rgb24(page.image)?;
        specs.push(Vc500wPageSpec {
            width,
            height,
            orientation: page.orientation,
            design_roll: page.design_roll,
            includes_overprint_bleed: page.includes_overprint_bleed,
        });
        normalized.push(NormalizedVcPage {
            width,
            height,
            rgb,
            ptr_key,
        });
    }

    let plan = plan_job(config, &specs, options)?;
    let mut encoded_pages = Vec::with_capacity(plan.pages.len());
    let mut summaries = Vec::with_capacity(plan.pages.len());
    let mut source_previews = Vec::new();
    let mut preview_seen = HashSet::<(usize, usize)>::new();
    for (src_idx, (planned, norm)) in plan.pages.iter().zip(normalized).enumerate() {
        let geom = planned.geometry;
        let raw_has_ink = norm
            .rgb
            .as_ref()
            .as_chunks::<3>()
            .0
            .iter()
            .any(|px| px[0] < 255 || px[1] < 255 || px[2] < 255);
        let raw_rgb = orient_and_resize_bilinear(
            norm.rgb.as_ref(),
            norm.width,
            norm.height,
            geom.orientation,
            geom.dst_width,
            geom.dst_height,
        )?;
        debug_assert_eq!(raw_rgb.len(), geom.raw_rgb_bytes);
        let buf = EffectivePixelBuffer::from_rgb24(
            geom.dst_width,
            geom.dst_height,
            raw_rgb.clone(),
            raw_has_ink,
        )?;
        summaries.push(buf.summary());
        if capture_previews && norm.ptr_key.is_none_or(|k| preview_seen.insert(k)) {
            let rotate_90_ccw = geom.orientation == Vc500wOrientation::Landscape;
            source_previews.push(buf.into_preview(src_idx, rotate_90_ccw)?);
        }
        encoded_pages.push(Vc500wEncodedPage {
            geometry: geom,
            raw_rgb,
        });
    }

    let page_records = plan
        .dispatches
        .iter()
        .map(|d| {
            let summary = &summaries[d.source_page_index];
            let geom = plan.pages[d.source_page_index].geometry;
            let len_mm = f64::from(geom.dst_height) * 25.4 / f64::from(plan.resolved_mode.lpi);
            EncodedPageRecord {
                source_page_index: d.source_page_index,
                pixel_digest: summary.pixel_digest.clone(),
                pixel_format: summary.pixel_format,
                width_dots: summary.width_dots,
                height_dots: summary.height_dots,
                raw_has_ink: summary.raw_has_ink,
                effective_has_ink: summary.effective_has_ink,
                pre_print_cut_before: false,
                leading_pad_dots: 0,
                cut_after: d.cut_mode == Vc500wCutMode::Full,
                half_cut_after: Some(d.cut_mode == Vc500wCutMode::Half),
                label_length_mm: len_mm,
                feed_length_mm: len_mm,
            }
        })
        .collect();

    Ok(Vc500wEncodedJob {
        plan,
        pages: encoded_pages,
        page_records,
        source_previews,
    })
}

/// Prepares one arbitrary RGB/RGBA/encoded image directly into an exact `(dst_width, dst_height)`
/// uncompressed 24-bit `[R, G, B]` buffer following official orientation, white-compositing, and
/// bilinear scaling rules.
pub fn prepare_raw_rgb(
    input: Vc500wImageInput<'_>,
    orientation: Vc500wOrientation,
    dst_width: u32,
    dst_height: u32,
) -> Result<Vec<u8>> {
    ensure!(dst_width > 0 && dst_height > 0, "图像尺寸无效");
    let expected_pixels = u64::from(dst_width) * u64::from(dst_height);
    ensure!(
        expected_pixels <= super::geometry::MAX_OUTPUT_PIXELS_PER_PAGE,
        "输出图像超出尺寸限制"
    );
    let (src_w, src_h, rgb) = normalize_to_rgb24(input)?;
    orient_and_resize_bilinear(
        rgb.as_ref(),
        src_w,
        src_h,
        orientation,
        dst_width,
        dst_height,
    )
}

fn normalize_to_rgb24(input: Vc500wImageInput<'_>) -> Result<(u32, u32, Cow<'_, [u8]>)> {
    match input {
        Vc500wImageInput::Rgb24 {
            width,
            height,
            pixels,
        } => {
            validate_source_dimensions(width, height)?;
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|p| p.checked_mul(3))
                .context("图片尺寸超出限制")?;
            ensure!(pixels.len() == expected, "RGB 图像数据长度不符");
            Ok((width, height, Cow::Borrowed(pixels)))
        }
        Vc500wImageInput::Rgba32 {
            width,
            height,
            pixels,
        } => {
            validate_source_dimensions(width, height)?;
            let expected = (width as usize)
                .checked_mul(height as usize)
                .and_then(|p| p.checked_mul(4))
                .context("图片尺寸超出限制")?;
            ensure!(pixels.len() == expected, "RGBA 图像数据长度不符");
            let rgb = composite_rgba_over_white(pixels)?;
            Ok((width, height, Cow::Owned(rgb)))
        }
        Vc500wImageInput::Encoded(bytes) => {
            let decoded = decode_bounded_image(bytes)?;
            let (width, height) = (decoded.width(), decoded.height());
            validate_source_dimensions(width, height)?;
            let rgb = dynamic_to_white_rgb24(decoded)?;
            Ok((width, height, Cow::Owned(rgb)))
        }
    }
}

fn decode_bounded_image(payload: &[u8]) -> Result<DynamicImage> {
    ensure!(
        !payload.is_empty() && payload.len() <= MAX_SOURCE_IMAGE_BYTES,
        "图片大小须在 20 MB 以内"
    );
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
        "不支持该图片格式"
    );

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_EDGE);
    limits.max_image_height = Some(MAX_SOURCE_EDGE);
    limits.max_alloc = Some(DECODE_BUDGET_BYTES);

    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        ImageFormat::Png => {
            let decoder =
                image::codecs::png::PngDecoder::with_limits(Cursor::new(payload), limits.clone())
                    .context("图片解码失败")?;
            ensure!(
                !decoder.is_apng().context("图片解码失败")?,
                "不支持动态图片"
            );
            Box::new(decoder)
        }
        ImageFormat::WebP => {
            let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(payload))
                .context("图片解码失败")?;
            ensure!(!decoder.has_animation(), "不支持动态图片");
            Box::new(decoder)
        }
        _ => {
            let mut reader = ImageReader::with_format(Cursor::new(payload), format);
            reader.limits(limits.clone());
            Box::new(reader.into_decoder().context("图片解码失败")?)
        }
    };

    let (width, height) = decoder.dimensions();
    validate_source_dimensions(width, height)?;
    ensure!(
        u64::from(width) * u64::from(height) <= MAX_SOURCE_PIXELS,
        "图片尺寸超出限制"
    );
    let decoded_bytes = decoder.total_bytes();
    ensure!(decoded_bytes <= DECODE_BUDGET_BYTES, "图片解码内存超出限制");
    limits
        .reserve(decoded_bytes)
        .context("图片解码内存超出限制")?;
    decoder.set_limits(limits).context("图片解码内存超出限制")?;
    let orientation = decoder.orientation().context("图片方向信息无效")?;
    let mut image = DynamicImage::from_decoder(decoder).context("图片解码失败")?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn composite_channel_over_white(channel: u8, alpha: u8) -> u8 {
    let c = u32::from(channel);
    let a = u32::from(alpha);
    ((c * a + 255 * (255 - a) + 127) / 255) as u8
}

fn composite_rgba_over_white(rgba: &[u8]) -> Result<Vec<u8>> {
    let pixel_count = rgba.len() / 4;
    let mut out = Vec::new();
    out.try_reserve_exact(pixel_count * 3)
        .context("图像内存分配失败")?;
    for px in rgba.as_chunks::<4>().0 {
        let a = px[3];
        if a == 255 {
            out.extend_from_slice(&px[..3]);
        } else if a == 0 {
            out.extend_from_slice(&[255, 255, 255]);
        } else {
            out.push(composite_channel_over_white(px[0], a));
            out.push(composite_channel_over_white(px[1], a));
            out.push(composite_channel_over_white(px[2], a));
        }
    }
    Ok(out)
}

fn dynamic_to_white_rgb24(img: DynamicImage) -> Result<Vec<u8>> {
    match img {
        DynamicImage::ImageRgb8(rgb) => Ok(rgb.into_raw()),
        DynamicImage::ImageLuma8(luma) => {
            let raw = luma.as_raw();
            let mut out = Vec::new();
            out.try_reserve_exact(raw.len() * 3)
                .context("图像内存分配失败")?;
            for &v in raw {
                out.extend_from_slice(&[v, v, v]);
            }
            Ok(out)
        }
        DynamicImage::ImageLumaA8(la) => {
            let raw = la.as_raw();
            let mut out = Vec::new();
            out.try_reserve_exact((raw.len() / 2) * 3)
                .context("图像内存分配失败")?;
            for px in raw.as_chunks::<2>().0 {
                let v = composite_channel_over_white(px[0], px[1]);
                out.extend_from_slice(&[v, v, v]);
            }
            Ok(out)
        }
        other => composite_rgba_over_white(other.into_rgba8().as_raw()),
    }
}

/// Samples one RGB24 pixel from `src` in post-orientation coordinates `(x, y)` where:
/// - `Portrait`: `(rw, rh) = (sw, sh)`, `(sx, sy) = (x, y)`
/// - `Landscape` (90° clockwise): `(rw, rh) = (sh, sw)`, `(sx, sy) = (y, sh - 1 - x)`
#[inline]
fn sample_oriented(
    src: &[u8],
    sw: usize,
    sh: usize,
    orientation: Vc500wOrientation,
    x: usize,
    y: usize,
) -> [u8; 3] {
    let (sx, sy) = match orientation {
        Vc500wOrientation::Portrait => (x, y),
        Vc500wOrientation::Landscape => (y, sh - 1 - x),
    };
    let idx = (sy * sw + sx) * 3;
    [src[idx], src[idx + 1], src[idx + 2]]
}

fn orient_and_resize_bilinear(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    orientation: Vc500wOrientation,
    dst_w: u32,
    dst_h: u32,
) -> Result<Vec<u8>> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let (rw, rh) = match orientation {
        Vc500wOrientation::Portrait => (sw, sh),
        Vc500wOrientation::Landscape => (sh, sw),
    };
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let out_len = dw
        .checked_mul(dh)
        .and_then(|p| p.checked_mul(3))
        .context("输出图像超出体积限制")?;

    // Fast path: identity size after orientation (zero interpolation rounding).
    if rw == dw && rh == dh {
        if orientation == Vc500wOrientation::Portrait {
            let mut out = Vec::new();
            out.try_reserve_exact(out_len).context("图像内存分配失败")?;
            out.extend_from_slice(src);
            return Ok(out);
        }
        let mut out = Vec::new();
        out.try_reserve_exact(out_len).context("图像内存分配失败")?;
        for y in 0..dh {
            for x in 0..dw {
                out.extend_from_slice(&sample_oriented(src, sw, sh, orientation, x, y));
            }
        }
        return Ok(out);
    }

    let x_scale = rw as f64 / dw as f64;
    let y_scale = rh as f64 / dh as f64;
    let x_max = (rw - 1) as f64;
    let y_max = (rh - 1) as f64;

    let x_table: Vec<(usize, usize, f64)> = (0..dw)
        .map(|dx| {
            let fx = ((dx as f64 + 0.5) * x_scale - 0.5).clamp(0.0, x_max);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(rw - 1);
            (x0, x1, fx - x0 as f64)
        })
        .collect();

    let mut out = Vec::new();
    out.try_reserve_exact(out_len).context("图像内存分配失败")?;
    for dy in 0..dh {
        let fy = ((dy as f64 + 0.5) * y_scale - 0.5).clamp(0.0, y_max);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(rh - 1);
        let ty = fy - y0 as f64;
        let iy = 1.0 - ty;

        for &(x0, x1, tx) in &x_table {
            let ix = 1.0 - tx;
            let w00 = ix * iy;
            let w10 = tx * iy;
            let w01 = ix * ty;
            let w11 = tx * ty;

            let p00 = sample_oriented(src, sw, sh, orientation, x0, y0);
            let p10 = sample_oriented(src, sw, sh, orientation, x1, y0);
            let p01 = sample_oriented(src, sw, sh, orientation, x0, y1);
            let p11 = sample_oriented(src, sw, sh, orientation, x1, y1);

            for c in 0..3 {
                let blended = f64::from(p00[c]) * w00
                    + f64::from(p10[c]) * w10
                    + f64::from(p01[c]) * w01
                    + f64::from(p11[c]) * w11;
                out.push(blended.round().clamp(0.0, 255.0) as u8);
            }
        }
    }
    Ok(out)
}
