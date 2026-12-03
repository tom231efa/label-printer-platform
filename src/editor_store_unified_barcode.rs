//! Shared schema v3 validators for datetime fields, barcode objects/options,
//! and table-cell barcode/image payloads.
use super::{
    JsonMap, MAX_TEXT_CONTENT_LENGTH, UnifiedColorMode, as_finite_f64, as_js_integer,
    has_control_chars, is_identifier, is_opaque_color, is_safe_asset_ref, opt_bool, opt_f64_range,
    opt_i64_range, opt_str_in, opt_str_len, req_bool, req_i64_range, req_str, req_str_in,
    req_str_len, utf16_len, validate_crop_rect,
};
use crate::editor_store_color::parse_color_rgba;
use anyhow::{Context, Result, ensure};
use serde_json::Value;

const IMAGE_DATA_PREFIXES: &[&str] = &[
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/webp;base64,",
];
const DT_UNITS: &[&str] = &["years", "months", "weeks", "days", "hours", "minutes"];

pub(super) fn is_image_data_url(s: &str) -> bool {
    IMAGE_DATA_PREFIXES.iter().any(|p| s.starts_with(p))
}

fn is_symbology_id(s: &str) -> bool {
    s.len() <= 64 && is_identifier(s)
}

fn parse_ascii_digits<T: std::str::FromStr>(s: &str) -> Option<T> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn valid_local_datetime(s: &str) -> bool {
    let t = s.trim();
    let b = t.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let (Some(y), Some(m), Some(d)) = (
        parse_ascii_digits::<u32>(&t[0..4]),
        parse_ascii_digits::<u32>(&t[5..7]),
        parse_ascii_digits::<u32>(&t[8..10]),
    ) else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let max_d = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    if !(1..=max_d).contains(&d) {
        return false;
    }
    if b.len() == 10 {
        return true;
    }
    if !matches!(b[10], b'T' | b' ') {
        return false;
    }
    let parts: Vec<&str> = t[11..].split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.len() != 2) {
        return false;
    }
    let Some(n): Option<Vec<u32>> = parts.iter().map(|p| parse_ascii_digits(p)).collect() else {
        return false;
    };
    n[0] <= 23 && n[1] <= 59 && n.get(2).copied().unwrap_or(0) <= 59
}

pub(super) fn validate_datetime_fields(obj: &JsonMap) -> Result<()> {
    let fmt = req_str(obj, "dt_format", "日期格式无效")?;
    let fmt_ok = !fmt.trim().is_empty() && utf16_len(fmt) <= 120 && !has_control_chars(fmt);
    ensure!(fmt_ok, "日期格式无效");
    req_str_in(
        obj,
        "dt_update_mode",
        &["at_print", "manual", "at_open", "at_save"],
        "日期更新方式无效",
    )?;
    let fixed = req_str(obj, "dt_fixed_value", "固定日期格式无效")?;
    ensure!(
        fixed.is_empty() || valid_local_datetime(fixed),
        "固定日期格式无效"
    );
    req_bool(obj, "dt_half_width", "对象开关属性无效")?;
    let offset = obj
        .get("dt_offset")
        .and_then(Value::as_object)
        .context("日期偏移量无效")?;
    for unit in DT_UNITS {
        req_i64_range(offset, unit, -9999, 9999, "日期偏移量超出范围")?;
    }
    req_str_len(obj, "dt_offset_field", 500, "日期偏移字段无效")?;
    req_str_in(obj, "dt_offset_field_unit", DT_UNITS, "日期偏移单位无效")?;
    let sign = obj.get("dt_offset_field_sign").and_then(as_js_integer);
    ensure!(matches!(sign, Some(1 | -1)), "日期偏移方向无效");
    Ok(())
}

fn valid_rmqr_size(s: &str) -> bool {
    let Some((h, w)) = s.strip_prefix('R').and_then(|r| r.split_once('x')) else {
        return false;
    };
    matches!(
        (h, w),
        ("11" | "13", "27")
            | (
                "7" | "9" | "11" | "13" | "15" | "17",
                "43" | "59" | "77" | "99" | "139"
            )
    )
}

fn opt_strict_i64(m: &JsonMap, k: &str, msg: &str) -> Result<Option<i64>> {
    match m.get(k) {
        None => Ok(None),
        Some(v) => Ok(Some(as_js_integer(v).context(msg.to_owned())?)),
    }
}

