//! Object-level validation for the 9 schema v3 unified object types.
use super::barcode::{is_image_data_url, validate_barcode_object, validate_datetime_fields};
use super::extras::validate_mono_image_settings;
use super::{
    JsonMap, MAX_DASH_SEGMENTS, MAX_OBJECT_COUNT, MAX_STICKER_PALETTE_SLOTS,
    MAX_TEXT_CONTENT_LENGTH, UnifiedColorMode, as_finite_f64, has_control_chars, is_identifier,
    is_safe_asset_ref, opt_bool, opt_f64_range, req_bool, req_f64, req_f64_gt, req_f64_range,
    req_i64_range, req_str, req_str_in, req_str_len, utf16_len, validate_color,
    validate_color_syntax, validate_crop_rect, validate_image_filter,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const MAX_OBJECT_NAME_LEN: usize = 100;
const MAX_ASSET_PIXEL_DIMENSION: i64 = 16_384;
const MAX_STROKE_WIDTH_MM: f64 = 50.0;

pub(super) const LINE_STYLES: &[&str] =
    &["solid", "dash", "dot", "dash_dot", "dash_dot_dot", "double"];
const LINE_CAPS: &[&str] = &[
    "none",
    "arrow_filled",
    "arrow_open",
    "circle",
    "diamond",
    "square",
];
const FILL_PATTERNS: &[&str] = &[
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
];
const MONO_EFFECTS: &[&str] = &[
    "none",
    "shadow",
    "shadow_light",
    "outline",
    "surround",
    "horizontal_stripe",
    "frame",
    "frame_highlight",
    "faded",
];
const TEXT_BOX_MODES: &[&str] = &[
    "clip",
    "free_size",
    "auto_length",
    "fixed_frame",
    "fixed_frame_wrap",
    "long_text",
];
const TRIM_SHAPES: &[&str] = &[
    "rectangle",
    "ellipse",
    "heart",
    "star",
    "explosion",
    "scalloped",
    "zigzagged",
    "banner",
];

fn req_dash(value: Option<&Value>) -> Result<()> {
    let arr = value.and_then(Value::as_array).context("虚线参数无效")?;
    ensure!(arr.len() <= MAX_DASH_SEGMENTS, "虚线参数无效");
    let ok = arr
        .iter()
        .all(|s| as_finite_f64(s).is_some_and(|n| n >= 0.0));
    ensure!(ok, "虚线参数无效");
    Ok(())
}

fn validate_color_deco(deco_val: Option<&Value>, mode: UnifiedColorMode) -> Result<()> {
    let deco = deco_val
        .and_then(Value::as_object)
        .context("文字装饰参数无效")?;
    let style = req_str_in(
        deco,
        "style",
        &["none", "outline", "shadow", "shadow_outline"],
        "文字装饰参数无效",
    )?;
    if mode == UnifiedColorMode::Monochrome {
        ensure!(style == "none", "黑白模式不支持彩色文字装饰");
    } else if mode == UnifiedColorMode::BicolorBlackRed {
        ensure!(
            matches!(style, "none" | "outline"),
            "黑红模式不支持文字阴影"
        );
    }
    req_f64_range(deco, "stroke_width_mm", 0.0, 20.0, "文字装饰参数无效")?;
    if matches!(style, "outline" | "shadow_outline") {
        validate_color(deco.get("stroke_color"), mode)?;
    } else {
        validate_color_syntax(deco.get("stroke_color"))?;
    }
    if matches!(style, "shadow" | "shadow_outline") {
        validate_color(deco.get("shadow_color"), mode)?;
    } else {
        validate_color_syntax(deco.get("shadow_color"))?;
    }
    req_f64_range(deco, "shadow_opacity", 0.0, 1.0, "文字装饰参数无效")?;
    req_f64_range(deco, "shadow_blur_mm", 0.0, 20.0, "文字装饰参数无效")?;
    req_f64_range(
        deco,
        "shadow_offset_x_mm",
        -100.0,
        100.0,
        "文字装饰参数无效",
    )?;
    req_f64_range(
        deco,
        "shadow_offset_y_mm",
        -100.0,
        100.0,
        "文字装饰参数无效",
    )?;
    Ok(())
}

fn validate_text_common(obj: &JsonMap, mode: UnifiedColorMode, is_text: bool) -> Result<()> {
    if is_text {
        req_str_len(obj, "content", MAX_TEXT_CONTENT_LENGTH, "文字内容无效")?;
    }
    let font = req_str(obj, "font_family", "字体名称无效")?;
    let font_ok = !font.trim().is_empty() && utf16_len(font) <= 200 && !has_control_chars(font);
    ensure!(font_ok, "字体名称无效");
    req_f64_gt(obj, "font_size_mm", 0.0, 200.0, "文字字号超出范围")?;

    for flag in [
        "bold",
        "italic",
        "underline",
        "double_underline",
        "strike",
        "double_strike",
        "vertical",
        "wrap_text",
        "fix_frame_size",
        "keep_aspect",
        "thousand_sep",
        "invert_text",
    ] {
        req_bool(obj, flag, "对象开关属性无效")?;
    }
    opt_bool(obj, "mono_shadow", "对象开关属性无效")?;
    opt_bool(obj, "auto_fit", "对象开关属性无效")?;

    req_str_in(
        obj,
        "align",
        &["left", "center", "right", "justify"],
        "文字对齐方式无效",
    )?;
    req_str_in(obj, "valign", &["top", "middle", "bottom"], "垂直对齐无效")?;
    req_str_in(obj, "baseline", &["standard", "center"], "基线设置无效")?;
    req_str_in(obj, "text_path", &["straight", "arc"], "文字路径无效")?;
    req_str_in(obj, "text_box_mode", TEXT_BOX_MODES, "文本框方式无效")?;
    let bg_fill = req_str_in(
        obj,
        "background_fill",
        &["transparent", "solid"],
        "文字背景填充无效",
    )?;
    req_str_in(obj, "mono_effect", MONO_EFFECTS, "文字效果无效")?;

    req_f64_range(obj, "line_height", 0.5, 5.0, "文字排版参数无效")?;
    req_f64_range(obj, "letter_spacing_mm", -50.0, 200.0, "文字排版参数无效")?;
    req_f64_range(obj, "text_scale_x", 0.1, 4.0, "文字比例无效")?;
    req_f64_range(obj, "text_scale_y", 0.1, 4.0, "文字比例无效")?;
    let arc_deg = req_f64(obj, "arc_degrees", "弧形角度无效")?;
    ensure!((1.0..=330.0).contains(&arc_deg.abs()), "弧形角度无效");
    req_f64_gt(obj, "arc_radius_mm", 0.0, 1000.0, "弧形半径无效")?;
    req_f64_range(obj, "outline_width_mm", 0.1, 2.0, "文字轮廓粗细无效")?;
    opt_f64_range(obj, "mono_shadow_x_mm", -20.0, 20.0, "阴影偏移无效")?;
    opt_f64_range(obj, "mono_shadow_y_mm", -20.0, 20.0, "阴影偏移无效")?;

    validate_color(obj.get("color"), mode)?;
    if bg_fill == "solid" {
        validate_color(obj.get("background_color"), mode)?;
    } else {
        validate_color_syntax(obj.get("background_color"))?;
    }
    if let Some(drag) = obj.get("drag_box").filter(|v| !v.is_null()) {
        let d = drag.as_object().context("拖曳框参数无效")?;
        opt_f64_range(d, "max_font_size_mm", 0.5, 200.0, "拖曳框参数无效")?;
        opt_f64_range(d, "max_text_width_mm", 1.0, 1000.0, "拖曳框参数无效")?;
        opt_f64_range(d, "max_char_spacing_mm", 0.0, 50.0, "拖曳框参数无效")?;
        opt_bool(d, "variable_length", "拖曳框参数无效")?;
    }
    if let Some(anchor) = obj.get("auto_fit_anchor").filter(|v| !v.is_null()) {
        let a = anchor.as_object().context("自动缩放定位无效")?;
        req_f64_range(a, "x_mm", -10_000.0, 10_000.0, "自动缩放定位无效")?;
        req_f64_range(a, "y_mm", -10_000.0, 10_000.0, "自动缩放定位无效")?;
    }
    validate_color_deco(obj.get("color_deco"), mode)
}

fn validate_image_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    let asset_val = obj.get("asset_id").context("图片编号无效")?;
    let has_asset = if asset_val.is_null() {
        false
    } else {
        let s = asset_val.as_str().context("图片编号无效")?;
        ensure!(is_safe_asset_ref(s), "图片编号无效");
        true
    };
    let has_inline = match obj.get("inline_source").filter(|v| !v.is_null()) {
        None => false,
        Some(v) => {
            let s = v.as_str().context("内嵌图片无效")?;
            ensure!(is_image_data_url(s), "仅支持本地 PNG/JPEG/WebP 图片");
            true
        }
    };
    ensure!(has_asset || has_inline, "图片缺少来源");
    if let Some(v) = obj.get("inline_original").filter(|v| !v.is_null()) {
        let s = v.as_str().context("原图格式无效")?;
        ensure!(is_image_data_url(s), "仅支持本地内嵌原图");
    }

    let min_dim = if has_asset { 1 } else { 0 };
    req_i64_range(
        obj,
        "natural_width",
        min_dim,
        MAX_ASSET_PIXEL_DIMENSION,
        "图片尺寸无效",
    )?;
    req_i64_range(
        obj,
        "natural_height",
        min_dim,
        MAX_ASSET_PIXEL_DIMENSION,
        "图片尺寸无效",
    )?;
    req_str_in(
        obj,
        "fit",
        &["contain", "cover", "stretch"],
        "图片适配方式无效",
    )?;
    req_str_in(obj, "trim_shape", TRIM_SHAPES, "裁切形状无效")?;
    req_str_in(
        obj,
        "bicolor_mode",
        &["threshold", "dither"],
        "黑红分色方式无效",
    )?;
    req_bool(obj, "transparent_bg", "对象开关属性无效")?;
    validate_crop_rect(obj.get("crop_rect"))?;
    validate_image_filter(obj.get("filter"), mode)?;
    if let Some(ms) = obj.get("image_settings").filter(|v| !v.is_null()) {
        validate_mono_image_settings(ms)?;
    }
    Ok(())
}

