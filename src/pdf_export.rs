#[path = "pdf_export_shape.rs"]
mod shape;

pub use shape::PdfOrientation;

use crate::{editor_store::shape::validate_label_shape, print_profiles::LabelShape};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use image::{DynamicImage, ImageDecoder, Limits};
use pdf_writer::{Filter, Finish, Name, Pdf, Rect, Ref};
use serde::Deserialize;
use shape::{PdfPageShapeContext, build_page_content};
use std::io::Write;

const MAX_MONO_PDF_INPUT_BYTES: usize = 20 * 1024 * 1024;
const MAX_COLOR_PDF_INPUT_BYTES: usize = crate::imaging::MAX_COLOR_SOURCE_BYTES;
const MAX_PDF_RASTER_BUDGET: usize = 48 * 1024 * 1024;
const MAX_PDF_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfColorMode {
    #[default]
    #[serde(alias = "monochrome_1bit")]
    Monochrome,
    #[serde(
        alias = "full_color",
        alias = "full_color_rgb24",
        alias = "bicolor_black_red"
    )]
    Color,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PdfPage {
    pub png_base64: String,
    pub width_mm: f32,
    pub height_mm: f32,
    #[serde(default)]
    pub label_shape: Option<LabelShape>,
    #[serde(default)]
    pub orientation: Option<PdfOrientation>,
    #[serde(default)]
    pub upright_bitmap: Option<bool>,
    #[serde(default)]
    pub clip_to_shape: Option<bool>,
    #[serde(default)]
    pub draw_outline: Option<bool>,
}