fn validate_barcode_options_map(sym: &str, opts: &JsonMap) -> Result<()> {
    for flag in ["check_digit", "prepend_ai01", "pdf417_compact"] {
        opt_bool(opts, flag, "对象开关属性无效")?;
    }
    if let Some(v) = opts.get("wide_ratio") {
        let r = as_finite_f64(v).context("宽窄比无效")?;
        let ok = [2.0_f64, 2.5, 3.0].iter().any(|n| (r - n).abs() < 1e-9);
        ensure!(ok, "宽窄比无效");
    }
    for guard in ["nw7_start_code", "nw7_stop_code"] {
        if let Some(v) = opts.get(guard) {
            let s = v.as_str().context("起止码无效")?;
            let up = s.to_ascii_uppercase();
            let ok = s.is_empty()
                || matches!(up.as_str(), "A" | "B" | "C" | "D" | "T" | "N" | "*" | "E");
            ensure!(ok, "起止码无效");
        }
    }
    if let Some(seg) = opt_strict_i64(opts, "stacked_segments", "水平符号数无效")? {
        ensure!((2..=20).contains(&seg) && seg % 2 == 0, "水平符号数无效");
    }
    let mut qr_ec: Option<&str> = None;
    if let Some(v) = opts.get("qr_ec_level") {
        let s = v.as_str().context("纠错级别无效")?;
        if !s.is_empty() {
            let allowed: &[&str] = match sym {
                "RMQR_CODE" => &["M", "H"],
                "MICRO_QR_CODE" => &["L", "M", "Q"],
                _ => &["L", "M", "Q", "H"],
            };
            ensure!(allowed.contains(&s), "纠错级别无效");
            qr_ec = Some(s);
        }
    }
    if let Some(ver) = opt_strict_i64(opts, "qr_version", "条码版本无效")? {
        let max_v = match sym {
            "MICRO_QR_CODE" => 4,
            "QR_CODE_MODEL_1" => 14,
            _ => 40,
        };
        ensure!((1..=max_v).contains(&ver), "条码版本无效");
        if sym == "MICRO_QR_CODE"
            && let Some(ec) = qr_ec
        {
            ensure!(ver != 1 && (ver == 4 || ec != "Q"), "纠错级别无效");
        }
    }
    opt_str_len(opts, "charset", 32, "字符集设置无效")?;
    if let Some(v) = opts.get("rmqr_size") {
        let s = v.as_str().context("rMQR 尺寸无效")?;
        ensure!(s.is_empty() || valid_rmqr_size(s), "rMQR 尺寸无效");
    }
    if let Some(v) = opts.get("dm_shape") {
        let s = v.as_str().context("条码外形无效")?;
        let ok = s.is_empty() || matches!(s, "auto" | "square" | "rectangle");
        ensure!(ok, "条码外形无效");
    }
    let cols = opt_strict_i64(opts, "pdf417_cols", "PDF417 列数无效")?;
    if let Some(c) = cols {
        let max_c = if sym == "MICRO_PDF_417" { 4 } else { 30 };
        ensure!((1..=max_c).contains(&c), "PDF417 列数无效");
    }
    let rows = opt_strict_i64(opts, "pdf417_rows", "PDF417 行数无效")?;
    if let Some(r) = rows {
        let (lo, hi) = if sym == "MICRO_PDF_417" {
            (4, 44)
        } else {
            (3, 90)
        };
        ensure!((lo..=hi).contains(&r), "PDF417 行数无效");
    }
    if sym != "MICRO_PDF_417"
        && let (Some(c), Some(r)) = (cols, rows)
    {
        ensure!(c.saturating_mul(r) <= 928, "PDF417 行列超出上限");
    }
    opt_i64_range(opts, "pdf417_ec_level", 0, 8, "PDF417 纠错无效")?;
    opt_i64_range(opts, "maxicode_mode", 2, 5, "MaxiCode 模式无效")?;
    for key in ["maxicode_postal", "maxicode_country", "maxicode_service"] {
        opt_str_len(opts, key, 16, "MaxiCode 字段无效")?;
    }
    Ok(())
}

