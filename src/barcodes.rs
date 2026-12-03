mod catalog;
mod databar;
mod databar_expanded;
mod databar_gf;
mod databar_limited;
#[cfg(test)]
mod databar_tests;
mod maxicode;
mod micro_qr;
mod micropdf417;
mod oned;
mod qr_common;
mod qr_model1;
#[cfg(test)]
mod qr_tests;
mod rmqr;
#[cfg(test)]
mod tests;
mod twod;
#[cfg(test)]
mod twod_tests;

pub use catalog::catalog;

use anyhow::{Result, ensure};
use catalog::{FormatSpec, find_format, is_databar, is_databar_expanded};
use databar::{DataBar14Variant, DataBarSymbol, encode_databar14};
use databar_expanded::encode_databar_expanded;
use databar_limited::encode_databar_limited;
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use oned::{
    NW7_GUARD_CHARS, append_hri_caption, encode_codabar, encode_code39, encode_itf, upc_ean_hri,
};
use rxing::{
    BarcodeFormat, BinaryBitmap, DecodeHints, EncodeHints, Luma8LuminanceSource, MultiFormatReader,
    MultiFormatWriter, RXingResultMetadataType, RXingResultMetadataValue, Reader, Writer,
    common::HybridBinarizer, datamatrix::encoder::SymbolShapeHint, maxicode::MaxiCodeReader,
    pdf417::encoder::Dimensions,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Cursor;
use twod::{generate_custom_2d, is_custom_2d, validate_2d_options};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct BarcodeInput {
    pub symbology: String,
    pub text: String,
    #[serde(default)]
    pub scale: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub include_text: bool,
    #[serde(default)]
    pub dpi: Option<u32>,
    #[serde(default)]
    pub narrow_bar_mm: Option<f64>,
    #[serde(default)]
    pub bar_height_mm: Option<f64>,
    #[serde(default)]
    pub check_digit: Option<bool>,
    #[serde(default)]
    pub wide_ratio: Option<f64>,
    #[serde(default)]
    pub nw7_start_code: Option<String>,
    #[serde(default)]
    pub nw7_stop_code: Option<String>,
    #[serde(default)]
    pub prepend_ai01: Option<bool>,
    #[serde(default)]
    pub stacked_segments: Option<u32>,
    #[serde(default)]
    pub qr_ec_level: Option<String>,
    #[serde(default)]
    pub qr_version: Option<u32>,
    #[serde(default)]
    pub charset: Option<String>,
    #[serde(default)]
    pub dm_shape: Option<String>,
    #[serde(default)]
    pub pdf417_cols: Option<u32>,
    #[serde(default)]
    pub pdf417_rows: Option<u32>,
    #[serde(default)]
    pub pdf417_ec_level: Option<u32>,
    #[serde(default)]
    pub pdf417_compact: Option<bool>,
    #[serde(default)]
    pub rmqr_size: Option<String>,
    #[serde(default)]
    pub maxicode_mode: Option<u32>,
    #[serde(default)]
    pub maxicode_postal: Option<String>,
    #[serde(default)]
    pub maxicode_country: Option<String>,
    #[serde(default)]
    pub maxicode_service: Option<String>,
}

pub struct GeneratedBarcode {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub effective_scale: u32,
    pub effective_height: u32,
    pub hri_text: Option<String>,
    pub warnings: Vec<String>,
}

fn validate_and_resolve_metrics(
    input: &BarcodeInput,
    spec: &FormatSpec,
) -> Result<(u32, Option<u32>)> {
    if let Some(dpi) = input.dpi {
        ensure!((150..=1200).contains(&dpi), "分辨率须在 150–1200 dpi 之间");
    }
    if input.narrow_bar_mm.is_some() || input.bar_height_mm.is_some() {
        ensure!(input.dpi.is_some(), "按毫米设定尺寸时须提供分辨率");
    }
    ensure!(
        !(input.narrow_bar_mm.is_some() && input.scale.is_some()),
        "窄条宽度与模块倍率只能二选一"
    );
    ensure!(
        !(input.bar_height_mm.is_some() && input.height.is_some()),
        "条码高度单位只能二选一"
    );

    let effective_scale = if let Some(mm) = input.narrow_bar_mm {
        let min_mm = if spec.id == "MAXICODE" { 0.5 } else { 0.1 };
        ensure!(
            mm.is_finite() && (min_mm..=25.0).contains(&mm),
            "窄条宽度须为 {min_mm}–25.0 mm"
        );
        let dpi = input.dpi.unwrap();
        let px = (mm * f64::from(dpi) / 25.4).round() as i64;
        ensure!(px >= 1, "窄条宽度过小，请增大宽度或提高分辨率");
        ensure!(px <= 128, "窄条宽度超出上限");
        px as u32
    } else {
        let s = input.scale.unwrap_or(3);
        ensure!((1..=8).contains(&s), "模块倍率须为 1–8");
        s
    };

    let effective_height = if let Some(mm) = input.bar_height_mm {
        ensure!(!spec.two_dimensional, "二维码不支持条码高度设置");
        ensure!(
            mm.is_finite() && (1.0..=1000.0).contains(&mm),
            "条码高度须为 1.0–1000.0 mm"
        );
        let dpi = input.dpi.unwrap();
        let px = (mm * f64::from(dpi) / 25.4).round() as i64;
        ensure!(px >= 8, "条码高度过小，请增大高度");
        ensure!(px <= 4000, "条码高度超出上限");
        Some(px as u32)
    } else if let Some(h) = input.height {
        ensure!((8..=1000).contains(&h), "条码高度超出范围");
        Some(h)
    } else {
        None
    };

    Ok((effective_scale, effective_height))
}

fn validate_symbology_options(input: &BarcodeInput, spec: &FormatSpec) -> Result<()> {
    let id = spec.id;
    let allows_check = matches!(id, "CODE_39" | "ITF" | "CODABAR") || is_databar(id);
    if input.check_digit.is_some() {
        ensure!(
            allows_check,
            if spec.two_dimensional {
                "二维码不支持校验位开关"
            } else {
                "当前码制固定包含校验位"
            }
        );
    }

    let allows_ratio = matches!(id, "CODE_39" | "ITF" | "CODABAR");
    if let Some(ratio) = input.wide_ratio {
        ensure!(allows_ratio, "当前码制不支持宽/窄条比");
        ensure!(
            ratio.is_finite()
                && ((ratio - 2.0).abs() < 1e-9
                    || (ratio - 2.5).abs() < 1e-9
                    || (ratio - 3.0).abs() < 1e-9),
            "宽/窄条比仅支持 2.0、2.5 或 3.0"
        );
    }

    if input.nw7_start_code.is_some() || input.nw7_stop_code.is_some() {
        ensure!(id == "CODABAR", "当前码制不支持起止码设置");
    }
    if input.prepend_ai01.is_some() {
        ensure!(is_databar(id), "当前码制不支持“在数据前面加上 (01)”");
    }
    if let Some(segs) = input.stacked_segments {
        ensure!(
            id == "GS1_DATABAR_EXPANDED_STACKED",
            "当前码制不支持水平符号数设置"
        );
        ensure!(
            (2..=20).contains(&segs) && segs.is_multiple_of(2),
            "水平符号数须为 2–20 的偶数"
        );
    }

    validate_2d_options(input, spec)?;

    if input.include_text {
        ensure!(
            !spec.two_dimensional,
            "二维码不支持内置文本，请改用文本对象"
        );
    }

    Ok(())
}

fn parse_nw7_code(opt: &Option<String>, label: &str) -> Result<Option<char>> {
    let Some(s) = opt else { return Ok(None) };
    let mut chars = s.chars();
    let ch = match (chars.next(), chars.next()) {
        (Some(c), None) => c.to_ascii_uppercase(),
        _ => anyhow::bail!("NW-7 {label}须为单个字符"),
    };
    ensure!(
        NW7_GUARD_CHARS.contains(&ch),
        "NW-7 {label}仅支持 A/B/C/D/T/N/*/E"
    );
    Ok(Some(ch))
}

/// Validates lossless encoding via `encoding_rs` and maps to `rxing`'s CharacterSet name.
fn resolve_qr_charset(charset: Option<&str>, text: &str) -> Result<String> {
    let name = charset.unwrap_or("UTF-8");
    match name.to_ascii_uppercase().as_str() {
        "UTF-8" | "UTF8" => Ok("UTF-8".into()),
        "GB2312" | "GBK" => {
            let (_, _, unmappable) = encoding_rs::GBK.encode(text);
            ensure!(!unmappable, "含当前编码不支持的字符");
            // rxing 0.9.4 maps CharacterSet::GB2312 to encoding_rs::GBK and emits ECI 29.
            Ok("gb2312".into())
        }
        "GB18030" => {
            let (_, _, unmappable) = encoding_rs::GB18030.encode(text);
            ensure!(!unmappable, "含当前编码不支持的字符");
            Ok("gb18030".into())
        }
        "SHIFT_JIS" | "SJIS" => {
            let (_, _, unmappable) = encoding_rs::SHIFT_JIS.encode(text);
            ensure!(!unmappable, "含当前编码不支持的字符");
            Ok("shift_jis".into())
        }
        "ISO-8859-1" | "LATIN1" => {
            ensure!(
                text.chars().all(|c| (c as u32) <= 0xFF),
                "含当前编码不支持的字符"
            );
            Ok("iso-8859-1".into())
        }
        _ => anyhow::bail!("不支持的字符编码：{name}"),
    }
}

fn oned_quiet_y(scale: u32) -> u32 {
    (scale * 2).clamp(2, 6)
}

fn rxing_2d_quiet_modules(id: &str) -> u32 {
    match id {
        "QR_CODE" => 4,
        "PDF_417" => 2,
        "DATA_MATRIX" | "AZTEC" => 1,
        _ => 2,
    }
}

fn rasterize_databar(
    symbol: &DataBarSymbol,
    scale: u32,
    include_text: bool,
) -> Result<(GrayImage, u32)> {
    let quiet_x = 10 * scale;
    let quiet_top = oned_quiet_y(scale);
    let quiet_bottom = if include_text { 0 } else { quiet_top };
    let bars_w = symbol.width * scale;
    let bars_h: u32 = symbol.rows.iter().map(|r| r.height_px).sum();
    let w = bars_w + 2 * quiet_x;
    let h = bars_h + quiet_top + quiet_bottom;
    ensure!(u64::from(w) * u64::from(h) <= 4_000_000, "条码图像过大");

    let mut image = GrayImage::from_pixel(w, h, Luma([255]));
    let mut y_cursor = quiet_top;
    for row in &symbol.rows {
        for (x, &dark) in row.modules.iter().enumerate() {
            if dark {
                let x0 = quiet_x + (x as u32) * scale;
                for dy in 0..row.height_px {
                    for dx in 0..scale {
                        image.put_pixel(x0 + dx, y_cursor + dy, Luma([0]));
                    }
                }
            }
        }
        y_cursor += row.height_px;
    }
    Ok((image, bars_h))
}

fn rasterize_oned_pixels(
    pixels: &[bool],
    narrow_px: u32,
    height_px: u32,
    include_text: bool,
) -> Result<GrayImage> {
    let quiet_x = 10 * narrow_px;
    let quiet_top = oned_quiet_y(narrow_px);
    let quiet_bottom = if include_text { 0 } else { quiet_top };
    let w = (pixels.len() as u32) + 2 * quiet_x;
    let h = height_px + quiet_top + quiet_bottom;
    ensure!(u64::from(w) * u64::from(h) <= 4_000_000, "条码图像过大");

    let mut image = GrayImage::from_pixel(w, h, Luma([255]));
    for (x, &dark) in pixels.iter().enumerate() {
        if dark {
            let px = quiet_x + x as u32;
            for y in quiet_top..quiet_top + height_px {
                image.put_pixel(px, y, Luma([0]));
            }
        }
    }
    Ok(image)
}

fn encode_png(image: GrayImage) -> Result<(Vec<u8>, u32, u32)> {
    let (w, h) = image.dimensions();
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(image).write_to(&mut png, ImageFormat::Png)?;
    Ok((png.into_inner(), w, h))
}

pub fn generate(input: &BarcodeInput) -> Result<(Vec<u8>, u32, u32)> {
    let generated = generate_detailed(input)?;
    Ok((generated.png, generated.width, generated.height))
}

fn generate_databar_item(
    spec: &FormatSpec,
    input: &BarcodeInput,
    scale: u32,
    requested_height: Option<u32>,
) -> Result<GeneratedBarcode> {
    let check_digit = input.check_digit.unwrap_or(true);
    let prepend_ai01 = input.prepend_ai01.unwrap_or(false);
    let symbol = match spec.id {
        "GS1_DATABAR_OMNIDIRECTIONAL" => encode_databar14(
            DataBar14Variant::Omnidirectional,
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
        )?,
        "GS1_DATABAR_TRUNCATED" => encode_databar14(
            DataBar14Variant::Truncated,
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
        )?,
        "GS1_DATABAR_STACKED" => encode_databar14(
            DataBar14Variant::Stacked,
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
        )?,
        "GS1_DATABAR_STACKED_OMNIDIRECTIONAL" => encode_databar14(
            DataBar14Variant::StackedOmnidirectional,
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
        )?,
        "GS1_DATABAR_LIMITED" => encode_databar_limited(
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
        )?,
        "GS1_DATABAR_EXPANDED" => encode_databar_expanded(
            false,
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
            None,
        )?,
        "GS1_DATABAR_EXPANDED_STACKED" => encode_databar_expanded(
            true,
            &input.text,
            scale,
            requested_height,
            check_digit,
            prepend_ai01,
            input.stacked_segments,
        )?,
        _ => unreachable!(),
    };
    let (mut img, bars_h) = rasterize_databar(&symbol, scale, input.include_text)?;
    if input.include_text {
        img = append_hri_caption(&img, &symbol.hri_text, scale)?;
    }
    let (png, width, height) = encode_png(img)?;
    Ok(GeneratedBarcode {
        png,
        width,
        height,
        effective_scale: scale,
        effective_height: bars_h,
        hri_text: Some(symbol.hri_text),
        warnings: symbol.warnings,
    })
}

pub fn generate_detailed(input: &BarcodeInput) -> Result<GeneratedBarcode> {
    ensure!(
        !input.text.is_empty() && input.text.len() <= 2048,
        "条码内容不能为空或过长"
    );
    let spec = find_format(&input.symbology).ok_or_else(|| anyhow::anyhow!("不支持的条码类型"))?;

    validate_symbology_options(input, spec)?;
    let (scale, requested_height) = validate_and_resolve_metrics(input, spec)?;

    if !spec.two_dimensional && spec.id != "GS1_128" && !is_databar_expanded(spec.id) {
        ensure!(input.text.len() <= 120, "一维条码最多 120 字符");
    }

    if is_databar(spec.id) {
        return generate_databar_item(spec, input, scale, requested_height);
    }
    if is_custom_2d(spec.id) {
        let (img, effective_scale, effective_height) = generate_custom_2d(spec, input, scale)?;
        let (png, width, height) = encode_png(img)?;
        return Ok(GeneratedBarcode {
            png,
            width,
            height,
            effective_scale,
            effective_height,
            hri_text: None,
            warnings: Vec::new(),
        });
    }

    let bar_h = requested_height.unwrap_or(60);
    let use_custom_1d = match spec.id {
        "CODE_39" | "ITF" => input.check_digit == Some(true) || input.wide_ratio.is_some(),
        "CODABAR" => {
            input.check_digit == Some(true)
                || input.wide_ratio.is_some()
                || input.nw7_start_code.is_some()
                || input.nw7_stop_code.is_some()
        }
        _ => false,
    };
    if use_custom_1d {
        let row = match spec.id {
            "CODE_39" => encode_code39(
                &input.text,
                scale,
                input.wide_ratio.unwrap_or(2.0),
                input.check_digit.unwrap_or(false),
            )?,
            "ITF" => encode_itf(
                &input.text,
                scale,
                input.wide_ratio.unwrap_or(3.0),
                input.check_digit.unwrap_or(false),
            )?,
            "CODABAR" => encode_codabar(
                &input.text,
                scale,
                input.wide_ratio.unwrap_or(2.0),
                input.check_digit.unwrap_or(false),
                parse_nw7_code(&input.nw7_start_code, "起始码")?,
                parse_nw7_code(&input.nw7_stop_code, "终止码")?,
            )?,
            _ => unreachable!(),
        };
        let mut img = rasterize_oned_pixels(&row.pixels, scale, bar_h, input.include_text)?;
        if input.include_text {
            img = append_hri_caption(&img, &row.hri_text, scale)?;
        }
        let (png, width, height) = encode_png(img)?;
        return Ok(GeneratedBarcode {
            png,
            width,
            height,
            effective_scale: scale,
            effective_height: bar_h,
            hri_text: Some(row.hri_text),
            warnings: Vec::new(),
        });
    }

    let contents = if spec.id == "GS1_128" {
        gs1_content(&input.text)?
    } else {
        input.text.clone()
    };
    if spec.id == "CODE_128" {
        ensure!(input.text.is_ascii(), "Code 128 仅支持英文数字与符号");
    }

    let format = match spec.id {
        "CODE_128" | "GS1_128" => BarcodeFormat::CODE_128,
        "CODE_39" => BarcodeFormat::CODE_39,
        "CODE_93" => BarcodeFormat::CODE_93,
        "EAN_13" => BarcodeFormat::EAN_13,
        "EAN_8" => BarcodeFormat::EAN_8,
        "UPC_A" => BarcodeFormat::UPC_A,
        "UPC_E" => BarcodeFormat::UPC_E,
        "ITF" => BarcodeFormat::ITF,
        "CODABAR" => BarcodeFormat::CODABAR,
        "TELEPEN" => BarcodeFormat::TELEPEN,
        "QR_CODE" => BarcodeFormat::QR_CODE,
        "DATA_MATRIX" => BarcodeFormat::DATA_MATRIX,
        "PDF_417" => BarcodeFormat::PDF_417,
        "AZTEC" => BarcodeFormat::AZTEC,
        _ => unreachable!(),
    };

    let mut hints = EncodeHints {
        Margin: Some("0".into()),
        ..Default::default()
    };
    if spec.two_dimensional {
        hints.CharacterSet = Some("UTF-8".into());
    }
    match spec.id {
        "QR_CODE" => {
            hints.CharacterSet = Some(resolve_qr_charset(input.charset.as_deref(), &input.text)?);
            if let Some(ec) = &input.qr_ec_level {
                hints.ErrorCorrection = Some(ec.clone());
            }
            if let Some(version) = input.qr_version {
                hints.QrVersion = Some(version.to_string());
            }
        }
        "DATA_MATRIX" => {
            if let Some(shape) = &input.dm_shape {
                hints.DataMatrixShape = Some(match shape.as_str() {
                    "square" => SymbolShapeHint::FORCE_SQUARE,
                    "rectangle" => SymbolShapeHint::FORCE_RECTANGLE,
                    _ => SymbolShapeHint::FORCE_NONE,
                });
            }
        }
        "PDF_417" => {
            if let Some(ec) = input.pdf417_ec_level {
                hints.ErrorCorrection = Some(ec.to_string());
            }
            if let Some(compact) = input.pdf417_compact {
                hints.Pdf417Compact = Some(compact.to_string());
            }
            if input.pdf417_cols.is_some() || input.pdf417_rows.is_some() {
                let min_cols = input.pdf417_cols.unwrap_or(1) as usize;
                let max_cols = input.pdf417_cols.unwrap_or(30) as usize;
                let min_rows = input.pdf417_rows.unwrap_or(3) as usize;
                let max_rows = input.pdf417_rows.unwrap_or(90) as usize;
                hints.Pdf417Dimensions =
                    Some(Dimensions::new(min_cols, max_cols, min_rows, max_rows));
            }
        }
        _ => {}
    }

    let matrix = MultiFormatWriter
        .encode_with_hints(
            &contents,
            &format,
            0,
            if spec.two_dimensional {
                0
            } else {
                bar_h as i32
            },
            &hints,
        )
        .map_err(|_| match spec.id {
            "QR_CODE" if input.qr_version.is_some() => {
                anyhow::anyhow!("QR 版本容量不足，请调大版本或改自动")
            }
            "DATA_MATRIX" if input.dm_shape.as_deref() == Some("rectangle") => {
                anyhow::anyhow!("内容超出长方形 Data Matrix 容量")
            }
            "PDF_417" if input.pdf417_cols.is_some() || input.pdf417_rows.is_some() => {
                anyhow::anyhow!("PDF417 行列数容量不足，请调大或改自动")
            }
            _ => anyhow::anyhow!("条码内容不符合当前码制要求"),
        })?;

    let mut image = if spec.two_dimensional {
        let quiet = rxing_2d_quiet_modules(spec.id);
        let w = (matrix.width() + 2 * quiet) * scale;
        let h = (matrix.height() + 2 * quiet) * scale;
        ensure!(u64::from(w) * u64::from(h) <= 4_000_000, "条码图像过大");
        let mut img = GrayImage::from_pixel(w, h, Luma([255]));
        for y in 0..matrix.height() {
            for x in 0..matrix.width() {
                if matrix.get(x, y) {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(
                                (x + quiet) * scale + dx,
                                (y + quiet) * scale + dy,
                                Luma([0]),
                            );
                        }
                    }
                }
            }
        }
        img
    } else {
        let quiet_x = 10_u32;
        let quiet_top = oned_quiet_y(scale);
        let quiet_bottom = if input.include_text { 0 } else { quiet_top };
        let w = (matrix.width() + 2 * quiet_x) * scale;
        let h = matrix.height() + quiet_top + quiet_bottom;
        ensure!(u64::from(w) * u64::from(h) <= 4_000_000, "条码图像过大");
        let mut img = GrayImage::from_pixel(w, h, Luma([255]));
        for y in 0..matrix.height() {
            for x in 0..matrix.width() {
                if matrix.get(x, y) {
                    for dx in 0..scale {
                        img.put_pixel((x + quiet_x) * scale + dx, y + quiet_top, Luma([0]));
                    }
                }
            }
        }
        img
    };

    let hri_text = if spec.two_dimensional {
        None
    } else if spec.id == "GS1_128" {
        Some(input.text.replace("<GS>", " ").replace('\u{1d}', " "))
    } else if matches!(spec.id, "EAN_13" | "EAN_8" | "UPC_A") {
        Some(upc_ean_hri(spec.id, &input.text))
    } else {
        Some(input.text.clone())
    };

    if input.include_text
        && let Some(ref hri) = hri_text
    {
        image = append_hri_caption(&image, hri, scale)?;
    }

    let (png, width, height) = encode_png(image)?;
    Ok(GeneratedBarcode {
        png,
        width,
        height,
        effective_scale: scale,
        effective_height: if spec.two_dimensional {
            matrix.height() * scale
        } else {
            bar_h
        },
        hri_text,
        warnings: Vec::new(),
    })
}