impl PdfPage {
    pub fn new(png_base64: String, width_mm: f32, height_mm: f32) -> Self {
        Self {
            png_base64,
            width_mm,
            height_mm,
            ..Default::default()
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PdfInput {
    pub pages: Vec<PdfPage>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub color_mode: PdfColorMode,
    #[serde(default)]
    pub label_shape: Option<LabelShape>,
    #[serde(default)]
    pub orientation: Option<PdfOrientation>,
    #[serde(default)]
    pub upright_bitmap: Option<bool>,
    #[serde(default)]
    pub clip_to_shape: Option<bool>,
    #[serde(default)]
    pub draw_outline: Option<bool>,
}

pub fn export(input: &PdfInput) -> Result<Vec<u8>> {
    match input.color_mode {
        PdfColorMode::Monochrome => export_monochrome(input),
        PdfColorMode::Color => export_color(input),
    }
}

fn validate_common(input: &PdfInput) -> Result<()> {
    ensure!(
        !input.pages.is_empty() && input.pages.len() <= 100,
        "PDF 须为 1–100 张"
    );
    ensure!(input.title.len() <= 200, "标题过长");
    if let Some(shape) = &input.label_shape {
        validate_label_shape(shape)?;
    }
    for page in &input.pages {
        if let Some(shape) = &page.label_shape {
            validate_label_shape(shape)?;
        }
    }
    Ok(())
}

fn validate_page_mm(item: &PdfPage) -> Result<(f32, f32)> {
    ensure!(
        item.width_mm.is_finite()
            && item.height_mm.is_finite()
            && (1.0..=2000.0).contains(&item.width_mm)
            && (1.0..=2000.0).contains(&item.height_mm),
        "PDF 页面尺寸无效"
    );
    Ok((item.width_mm * 72.0 / 25.4, item.height_mm * 72.0 / 25.4))
}

fn page_shape_context<'a>(
    input: &'a PdfInput,
    item: &'a PdfPage,
    wpt: f32,
    hpt: f32,
    color_rgb: bool,
) -> PdfPageShapeContext<'a> {
    let shape = item.label_shape.as_ref().or(input.label_shape.as_ref());
    PdfPageShapeContext {
        width_mm: f64::from(item.width_mm),
        height_mm: f64::from(item.height_mm),
        wpt,
        hpt,
        orientation: item.orientation.or(input.orientation).unwrap_or_default(),
        upright_bitmap: item
            .upright_bitmap
            .or(input.upright_bitmap)
            .unwrap_or(false),
        shape,
        clip_to_shape: item.clip_to_shape.or(input.clip_to_shape).unwrap_or(true),
        draw_outline: item.draw_outline.or(input.draw_outline).unwrap_or(false),
        color_rgb,
    }
}

fn export_monochrome(input: &PdfInput) -> Result<Vec<u8>> {
    validate_common(input)?;
    let mut pdf = Pdf::new();
    let page_ids: Vec<Ref> = (0..input.pages.len())
        .map(|i| Ref::new(3 + i as i32 * 3))
        .collect();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2))
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);
    let mut total = 0usize;
    let mut raster_budget = 0usize;
    for (n, item) in input.pages.iter().enumerate() {
        let (wpt, hpt) = validate_page_mm(item)?;
        let png = STANDARD.decode(&item.png_base64)?;
        total += png.len();
        ensure!(total <= MAX_MONO_PDF_INPUT_BYTES, "PDF 输入超过 20 MB");
        let mut limits = Limits::default();
        limits.max_alloc = Some(64 * 1024 * 1024);
        limits.max_image_width = Some(20_000);
        limits.max_image_height = Some(20_000);
        let decoder = crate::imaging::open_png_decoder(&png, limits)?;
        ensure!(
            !decoder
                .is_apng()
                .map_err(|err| crate::imaging::map_image_error(err, "PNG 图像无法读取"))?,
            "PDF 不支持动态图片"
        );
        let (w, h) = decoder.dimensions();
        ensure!(
            u64::from(w) * u64::from(h) <= 16_000_000 && w > 0 && h > 0,
            "图片尺寸超过限制"
        );
        raster_budget = raster_budget
            .checked_add(w.div_ceil(8) as usize * h as usize + 2048)
            .ok_or_else(|| anyhow::anyhow!("PDF 体积超出限制"))?;
        ensure!(
            raster_budget <= MAX_PDF_RASTER_BUDGET,
            "PDF 体积超过 48 MB，请分批导出"
        );
        let rgba = crate::imaging::finish_image_decode(decoder)?.into_rgba8();
        // Pack exact already-previewed monochrome values; never re-dither during PDF export.
        let stride = w.div_ceil(8) as usize;
        let mut bits = vec![0u8; stride * h as usize];
        for y in 0..h {
            for x in 0..w {
                let pixel = rgba.get_pixel(x, y).0;
                ensure!(
                    pixel[3] == 255
                        && pixel[0] == pixel[1]
                        && pixel[1] == pixel[2]
                        && matches!(pixel[0], 0 | 255),
                    "PDF 导出需要纯黑白图片"
                );
                if pixel[0] == 255 {
                    bits[y as usize * stride + x as usize / 8] |= 0x80 >> (x % 8);
                }
            }
        }
        let page = page_ids[n];
        let image_id = Ref::new(page.get() + 1);
        let content_id = Ref::new(page.get() + 2);
        let mut writer = pdf.page(page);
        writer
            .parent(Ref::new(2))
            .media_box(Rect::new(0., 0., wpt, hpt))
            .contents(content_id);
        writer
            .resources()
            .x_objects()
            .pair(Name(b"Label"), image_id);
        writer.finish();
        let mut image = pdf.image_xobject(image_id, &bits);
        image
            .width(w as i32)
            .height(h as i32)
            .bits_per_component(1)
            .interpolate(false);
        image.color_space().device_gray();
        image.finish();
        let ctx = page_shape_context(input, item, wpt, hpt, false);
        pdf.stream(content_id, &build_page_content(&ctx));
    }
    let result = pdf.finish();
    ensure!(result.len() <= MAX_PDF_OUTPUT_BYTES, "PDF 输出超过 64 MB");
    Ok(result)
}