pub(super) fn validate_barcode_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    req_str_len(obj, "content", MAX_TEXT_CONTENT_LENGTH, "条码内容过长")?;
    let sym = req_str(obj, "symbology", "条码码制无效")?;
    ensure!(is_symbology_id(sym), "条码码制无效");
    req_str_in(obj, "size_mode", &["px", "mm"], "条码尺寸模式无效")?;
    req_i64_range(obj, "scale", 1, 8, "条码粗细无效")?;
    req_i64_range(obj, "bar_height", 8, 1000, "条码高度无效")?;
    let min_nb = if sym == "MAXICODE" { 0.5 } else { 0.1 };
    opt_f64_range(obj, "narrow_bar_mm", min_nb, 25.0, "窄条宽度无效")?;
    opt_f64_range(obj, "bar_height_mm", 1.0, 1000.0, "条码高度无效")?;
    req_bool(obj, "include_text", "对象开关属性无效")?;

    let color = req_str(obj, "color", "颜色格式无效")?;
    ensure!(is_opaque_color(color), "颜色格式无效");
    if mode != UnifiedColorMode::FullColor {
        ensure!(
            parse_color_rgba(color) == Some([0, 0, 0, 255]),
            "当前模式条码仅限黑色"
        );
    }

    let opts = obj
        .get("options")
        .and_then(Value::as_object)
        .context("条码选项无效")?;
    validate_barcode_options_map(sym, opts)?;

    if let Some(ps_val) = obj.get("partial_sequence").filter(|v| !v.is_null()) {
        let ps = ps_val.as_object().context("条码局部流水号无效")?;
        req_bool(ps, "enabled", "条码局部流水号无效")?;
        req_i64_range(ps, "start", 0, 1000, "条码局部流水号无效")?;
        req_i64_range(ps, "length", 1, 1000, "条码局部流水号无效")?;
        req_str_len(ps, "field", 50, "条码局部流水号无效")?;
    }
    Ok(())
}

pub(super) fn validate_table_cell_barcode(bc: &JsonMap) -> Result<()> {
    let sym = req_str(bc, "symbology", "条码码制无效")?;
    ensure!(is_symbology_id(sym), "条码码制无效");
    opt_str_in(bc, "size_mode", &["px", "mm"], "条码尺寸模式无效")?;
    let min_nb = if sym == "MAXICODE" { 0.5 } else { 0.1 };
    opt_f64_range(bc, "narrow_bar_mm", min_nb, 25.0, "窄条宽度无效")?;
    opt_f64_range(bc, "bar_height_mm", 1.0, 1000.0, "条码高度无效")?;
    opt_i64_range(bc, "scale", 1, 8, "条码粗细无效")?;
    opt_i64_range(bc, "bar_height", 8, 1000, "条码高度无效")?;
    opt_bool(bc, "include_text", "对象开关属性无效")?;

    if bc.get("size_mode").and_then(Value::as_str) == Some("mm") {
        ensure!(bc.contains_key("narrow_bar_mm"), "条码缺少窄条宽度");
    } else {
        ensure!(
            bc.contains_key("scale") && bc.contains_key("bar_height"),
            "条码缺少倍率或高度"
        );
    }
    if let Some(opts) = bc.get("options") {
        let map = opts.as_object().context("条码选项无效")?;
        validate_barcode_options_map(sym, map)?;
    }
    Ok(())
}

pub(super) fn validate_table_cell_image(img_val: &Value) -> Result<()> {
    let img = img_val.as_object().context("图片单元格参数无效")?;
    let has_asset = match img.get("asset_id").filter(|v| !v.is_null()) {
        None => false,
        Some(v) => {
            let s = v.as_str().context("图片编号无效")?;
            ensure!(is_safe_asset_ref(s), "图片编号无效");
            true
        }
    };
    let has_inline = match img.get("inline_source").filter(|v| !v.is_null()) {
        None => false,
        Some(v) => {
            let s = v.as_str().context("内嵌图片无效")?;
            ensure!(is_image_data_url(s), "仅支持本地 PNG/JPEG/WebP 图片");
            true
        }
    };
    if let Some(v) = img.get("inline_original").filter(|v| !v.is_null()) {
        let s = v.as_str().context("原图格式无效")?;
        ensure!(is_image_data_url(s), "仅支持本地内嵌原图");
    }
    ensure!(has_asset || has_inline, "图片缺少来源");
    req_str_in(
        img,
        "fit",
        &["contain", "cover", "stretch"],
        "图片适配方式无效",
    )?;
    for flag in ["flip_x", "flip_y", "transparent_bg"] {
        req_bool(img, flag, "对象开关属性无效")?;
    }
    validate_crop_rect(img.get("crop_rect"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_invalid_barcode_size_mode_with_mode_wording() {
        let obj = json!({
            "content": "ABC123",
            "symbology": "CODE_128",
            "size_mode": "in",
            "scale": 2,
            "bar_height": 40,
            "include_text": true,
            "color": "#000000",
            "options": {}
        });
        let err = validate_barcode_object(obj.as_object().unwrap(), UnifiedColorMode::Monochrome)
            .unwrap_err();
        assert_eq!(err.to_string(), "条码尺寸模式无效");

        let cell = json!({
            "symbology": "CODE_128",
            "size_mode": "in",
            "scale": 2,
            "bar_height": 40
        });
        let cell_err = validate_table_cell_barcode(cell.as_object().unwrap()).unwrap_err();
        assert_eq!(cell_err.to_string(), "条码尺寸模式无效");
    }
}
