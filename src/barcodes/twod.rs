//! Validation and dispatch coordinator for 2D barcode symbologies.

use super::{
    BarcodeInput,
    catalog::FormatSpec,
    maxicode::encode_maxicode,
    micro_qr::encode_micro_qr,
    micropdf417::encode_micropdf417,
    qr_model1::encode_qr_model1,
    rmqr::{encode_rmqr, find_rmqr_size},
};
use anyhow::{Result, bail, ensure};
use image::GrayImage;

pub(crate) fn is_custom_2d(id: &str) -> bool {
    matches!(
        id,
        "MICRO_QR_CODE" | "RMQR_CODE" | "MAXICODE" | "MICRO_PDF_417" | "QR_CODE_MODEL_1"
    )
}

/// Validates all 2D symbology options (both built-in `rxing` 2D formats and in-house 2D encoders).
pub(crate) fn validate_2d_options(input: &BarcodeInput, spec: &FormatSpec) -> Result<()> {
    let id = spec.id;

    if let Some(ec) = &input.qr_ec_level {
        match id {
            "QR_CODE" | "QR_CODE_MODEL_1" => ensure!(
                matches!(ec.as_str(), "L" | "M" | "Q" | "H"),
                "QR 纠错级别仅支持 L、M、Q、H"
            ),
            "MICRO_QR_CODE" => ensure!(
                matches!(ec.as_str(), "L" | "M" | "Q"),
                "纠错级别仅支持 L、M、Q"
            ),
            "RMQR_CODE" => ensure!(
                matches!(ec.as_str(), "M" | "H"),
                "rMQR 纠错级别仅支持 M 或 H"
            ),
            _ => bail!("当前码制不支持纠错级别设置"),
        }
    }

    if let Some(v) = input.qr_version {
        match id {
            "QR_CODE" => ensure!((1..=40).contains(&v), "QR 版本须为 1–40"),
            "MICRO_QR_CODE" => ensure!((1..=4).contains(&v), "Micro QR 版本须为 1–4"),
            "QR_CODE_MODEL_1" => ensure!((1..=14).contains(&v), "QR Model 1 版本须为 1–14"),
            _ => bail!("当前码制不支持版本设置"),
        }
    }

    if input.charset.is_some() {
        ensure!(
            matches!(id, "QR_CODE" | "RMQR_CODE"),
            "当前码制不支持字符编码设置"
        );
    }

    if let Some(size) = &input.rmqr_size {
        ensure!(id == "RMQR_CODE", "该选项仅适用于 rMQR Code");
        ensure!(find_rmqr_size(size).is_some(), "不支持的 rMQR 尺寸：{size}");
    }

    if let Some(shape) = &input.dm_shape {
        ensure!(id == "DATA_MATRIX", "符号外形仅适用于 Data Matrix");
        ensure!(
            matches!(shape.as_str(), "auto" | "square" | "rectangle"),
            "符号外形仅支持自动、正方形或长方形"
        );
    }

    if input.pdf417_cols.is_some() || input.pdf417_rows.is_some() {
        ensure!(
            matches!(id, "PDF_417" | "MICRO_PDF_417"),
            "该码制不支持此选项"
        );
    }
    if input.pdf417_ec_level.is_some() || input.pdf417_compact.is_some() {
        ensure!(id == "PDF_417", "该选项仅适用于 PDF417");
    }
    if id == "PDF_417" {
        if let Some(cols) = input.pdf417_cols {
            ensure!((1..=30).contains(&cols), "PDF417 列数须为 1–30");
        }
        if let Some(rows) = input.pdf417_rows {
            ensure!((3..=90).contains(&rows), "PDF417 行数须为 3–90");
        }
        if let (Some(cols), Some(rows)) = (input.pdf417_cols, input.pdf417_rows) {
            ensure!(cols * rows <= 928, "PDF417 行列数乘积不能超过 928");
        }
        if let Some(ec) = input.pdf417_ec_level {
            ensure!(ec <= 8, "PDF417 纠错级别须为 0–8");
        }
    } else if id == "MICRO_PDF_417" {
        if let Some(cols) = input.pdf417_cols {
            ensure!((1..=4).contains(&cols), "MicroPDF417 列数须为 1–4");
        }
        if let Some(rows) = input.pdf417_rows {
            ensure!((4..=44).contains(&rows), "行数须为 4–44");
        }
    }

    let has_carrier = input.maxicode_postal.is_some()
        || input.maxicode_country.is_some()
        || input.maxicode_service.is_some();
    if input.maxicode_mode.is_some() || has_carrier {
        ensure!(id == "MAXICODE", "该选项仅适用于 MaxiCode");
    }
    if id == "MAXICODE" {
        let mode = input.maxicode_mode.unwrap_or(4);
        ensure!(matches!(mode, 2..=5), "模式仅支持 2、3、4 或 5");
        if has_carrier {
            ensure!(
                matches!(mode, 2 | 3),
                "邮编、国家码与服务类仅适用于模式 2/3"
            );
        }
    }

    Ok(())
}

/// Generates one of the 5 in-house 2D barcode formats.
/// Returns `(image, effective_scale, effective_height)`.
pub(crate) fn generate_custom_2d(
    spec: &FormatSpec,
    input: &BarcodeInput,
    scale: u32,
) -> Result<(GrayImage, u32, u32)> {
    match spec.id {
        "MICRO_QR_CODE" => {
            let (img, sym_h) = encode_micro_qr(
                &input.text,
                input.qr_version,
                input.qr_ec_level.as_deref(),
                scale,
            )?;
            Ok((img, scale, sym_h))
        }
        "RMQR_CODE" => {
            let (img, sym_h) = encode_rmqr(
                &input.text,
                input.rmqr_size.as_deref(),
                input.qr_ec_level.as_deref(),
                input.charset.as_deref(),
                scale,
            )?;
            Ok((img, scale, sym_h))
        }
        "MAXICODE" => {
            let mode = input.maxicode_mode.unwrap_or(4);
            let cell_w = if input.narrow_bar_mm.is_some() {
                scale
            } else {
                // Map px scale 1..=8 -> even cell width 6..=20 so concentric finder rings stay crisp.
                6 + (scale - 1) * 2
            };
            let (img, sym_h) = encode_maxicode(
                &input.text,
                mode,
                input.maxicode_postal.as_deref(),
                input.maxicode_country.as_deref(),
                input.maxicode_service.as_deref(),
                cell_w,
            )?;
            Ok((img, cell_w, sym_h))
        }
        "MICRO_PDF_417" => {
            let cols = input.pdf417_cols.map(|c| c as usize);
            let rows = input.pdf417_rows.map(|r| r as usize);
            let (img, sym_h) = encode_micropdf417(&input.text, cols, rows, scale)?;
            Ok((img, scale, sym_h))
        }
        "QR_CODE_MODEL_1" => {
            let (img, sym_h) = encode_qr_model1(
                &input.text,
                input.qr_version,
                input.qr_ec_level.as_deref(),
                scale,
            )?;
            Ok((img, scale, sym_h))
        }
        _ => unreachable!("unexpected custom 2D symbology {}", spec.id),
    }
}