pub fn decode(payload: &[u8]) -> Result<Value> {
    let (image, mut warnings) = crate::imaging::decode_grayscale(payload, 4_000_000)?;
    let (width, height) = image.dimensions();
    let raw = image.into_raw();
    // rxing 0.9.4 helpers::detect_multiple_in_luma uses HybridBinarizer.
    // TryHarder enables full-height scan lines needed for stacked GS1 DataBar symbols.
    let mut hints = DecodeHints {
        AssumeGs1: Some(true),
        TryHarder: Some(true),
        ..Default::default()
    };
    let mut found =
        rxing::helpers::detect_multiple_in_luma_with_hints(raw.clone(), width, height, &mut hints)
            .unwrap_or_default();
    if found.is_empty()
        && let Ok(src) = Luma8LuminanceSource::new(raw.clone(), width, height)
    {
        let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(src));
        let pure_hints = DecodeHints {
            PureBarcode: Some(true),
            TryHarder: Some(true),
            ..Default::default()
        };
        if let Ok(r) = MultiFormatReader::default().decode_with_hints(&mut bitmap, &pure_hints) {
            found.push(r);
        } else if let Ok(src2) = Luma8LuminanceSource::new(raw, width, height) {
            let mut bitmap2 = BinaryBitmap::new(HybridBinarizer::new(src2));
            if let Ok(r) =
                MaxiCodeReader::default().decode_with_hints(&mut bitmap2, &DecodeHints::default())
            {
                found.push(r);
            }
        }
    }
    let results: Vec<Value> = found
        .into_iter()
        .take(32)
        .map(|r| {
            let identifier = match r
                .getRXingResultMetadata()
                .get(&RXingResultMetadataType::SYMBOLOGY_IDENTIFIER)
            {
                Some(RXingResultMetadataValue::SymbologyIdentifier(value)) => Some(value.as_str()),
                _ => None,
            };
            let format = *r.getBarcodeFormat();
            let gs1_128 = format == BarcodeFormat::CODE_128 && identifier == Some("]C1");
            let databar = matches!(format, BarcodeFormat::RSS_14 | BarcodeFormat::RSS_EXPANDED);
            let text = if gs1_128 {
                r.getText().strip_prefix("]C1").unwrap_or(r.getText())
            } else {
                r.getText()
            };
            let symbology = if gs1_128 {
                "GS1_128".to_owned()
            } else if format == BarcodeFormat::RECTANGULAR_MICRO_QR_CODE {
                "RMQR_CODE".to_owned()
            } else {
                format!("{format:?}")
            };
            json!({
                "symbology": symbology,
                "text": text,
                "display_text": text.replace('\u{1d}', "<GS>"),
                "raw_text": r.getText(),
                "symbology_identifier": identifier,
                "gs1": if format == BarcodeFormat::CODE_128 {
                    Some(gs1_128)
                } else if databar {
                    Some(true)
                } else {
                    None
                }
            })
        })
        .collect();
    if results.is_empty() {
        warnings.push("未识别到条码，请裁剪或换清晰图片重试".into());
    }
    Ok(json!({"results":results,"warnings":warnings}))
}

// GS1-128 carrier encoding only. Application-identifier validation remains the
// responsibility of the caller; parentheses belong to HRI, not this input syntax.
fn gs1_content(input: &str) -> Result<String> {
    let raw = input.replace("<GS>", "\u{1d}");
    ensure!(
        !raw.is_empty()
            && raw.bytes().all(|b| b == 0x1d
                || (b.is_ascii_graphic() && b != b'(' && b != b')')
                || b == b' '),
        "请输入不含括号的 GS1 内容，分隔用 <GS>"
    );
    ensure!(
        raw.bytes().filter(|b| *b != 0x1d).count() <= 48,
        "GS1-128 最多 48 个数据字符"
    );
    for part in raw.split('\u{1d}') {
        ensure!(
            part.len() >= 2 && part.as_bytes()[..2].iter().all(u8::is_ascii_digit),
            "每段须以两位 AI 数字开头"
        );
    }
    // Verified in rxing 0.9.4 Code128Writer::ESCAPE_FNC_1, not literal Latin-1 text.
    Ok(format!("\u{00f1}{}", raw.replace('\u{1d}', "\u{00f1}")))
}