fn validate_shape_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    req_str_in(
        obj,
        "shape_kind",
        &["rect", "ellipse", "polygon", "arc"],
        "图形类型无效",
    )?;
    req_str_in(obj, "arc_kind", &["pie", "chord", "open"], "圆弧形态无效")?;
    req_str_in(obj, "fill_pattern", FILL_PATTERNS, "填充图案无效")?;
    req_str_in(obj, "line_style", LINE_STYLES, "线条样式无效")?;
    req_i64_range(obj, "sides", 3, 60, "多边形边数无效")?;
    req_bool(obj, "star", "对象开关属性无效")?;
    opt_bool(obj, "legacy_star_stroke", "对象开关属性无效")?;
    req_f64_range(obj, "radius_mm", 0.0, 200.0, "圆角半径无效")?;
    opt_f64_range(obj, "radius_y_mm", 0.0, 200.0, "圆角半径无效")?;
    req_f64_range(obj, "star_ratio", 0.0, 100.0, "星形比率无效")?;
    req_f64_range(obj, "start_angle", -360.0, 720.0, "圆弧角度无效")?;
    req_f64_range(obj, "end_angle", -360.0, 720.0, "圆弧角度无效")?;
    opt_f64_range(obj, "pattern_spacing_mm", 0.4, 20.0, "填充图案间距无效")?;

    if req_str(obj, "fill_color", "图形填充无效")? != "none" {
        validate_color(obj.get("fill_color"), mode)?;
    }
    if let Some(c) = obj.get("pattern_color") {
        validate_color(Some(c), mode)?;
    }
    if let Some(c) = obj.get("pattern_bg") {
        let s = c.as_str().context("颜色格式无效")?;
        if !matches!(s, "transparent" | "none") {
            validate_color(Some(c), mode)?;
        }
    }
    let sw = req_f64_range(
        obj,
        "stroke_width_mm",
        0.0,
        MAX_STROKE_WIDTH_MM,
        "描边参数无效",
    )?;
    if req_str(obj, "stroke_color", "描边颜色无效")? != "none" {
        if sw > 0.0 {
            validate_color(obj.get("stroke_color"), mode)?;
        } else {
            validate_color_syntax(obj.get("stroke_color"))?;
        }
    }
    req_dash(obj.get("dash"))
}