/// Exports 8-bit `DeviceRGB` + `FlateDecode` PDF pages with exact millimeter `/MediaBox` geometry.
/// Preserves full RGB color without grayscale conversion or dithering; alpha is composited over white.
pub fn export_color(input: &PdfInput) -> Result<Vec<u8>> {
    validate_common(input)?;
    let mut pdf = Pdf::new();
    let page_ids: Vec<Ref> = (0..input.pages.len())
        .map(|i| Ref::new(3 + i as i32 * 3))
        .collect();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2))
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);
    let mut total = 0usize;
    let mut raster_budget = 0usize;
    for (n, item) in input.pages.iter().enumerate() {
        let (wpt, hpt) = validate_page_mm(item)?;
        let png = STANDARD.decode(&item.png_base64)?;
        total = total
            .checked_add(png.len())
            .ok_or_else(|| anyhow::anyhow!("PDF 输入超过 40 MB"))?;
        ensure!(total <= MAX_COLOR_PDF_INPUT_BYTES, "PDF 输入超过 40 MB");
        let mut limits = Limits::default();
        limits.max_alloc = Some(crate::imaging::DECODE_BUDGET);
        limits.max_image_width = Some(crate::imaging::MAX_EDGE);
        limits.max_image_height = Some(crate::imaging::MAX_EDGE);
        let decoder = crate::imaging::open_png_decoder(&png, limits)?;
        ensure!(
            !decoder
                .is_apng()
                .map_err(|err| crate::imaging::map_image_error(err, "PNG 图像无法读取"))?,
            "PDF 不支持动态图片"
        );
        let (w, h) = decoder.dimensions();
        ensure!(
            u64::from(w) * u64::from(h) <= crate::imaging::MAX_PIXELS && w > 0 && h > 0,
            "图片尺寸超过限制"
        );
        ensure!(
            decoder.total_bytes() <= crate::imaging::DECODE_BUDGET,
            "图片解码内存超出限制"
        );
        let decoded = crate::imaging::finish_image_decode(decoder)?;
        let rgb_bytes: Vec<u8> = match decoded {
            DynamicImage::ImageRgb8(rgb) => rgb.into_raw(),
            DynamicImage::ImageLuma8(gray) => DynamicImage::ImageLuma8(gray).into_rgb8().into_raw(),
            other => {
                let rgba = other.into_rgba8();
                let mut out = Vec::with_capacity((w as usize) * (h as usize) * 3);
                for &px in rgba.as_raw().as_chunks::<4>().0 {
                    out.extend_from_slice(&crate::imaging::composite_over_white(px));
                }
                out
            }
        };
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&rgb_bytes)?;
        let compressed = encoder.finish()?;
        raster_budget = raster_budget
            .checked_add(compressed.len() + 2048)
            .ok_or_else(|| anyhow::anyhow!("PDF 体积超出限制"))?;
        ensure!(
            raster_budget <= MAX_PDF_RASTER_BUDGET,
            "PDF 体积超过 48 MB，请分批导出"
        );

        let page = page_ids[n];
        let image_id = Ref::new(page.get() + 1);
        let content_id = Ref::new(page.get() + 2);
        let mut writer = pdf.page(page);
        writer
            .parent(Ref::new(2))
            .media_box(Rect::new(0., 0., wpt, hpt))
            .contents(content_id);
        writer
            .resources()
            .x_objects()
            .pair(Name(b"Label"), image_id);
        writer.finish();
        let mut image = pdf.image_xobject(image_id, &compressed);
        image
            .width(w as i32)
            .height(h as i32)
            .bits_per_component(8)
            .interpolate(false);
        image.filter(Filter::FlateDecode);
        image.color_space().device_rgb();
        image.finish();
        let ctx = page_shape_context(input, item, wpt, hpt, true);
        pdf.stream(content_id, &build_page_content(&ctx));
    }
    let result = pdf.finish();
    ensure!(result.len() <= MAX_PDF_OUTPUT_BYTES, "PDF 输出超过 64 MB");
    Ok(result)
}
