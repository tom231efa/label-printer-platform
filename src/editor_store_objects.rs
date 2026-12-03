//! Object-level JSON schema validation for editor templates and drafts.
//! Every newly added field is optional so legacy templates remain 100% valid,
//! while invalid values for new fields are strictly rejected.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;

const KNOWN_TYPES: &[&str] = &[
    "text", "datetime", "image", "rect", "ellipse", "line", "polygon", "arc", "barcode", "symbol",
    "frame",
];

fn opt_bool(o: &Value, key: &str) -> Result<()> {
    if let Some(v) = o.get(key)
        && !v.is_null()
    {
        ensure!(v.is_boolean(), "对象开关属性无效");
    }
    Ok(())
}

fn opt_str_in(o: &Value, key: &str, allowed: &[&str], label: &str) -> Result<()> {
    if let Some(v) = o.get(key)
        && !v.is_null()
    {
        let s = v.as_str().with_context(|| format!("{label}格式无效"))?;
        ensure!(allowed.contains(&s), "{label}不支持：{s}");
    }
    Ok(())
}

fn opt_f64_range(o: &Value, key: &str, min: f64, max: f64, label: &str) -> Result<()> {
    if let Some(v) = o.get(key)
        && !v.is_null()
    {
        let n = v.as_f64().with_context(|| format!("{label}数值无效"))?;
        ensure!(
            n.is_finite() && (min..=max).contains(&n),
            "{label}须在 {min}–{max} 之间"
        );
    }
    Ok(())
}