fn validate_line_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    req_f64_gt(
        obj,
        "stroke_width_mm",
        0.0,
        MAX_STROKE_WIDTH_MM,
        "描边参数无效",
    )?;
    validate_color(obj.get("stroke_color"), mode)?;
    req_str_in(obj, "line_style", LINE_STYLES, "线条样式无效")?;
    req_dash(obj.get("dash"))?;
    req_str_in(obj, "start_cap", LINE_CAPS, "线条端点无效")?;
    req_str_in(obj, "end_cap", LINE_CAPS, "线条端点无效")?;
    req_f64_range(obj, "cap_angle", 1.0, 80.0, "端点角度无效")?;
    req_f64_range(obj, "cap_length_mm", 0.1, 8.0, "端点长度无效")?;
    Ok(())
}

fn validate_symbol_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    let sid = req_str(obj, "symbol_id", "符号对象缺少符号")?;
    ensure!(
        sid.len() <= 64 && crate::editor_library::symbol_ids().contains(sid),
        "符号不存在"
    );
    validate_color(obj.get("color"), mode)
}

fn validate_sticker_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    let sid = req_str(obj, "sticker_id", "贴纸编号无效")?;
    ensure!(is_identifier(sid), "贴纸编号无效");
    let map = obj
        .get("palette_overrides")
        .and_then(Value::as_object)
        .context("贴纸色槽无效")?;
    let min_slots = usize::from(mode == UnifiedColorMode::Monochrome);
    ensure!(
        (min_slots..=MAX_STICKER_PALETTE_SLOTS).contains(&map.len()),
        "贴纸色槽数量无效"
    );
    for (slot, color) in map {
        let ok = !slot.trim().is_empty() && !has_control_chars(slot);
        ensure!(ok, "贴纸色槽无效");
        validate_color(Some(color), mode)?;
    }
    Ok(())
}

fn validate_frame_object(obj: &JsonMap, mode: UnifiedColorMode) -> Result<()> {
    let fid = req_str(obj, "frame_id", "边框对象缺少样式")?;
    ensure!(
        crate::editor_library::FRAME_IDS.contains(&fid),
        "边框样式不存在"
    );
    req_f64_range(obj, "stroke_mm", 0.1, 3.0, "边框线宽无效")?;
    opt_f64_range(obj, "corner_mm", 0.5, 20.0, "边框角部无效")?;
    validate_color(obj.get("color"), mode)
}

pub(super) fn validate_objects(
    objects: Option<&Value>,
    mode: UnifiedColorMode,
    group_parents: &HashMap<String, Option<String>>,
) -> Result<usize> {
    let list = objects
        .and_then(Value::as_array)
        .context("缺少编辑对象列表")?;
    ensure!(list.len() <= MAX_OBJECT_COUNT, "对象数量超出上限");
    let mut seen_ids = HashSet::with_capacity(list.len());
    let mut bands: HashMap<&str, (usize, usize, usize)> =
        HashMap::with_capacity(group_parents.len());

    for (idx, item) in list.iter().enumerate() {
        let obj = item.as_object().context("对象格式无效")?;
        let id = req_str(obj, "id", "对象编号无效")?;
        ensure!(is_identifier(id), "对象编号无效");
        ensure!(seen_ids.insert(id), "对象编号重复");
        ensure!(!group_parents.contains_key(id), "对象编号与编组重复");
        let name = req_str(obj, "name", "对象名称无效")?;
        let name_ok = utf16_len(name) <= MAX_OBJECT_NAME_LEN && !has_control_chars(name);
        ensure!(name_ok, "对象名称无效");

        let parent_val = obj.get("parent_id").context("父编组编号无效")?;
        let mut cursor = if parent_val.is_null() {
            None
        } else {
            let pid = parent_val.as_str().context("父编组编号无效")?;
            ensure!(
                is_identifier(pid) && group_parents.contains_key(pid),
                "父编组不存在"
            );
            Some(pid)
        };
        while let Some(gid) = cursor {
            bands
                .entry(gid)
                .and_modify(|(lo, hi, cnt)| {
                    *lo = (*lo).min(idx);
                    *hi = (*hi).max(idx);
                    *cnt += 1;
                })
                .or_insert((idx, idx, 1));
            cursor = group_parents.get(gid).and_then(|p| p.as_deref());
        }

        let kind = req_str(obj, "type", "不支持该对象类型")?;
        req_f64_range(obj, "x_mm", -10_000.0, 10_000.0, "对象几何参数无效")?;
        req_f64_range(obj, "y_mm", -10_000.0, 10_000.0, "对象几何参数无效")?;
        req_f64_gt(obj, "width_mm", 0.0, 10_000.0, "对象几何参数无效")?;
        req_f64_gt(obj, "height_mm", 0.0, 10_000.0, "对象几何参数无效")?;
        req_f64_range(obj, "rotation_deg", -360.0, 360.0, "旋转角度超出范围")?;
        let op = req_f64_range(obj, "opacity", 0.0, 1.0, "透明度超出范围")?;
        if mode != UnifiedColorMode::FullColor {
            ensure!(op == 1.0, "当前模式不支持半透明对象");
        }
        for flag in ["flip_x", "flip_y", "visible", "locked"] {
            req_bool(obj, flag, "对象开关属性无效")?;
        }
        opt_bool(obj, "edit_locked", "对象开关属性无效")?;
        if let Some(link) = obj.get("link_id").filter(|v| !v.is_null()) {
            let s = link.as_str().context("对象链接标识无效")?;
            let ok = !s.trim().is_empty() && utf16_len(s) <= 128 && !has_control_chars(s);
            ensure!(ok, "对象链接标识无效");
        }
        if let Some(tg) = obj.get("table_group").filter(|v| !v.is_null()) {
            let s = tg.as_str().context("表格编号无效")?;
            ensure!(is_identifier(s), "表格编号无效");
        }
        if let Some(tc) = obj.get("table_cell").filter(|v| !v.is_null()) {
            let m = tc.as_object().context("单元格坐标无效")?;
            req_i64_range(m, "row", 0, 100, "单元格坐标无效")?;
            req_i64_range(m, "col", 0, 100, "单元格坐标无效")?;
        }
        if kind == "barcode" {
            let no_flip = !obj.get("flip_x").and_then(Value::as_bool).unwrap_or(false)
                && !obj.get("flip_y").and_then(Value::as_bool).unwrap_or(false);
            ensure!(no_flip, "条码不支持翻转");
        }
        match kind {
            "text" => validate_text_common(obj, mode, true)?,
            "datetime" => {
                validate_text_common(obj, mode, false)?;
                validate_datetime_fields(obj)?;
            }
            "barcode" => validate_barcode_object(obj, mode)?,
            "image" => validate_image_object(obj, mode)?,
            "shape" => validate_shape_object(obj, mode)?,
            "line" => validate_line_object(obj, mode)?,
            "symbol" => validate_symbol_object(obj, mode)?,
            "sticker" => validate_sticker_object(obj, mode)?,
            "frame" => validate_frame_object(obj, mode)?,
            _ => bail!("不支持该对象类型"),
        }
    }
    for (lo, hi, cnt) in bands.values() {
        ensure!(hi - lo + 1 == *cnt, "编组成员顺序不连续");
    }
    Ok(list.len())
}