fn opt_str_len(o: &Value, key: &str, min: usize, max: usize, label: &str) -> Result<()> {
    if let Some(v) = o.get(key)
        && !v.is_null()
    {
        let s = v.as_str().with_context(|| format!("{label}格式无效"))?;
        let count = s.chars().count();
        ensure!(
            (min..=max).contains(&count),
            "{label}长度须为 {min}–{max} 字符"
        );
    }
    Ok(())
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn valid_local_datetime(s: &str) -> bool {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(year) = trimmed[0..4].parse::<i32>() else {
        return false;
    };
    let Ok(month) = trimmed[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = trimmed[8..10].parse::<u32>() else {
        return false;
    };
    if !(1..=12).contains(&month) {
        return false;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    if !(1..=max_day).contains(&day) {
        return false;
    }
    if bytes.len() == 10 {
        return true;
    }
    if !matches!(bytes[10], b'T' | b' ') {
        return false;
    }
    let time = &trimmed[11..];
    let parts: Vec<&str> = time.split(':').collect();
    if !(parts.len() == 2 || parts.len() == 3) || parts.iter().any(|p| p.len() != 2) {
        return false;
    }
    let Ok(hour) = parts[0].parse::<u32>() else {
        return false;
    };
    let Ok(minute) = parts[1].parse::<u32>() else {
        return false;
    };
    let second = if parts.len() == 3 {
        match parts[2].parse::<u32>() {
            Ok(v) => v,
            Err(_) => return false,
        }
    } else {
        0
    };
    hour <= 23 && minute <= 59 && second <= 59
}

fn validate_text_fields(o: &Value) -> Result<()> {
    if let Some(fs) = o.get("font_size_mm")
        && !fs.is_null()
    {
        let n = fs.as_f64().context("文字字号必须为有效数值")?;
        ensure!(
            n.is_finite() && n > 0.0 && n <= 200.0,
            "文字字号须在 0–200 mm 范围内"
        );
    }
    opt_str_in(
        o,
        "text_box_mode",
        &[
            "clip",
            "free_size",
            "auto_length",
            "fixed_frame",
            "fixed_frame_wrap",
            "long_text",
        ],
        "文本框方式",
    )?;
    opt_str_in(
        o,
        "text_effect",
        &[
            "none",
            "shadow",
            "shadow_light",
            "outline",
            "surround",
            "horizontal_stripe",
            "frame",
            "frame_highlight",
            "faded",
        ],
        "文字效果",
    )?;
    opt_str_in(
        o,
        "align",
        &["left", "center", "right", "justify"],
        "水平对齐",
    )?;
    opt_str_in(o, "valign", &["top", "middle", "bottom"], "垂直对齐")?;
    opt_str_in(o, "baseline", &["standard", "center"], "基线")?;
    opt_str_in(
        o,
        "background_fill",
        &["transparent", "solid"],
        "文字背景填充",
    )?;
    opt_str_len(o, "background_color", 1, 32, "文字背景色")?;
    opt_str_len(o, "color", 1, 32, "文字颜色")?;
    opt_f64_range(o, "outline_width_mm", 0.1, 2.0, "文字轮廓粗细")?;
    for flag in [
        "bold",
        "italic",
        "underline",
        "double_underline",
        "strike",
        "double_strike",
        "shadow",
        "vertical",
        "wrap_text",
        "fix_frame_size",
        "keep_aspect",
        "invert_text",
        "thousand_sep",
    ] {
        opt_bool(o, flag)?;
    }
    if let Some(drag) = o.get("drag_box")
        && !drag.is_null()
    {
        ensure!(drag.is_object(), "拖曳框设定格式无效");
        opt_f64_range(drag, "max_font_size_mm", 0.5, 200.0, "拖曳框最大字号")?;
        opt_f64_range(drag, "max_text_width_mm", 1.0, 1000.0, "拖曳框最大文字宽度")?;
        opt_f64_range(drag, "max_char_spacing_mm", 0.0, 50.0, "拖曳框最大文字间距")?;
        opt_bool(drag, "variable_length")?;
    }
    Ok(())
}

fn validate_datetime_fields(o: &Value) -> Result<()> {
    opt_str_len(o, "dt_format", 1, 120, "日期/时间格式")?;
    opt_str_in(
        o,
        "dt_update_mode",
        &["at_print", "manual", "at_open", "at_save"],
        "日期/时间更新方式",
    )?;
    if let Some(v) = o.get("dt_fixed_value")
        && !v.is_null()
    {
        let s = v.as_str().context("固定日期/时间格式无效")?;
        ensure!(
            s.is_empty() || valid_local_datetime(s),
            "固定日期/时间格式无效"
        );
    }
    opt_bool(o, "dt_half_width")?;
    if let Some(offset) = o.get("dt_offset")
        && !offset.is_null()
    {
        ensure!(offset.is_object(), "日期/时间偏移量格式无效");
        for unit in ["years", "months", "weeks", "days", "hours", "minutes"] {
            if let Some(val) = offset.get(unit)
                && !val.is_null()
            {
                let n = val.as_i64().context("日期/时间偏移量须为整数")?;
                ensure!(
                    (-9999..=9999).contains(&n),
                    "日期/时间偏移量须为 -9999 至 9999"
                );
            }
        }
    }
    opt_str_len(o, "dt_offset_field", 0, 500, "日期/时间偏移字段")?;
    opt_str_in(
        o,
        "dt_offset_field_unit",
        &["years", "months", "weeks", "days", "hours", "minutes"],
        "日期/时间偏移字段单位",
    )?;
    if let Some(sign) = o.get("dt_offset_field_sign")
        && !sign.is_null()
    {
        let n = sign.as_i64().context("日期/时间偏移方向必须为 1 或 -1")?;
        ensure!(n == 1 || n == -1, "日期/时间偏移方向仅支持 1 或 -1");
    }
    Ok(())
}

fn validate_shape_fields(kind: &str, o: &Value) -> Result<()> {
    opt_f64_range(o, "stroke_mm", 0.05, 10.0, "形状线宽")?;
    opt_str_in(
        o,
        "line_style",
        &["solid", "dash", "dot", "dash_dot", "dash_dot_dot", "double"],
        "线条样式",
    )?;
    for cap in ["line_start_cap", "line_end_cap"] {
        opt_str_in(
            o,
            cap,
            &[
                "none",
                "arrow_filled",
                "arrow_open",
                "circle",
                "diamond",
                "square",
            ],
            "线条端点",
        )?;
    }
    opt_f64_range(o, "cap_angle", 1.0, 80.0, "端点标记角度")?;
    opt_f64_range(o, "cap_length_mm", 0.1, 8.0, "端点标记长度")?;
    opt_str_in(
        o,
        "fill_pattern",
        &[
            "none",
            "solid",
            "horizontal",
            "vertical",
            "diag_right",
            "diag_left",
            "cross",
            "diag_cross",
            "dots_light",
            "dots_dense",
        ],
        "填充图案",
    )?;
    opt_str_len(o, "pattern_color", 1, 32, "图案颜色")?;
    opt_str_len(o, "pattern_bg", 1, 32, "图案底色")?;
    opt_f64_range(o, "pattern_spacing_mm", 0.4, 20.0, "填充图案间距")?;
    opt_f64_range(o, "radius_mm", 0.0, 200.0, "圆角半径")?;
    opt_f64_range(o, "radius_y_mm", 0.0, 200.0, "垂直圆角半径")?;
    if kind == "polygon" {
        if let Some(sides) = o.get("sides")
            && !sides.is_null()
        {
            let n = sides.as_i64().context("正多边形边数必须为整数")?;
            ensure!((3..=60).contains(&n), "正多边形边数须为 3–60");
        }
        opt_bool(o, "star")?;
        opt_f64_range(o, "star_ratio", 0.0, 100.0, "星形比率")?;
    }
    if kind == "arc" {
        opt_str_in(o, "arc_kind", &["pie", "chord", "open"], "圆弧形态")?;
        opt_f64_range(o, "start_angle", -360.0, 720.0, "圆弧起始角")?;
        opt_f64_range(o, "end_angle", -360.0, 720.0, "圆弧结束角")?;
    }
    Ok(())
}

const IMAGE_DATA_PREFIXES: &[&str] = &[
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/webp;base64,",
];

fn is_valid_image_data_url(s: &str) -> bool {
    IMAGE_DATA_PREFIXES.iter().any(|p| s.starts_with(p))
}

fn opt_f64_or_str(o: &Value, key: &str, label: &str) -> Result<Option<f64>> {
    let Some(v) = o.get(key) else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    if let Some(n) = v.as_f64() {
        ensure!(n.is_finite(), "{label}数值无效");
        return Ok(Some(n));
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let n = trimmed
            .parse::<f64>()
            .with_context(|| format!("{label}数值无效"))?;
        ensure!(n.is_finite(), "{label}数值无效");
        return Ok(Some(n));
    }
    bail!("{label}数值无效");
}

fn opt_i64_or_str(o: &Value, key: &str, label: &str) -> Result<Option<i64>> {
    let Some(v) = o.get(key) else {
        return Ok(None);
    };
    if v.is_null() {
        return Ok(None);
    }
    if let Some(n) = v.as_i64() {
        return Ok(Some(n));
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let n = trimmed
            .parse::<i64>()
            .with_context(|| format!("{label}须为整数"))?;
        return Ok(Some(n));
    }
    bail!("{label}须为整数");
}

fn valid_rmqr_size(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('R') else {
        return false;
    };
    let Some((h, w)) = rest.split_once('x') else {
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

fn validate_barcode_fields(bc: &Value, require_core: bool) -> Result<()> {
    ensure!(bc.is_object(), "条码参数无效");
    let sym = bc.get("symbology").and_then(Value::as_str).unwrap_or("");
    if require_core {
        ensure!(!sym.is_empty(), "表格条码码制不能为空");
    } else if let Some(v) = bc.get("symbology")
        && !v.is_null()
    {
        ensure!(v.is_string(), "条码码制格式无效");
    }

    opt_str_in(bc, "size_mode", &["px", "mm"], "条码尺寸模式")?;
    let is_mm = bc.get("size_mode").and_then(Value::as_str) == Some("mm");
    let min_narrow = if sym == "MAXICODE" { 0.5 } else { 0.1 };
    opt_f64_range(bc, "narrow_bar_mm", min_narrow, 25.0, "窄条宽度")?;
    opt_f64_range(bc, "bar_height_mm", 1.0, 1000.0, "条码高度")?;

    let scale = opt_i64_or_str(bc, "scale", "条码粗细")?;
    if let Some(s) = scale {
        ensure!((1..=8).contains(&s), "条码粗细须为 1–8");
    }
    let bar_height = opt_i64_or_str(bc, "bar_height", "条码高度")?;
    let legacy_height = opt_i64_or_str(bc, "height", "条码高度")?;
    if let Some(h) = bar_height {
        ensure!((8..=1000).contains(&h), "条码高度须为 8–1000");
    }
    if let Some(h) = legacy_height {
        ensure!((8..=1000).contains(&h), "条码高度须为 8–1000");
    }
    if require_core {
        if is_mm {
            ensure!(
                bc.get("narrow_bar_mm").is_some_and(|v| !v.is_null()),
                "表格条码缺少窄条宽度"
            );
        } else {
            ensure!(
                scale.is_some() && (bar_height.is_some() || legacy_height.is_some()),
                "表格条码缺少倍率或高度"
            );
        }
    }

    for flag in [
        "include_text",
        "check_digit",
        "prepend_ai01",
        "pdf417_compact",
    ] {
        opt_bool(bc, flag)?;
    }
    if let Some(r) = opt_f64_or_str(bc, "wide_ratio", "宽窄比")? {
        ensure!(
            [2.0_f64, 2.5, 3.0].iter().any(|v| (r - v).abs() < 1e-9),
            "宽窄比须为 2.0、2.5 或 3.0"
        );
    }
    for guard in ["nw7_start_code", "nw7_stop_code"] {
        if let Some(v) = bc.get(guard)
            && !v.is_null()
        {
            let s = v.as_str().context("起止码格式无效")?;
            if !s.is_empty() {
                let up = s.to_ascii_uppercase();
                ensure!(
                    matches!(up.as_str(), "A" | "B" | "C" | "D" | "T" | "N" | "*" | "E"),
                    "起止码无效"
                );
            }
        }
    }
    if let Some(seg) = opt_i64_or_str(bc, "stacked_segments", "水平符号数")? {
        ensure!(
            (2..=20).contains(&seg) && seg % 2 == 0,
            "水平符号数须为 2–20 的偶数"
        );
    }
    let qr_ec = bc.get("qr_ec_level").filter(|v| !v.is_null());
    let mut qr_ec_str: Option<&str> = None;
    if let Some(v) = qr_ec {
        let s = v.as_str().context("纠错级别格式无效")?;
        if !s.is_empty() {
            let allowed: &[&str] = match sym {
                "RMQR_CODE" => &["M", "H"],
                "MICRO_QR_CODE" => &["L", "M", "Q"],
                _ => &["L", "M", "Q", "H"],
            };
            ensure!(allowed.contains(&s), "纠错级别不支持：{s}");
            qr_ec_str = Some(s);
        }
    }
    if let Some(ver) = opt_i64_or_str(bc, "qr_version", "版本")? {
        let max_v = match sym {
            "MICRO_QR_CODE" => 4,
            "QR_CODE_MODEL_1" => 14,
            _ => 40,
        };
        ensure!((1..=max_v).contains(&ver), "版本须为 1–{max_v}");
        if sym == "MICRO_QR_CODE"
            && let Some(ec) = qr_ec_str
        {
            ensure!(ver != 1, "M1 版本不支持纠错级别");
            ensure!(ver == 4 || ec != "Q", "纠错级别 Q 仅支持 M4 版本");
        }
    }
    opt_str_len(bc, "charset", 0, 32, "字符编码")?;
    if let Some(v) = bc.get("rmqr_size")
        && !v.is_null()
    {
        let s = v.as_str().context("rMQR 尺寸格式无效")?;
        ensure!(s.is_empty() || valid_rmqr_size(s), "rMQR 尺寸格式无效");
    }
    if let Some(v) = bc.get("dm_shape")
        && !v.is_null()
    {
        let s = v.as_str().context("Data Matrix 外形格式无效")?;
        ensure!(
            s.is_empty() || matches!(s, "auto" | "square" | "rectangle"),
            "Data Matrix 外形无效"
        );
    }
    let pdf_cols = opt_i64_or_str(bc, "pdf417_cols", "PDF417 列数")?;
    if let Some(c) = pdf_cols {
        let max_c = if sym == "MICRO_PDF_417" { 4 } else { 30 };
        ensure!((1..=max_c).contains(&c), "列数须为 1–{max_c}");
    }
    let pdf_rows = opt_i64_or_str(bc, "pdf417_rows", "PDF417 行数")?;
    if let Some(r) = pdf_rows {
        let (min_r, max_r) = if sym == "MICRO_PDF_417" {
            (4, 44)
        } else {
            (3, 90)
        };
        ensure!((min_r..=max_r).contains(&r), "行数须为 {min_r}–{max_r}");
    }
    if sym != "MICRO_PDF_417"
        && let (Some(c), Some(r)) = (pdf_cols, pdf_rows)
    {
        ensure!(c.saturating_mul(r) <= 928, "PDF417 行列乘积不能超过 928");
    }
    if let Some(ec) = opt_i64_or_str(bc, "pdf417_ec_level", "PDF417 纠错级别")? {
        ensure!((0..=8).contains(&ec), "PDF417 纠错级别须为 0–8");
    }
    if let Some(mode) = opt_i64_or_str(bc, "maxicode_mode", "MaxiCode 模式")? {
        ensure!((2..=5).contains(&mode), "MaxiCode 模式须为 2–5");
    }
    for text_key in ["maxicode_postal", "maxicode_country", "maxicode_service"] {
        opt_str_len(bc, text_key, 0, 16, "MaxiCode 物流字段")?;
    }
    Ok(())
}

fn validate_cell_image(img: &Value) -> Result<()> {
    ensure!(img.is_object(), "图片单元格参数无效");
    let src = img
        .get("source")
        .and_then(Value::as_str)
        .context("图片单元格缺少图片")?;
    ensure!(
        is_valid_image_data_url(src),
        "仅支持本地 PNG/JPEG/WebP 图片"
    );
    if let Some(orig) = img.get("source_original")
        && !orig.is_null()
    {
        let s = orig.as_str().context("原图格式无效")?;
        ensure!(
            s.is_empty() || is_valid_image_data_url(s),
            "仅支持本地内嵌原图"
        );
    }
    opt_str_in(img, "fit", &["contain", "cover", "stretch"], "图片适配方式")?;
    for flag in ["mirror_x", "mirror_y", "transparent_bg"] {
        opt_bool(img, flag)?;
    }
    if let Some(crop) = img.get("crop")
        && !crop.is_null()
    {
        ensure!(crop.is_object(), "图片裁剪参数无效");
        let x = crop["x"].as_f64().context("图片裁剪参数无效")?;
        let y = crop["y"].as_f64().context("图片裁剪参数无效")?;
        let w = crop["width"].as_f64().context("图片裁剪参数无效")?;
        let h = crop["height"].as_f64().context("图片裁剪参数无效")?;
        ensure!(
            x.is_finite()
                && y.is_finite()
                && w.is_finite()
                && h.is_finite()
                && x >= 0.0
                && y >= 0.0
                && w > 0.0
                && h > 0.0
                && x + w <= 1.001
                && y + h <= 1.001,
            "图片裁剪参数超出范围"
        );
    }
    Ok(())
}

fn validate_table_borders_and_locks(table: &Value) -> Result<()> {
    opt_bool(table, "lock_table_size")?;
    opt_bool(table, "lock_cell_size")?;
    let Some(borders) = table.get("borders") else {
        return Ok(());
    };
    if borders.is_null() {
        return Ok(());
    }
    let map = borders.as_object().context("表格框线设置无效")?;
    for (region, spec) in map {
        ensure!(
            matches!(region.as_str(), "outer" | "inner_h" | "inner_v"),
            "表格框线区域无效：{region}"
        );
        if spec.is_null() {
            continue;
        }
        ensure!(spec.is_object(), "表格框线设置无效");
        opt_str_in(
            spec,
            "style",
            &["none", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"],
            "表格线条样式",
        )?;
        opt_f64_range(spec, "width_mm", 0.05, 10.0, "表格线宽")?;
    }
    Ok(())
}

/// Validates one template/draft object entry.
pub fn validate_object(o: &Value) -> Result<()> {
    let kind = o["type"].as_str().context("缺少对象类型")?;
    ensure!(KNOWN_TYPES.contains(&kind), "不支持的对象类型：{kind}");
    for field in ["x_mm", "y_mm", "width_mm", "height_mm", "rotation"] {
        let v = o[field].as_f64().context("对象缺少位置或尺寸属性")?;
        ensure!(v.is_finite() && v.abs() <= 10000., "对象坐标或尺寸无效");
        if field == "width_mm" || field == "height_mm" {
            ensure!(v > 0., "对象尺寸须大于 0");
        }
    }
    opt_str_len(o, "name", 0, 100, "对象名称")?;
    opt_str_len(o, "link_id", 1, 128, "对象链接标识")?;
    opt_bool(o, "locked")?;
    opt_bool(o, "hidden")?;
    opt_bool(o, "edit_locked")?;
    opt_bool(o, "mirror_x")?;
    opt_bool(o, "mirror_y")?;

    match kind {
        "text" => {
            opt_str_len(o, "text", 0, 10_000, "文字内容")?;
            validate_text_fields(o)?;
        }
        "datetime" => {
            validate_text_fields(o)?;
            validate_datetime_fields(o)?;
        }
        "rect" | "ellipse" | "line" | "polygon" | "arc" => {
            validate_shape_fields(kind, o)?;
        }
        "image" => {
            opt_bool(o, "transparent_bg")?;
        }
        "barcode" => {
            ensure!(
                !o.get("mirror_x").and_then(Value::as_bool).unwrap_or(false)
                    && !o.get("mirror_y").and_then(Value::as_bool).unwrap_or(false),
                "条码不支持翻转"
            );
            validate_barcode_fields(o, false)?;
        }
        "symbol" => crate::editor_library::validate_symbol(o)?,
        "frame" => crate::editor_library::validate_frame(o)?,
        _ => bail!("不支持的对象类型：{kind}"),
    }
    Ok(())
}

/// Validates optional `table_groups` metadata on a template or draft document.
pub fn validate_table_groups(groups: &Value) -> Result<()> {
    let tables = groups.as_array().context("表格数据格式无效")?;
    ensure!(tables.len() <= 100, "单个标签最多包含 100 个表格");
    for table in tables {
        ensure!(table.is_object(), "表格数据格式无效");
        let id = table["id"].as_str().context("表格缺少编号")?;
        ensure!(!id.is_empty() && id.len() <= 128, "表格编号无效");
        let rows = table["rows"].as_i64().context("表格缺少有效行数")?;
        let cols = table["columns"].as_i64().context("表格缺少有效列数")?;
        ensure!(
            (1..=20).contains(&rows) && (1..=20).contains(&cols) && rows * cols <= 100,
            "表格行列须为 1–20 且总格数不超 100"
        );
        opt_f64_range(table, "line_width_mm", 0.05, 10.0, "表格线宽")?;
        opt_str_in(
            table,
            "line_style",
            &["solid", "dash", "dot", "dash_dot", "dash_dot_dot", "double"],
            "表格线条样式",
        )?;
        opt_f64_range(table, "font_size_mm", 0.5, 200.0, "表格字号")?;
        opt_f64_range(table, "padding_mm", 0.0, 50.0, "表格内边距")?;
        validate_table_borders_and_locks(table)?;
        let cells = table["cells"].as_array().context("表格缺少单元格列表")?;
        ensure!(cells.len() <= 100, "表格单元格数量超出限制");
        let mut occupied = HashSet::new();
        for cell in cells {
            ensure!(cell.is_object(), "表格单元格格式无效");
            let row = cell["row"].as_i64().context("单元格缺少有效行号")?;
            let col = cell["col"].as_i64().context("单元格缺少有效列号")?;
            let rowspan = cell["rowspan"].as_i64().context("单元格缺少有效行跨度")?;
            let colspan = cell["colspan"].as_i64().context("单元格缺少有效列跨度")?;
            ensure!(
                row >= 0
                    && col >= 0
                    && rowspan >= 1
                    && colspan >= 1
                    && row <= rows - rowspan
                    && col <= cols - colspan,
                "表格合并区域无效"
            );
            let text = cell["text"].as_str().context("表格单元格文字格式无效")?;
            ensure!(text.chars().count() <= 10_000, "表格单元格文字过长");
            opt_str_in(
                cell,
                "kind",
                &["text", "barcode", "image", "datetime"],
                "表格单元格类型",
            )?;
            match cell.get("kind").and_then(Value::as_str) {
                Some("barcode") => {
                    let bc = cell.get("barcode").context("条码单元格缺少条码参数")?;
                    validate_barcode_fields(bc, true)?;
                }
                Some("image") => {
                    let img = cell.get("image").context("图片单元格缺少图片参数")?;
                    validate_cell_image(img)?;
                }
                Some("datetime") => {
                    let dt = cell.get("datetime").context("日期单元格缺少日期参数")?;
                    ensure!(dt.is_object(), "日期单元格参数无效");
                    validate_datetime_fields(dt)?;
                }
                _ => {}
            }
            for r in row..(row + rowspan) {
                for c in col..(col + colspan) {
                    ensure!(occupied.insert((r, c)), "表格单元格区域重叠");
                }
            }
        }
        ensure!(
            occupied.len() == (rows * cols) as usize,
            "表格单元格未覆盖完整网格"
        );
    }
    Ok(())
}
