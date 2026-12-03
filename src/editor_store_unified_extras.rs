//! Validation for schema v3 document extras: table groups, monochrome image
//! settings, sequence numbering, guides, guide regions, and print preferences.
use super::barcode::{
    validate_datetime_fields, validate_table_cell_barcode, validate_table_cell_image,
};
use super::objects::LINE_STYLES;
use super::{
    JsonMap, MAX_GUIDE_COUNT, MAX_GUIDE_REGION_COUNT, MAX_TABLE_GROUP_COUNT,
    MAX_TEXT_CONTENT_LENGTH, UnifiedColorMode, as_js_integer, has_control_chars, is_identifier,
    opt_bool, opt_f64_range, opt_i64_range, opt_name, opt_str_in, req_bool, req_f64_gt,
    req_f64_range, req_i64_range, req_str, req_str_in, req_str_len, utf16_len, validate_color,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::HashSet;

const MAX_SEQ_SEGMENTS: usize = 4;
const MAX_SEQ_CHARS: usize = 255;
const MAX_TARGET_EDGE: i64 = 20_000;
const MAX_TARGET_PIXELS: i64 = 16_000_000;

fn validate_table_borders(borders: &Value, mode: UnifiedColorMode) -> Result<()> {
    for (region, spec) in borders.as_object().context("表格框线设置无效")? {
        ensure!(
            matches!(region.as_str(), "outer" | "inner_h" | "inner_v"),
            "表格框线区域无效"
        );
        let sm = spec.as_object().context("表格框线设置无效")?;
        const BORDER_STYLES: &[&str] =
            &["none", "solid", "dash", "dot", "dash_dot", "dash_dot_dot"];
        req_str_in(sm, "style", BORDER_STYLES, "表格线条样式无效")?;
        req_f64_range(sm, "width_mm", 0.05, 10.0, "表格线宽无效")?;
        if let Some(c) = sm.get("color") {
            validate_color(Some(c), mode)?;
        }
    }
    Ok(())
}

pub(super) fn validate_table_groups(groups: &Value, mode: UnifiedColorMode) -> Result<()> {
    let tables = groups.as_array().context("表格数据格式无效")?;
    ensure!(tables.len() <= MAX_TABLE_GROUP_COUNT, "表格数量超出上限");
    let mut table_ids = HashSet::with_capacity(tables.len());
    for item in tables {
        let t = item.as_object().context("表格数据格式无效")?;
        let id = req_str(t, "id", "表格缺少编号")?;
        ensure!(
            is_identifier(id) && table_ids.insert(id),
            "表格编号无效或重复"
        );
        opt_name(t, "name", "表格名称无效")?;
        let rows = req_i64_range(t, "rows", 1, 20, "表格行数无效")?;
        let cols = req_i64_range(t, "columns", 1, 20, "表格列数无效")?;
        ensure!(rows * cols <= 100, "表格行列超出范围");
        req_f64_range(t, "x_mm", -10_000.0, 10_000.0, "表格几何参数无效")?;
        req_f64_range(t, "y_mm", -10_000.0, 10_000.0, "表格几何参数无效")?;
        req_f64_gt(t, "width_mm", 0.0, 10_000.0, "表格几何参数无效")?;
        req_f64_gt(t, "height_mm", 0.0, 10_000.0, "表格几何参数无效")?;
        req_f64_range(t, "line_width_mm", 0.05, 10.0, "表格线宽无效")?;
        req_str_in(t, "line_style", LINE_STYLES, "表格线条样式无效")?;
        req_f64_range(t, "font_size_mm", 0.5, 200.0, "表格字号无效")?;
        req_f64_range(t, "padding_mm", 0.0, 50.0, "表格内边距无效")?;
        opt_bool(t, "lock_table_size", "对象开关属性无效")?;
        opt_bool(t, "lock_cell_size", "对象开关属性无效")?;
        opt_bool(t, "collapsed", "对象开关属性无效")?;
        if let Some(c) = t.get("line_color") {
            validate_color(Some(c), mode)?;
        }
        if let Some(borders) = t.get("borders").filter(|v| !v.is_null()) {
            validate_table_borders(borders, mode)?;
        }
        let cells = t
            .get("cells")
            .and_then(Value::as_array)
            .context("表格缺少单元格列表")?;
        ensure!(cells.len() <= 100, "表格单元格数量超出上限");
        let mut occupied = HashSet::new();
        for cell_val in cells {
            let cell = cell_val.as_object().context("表格单元格格式无效")?;
            let row = req_i64_range(cell, "row", 0, rows - 1, "单元格行号无效")?;
            let col = req_i64_range(cell, "col", 0, cols - 1, "单元格列号无效")?;
            let rspan = req_i64_range(cell, "rowspan", 1, rows - row, "表格合并区域无效")?;
            let cspan = req_i64_range(cell, "colspan", 1, cols - col, "表格合并区域无效")?;
            req_str_len(cell, "text", MAX_TEXT_CONTENT_LENGTH, "表格单元格文字过长")?;
            const KINDS: &[&str] = &["text", "barcode", "image", "datetime"];
            opt_str_in(cell, "kind", KINDS, "表格单元格类型无效")?;
            match cell.get("kind").and_then(Value::as_str) {
                Some("barcode") => {
                    let bc = cell
                        .get("barcode")
                        .and_then(Value::as_object)
                        .context("条码单元格缺少参数")?;
                    validate_table_cell_barcode(bc)?;
                }
                Some("image") => {
                    validate_table_cell_image(cell.get("image").context("图片单元格缺少参数")?)?;
                }
                Some("datetime") => {
                    let dt = cell
                        .get("datetime")
                        .and_then(Value::as_object)
                        .context("日期单元格参数无效")?;
                    validate_datetime_fields(dt)?;
                }
                _ => {}
            }
            for r in row..(row + rspan) {
                for c in col..(col + cspan) {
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

pub(super) fn validate_mono_image_settings(val: &Value) -> Result<()> {
    let s = val.as_object().context("图像参数格式无效")?;
    const ALGS: &[&str] = &["threshold", "otsu", "sauvola", "floyd_steinberg", "bayer"];
    opt_str_in(s, "algorithm", ALGS, "黑白算法无效")?;
    opt_i64_range(s, "threshold", 0, 255, "阈值超出范围")?;
    for (k, lo, hi) in [
        ("brightness", -1.0, 1.0),
        ("contrast", 0.1, 3.0),
        ("gamma", 0.2, 4.0),
        ("sharpen", 0.0, 2.0),
        ("adaptive_k", 0.0, 1.0),
    ] {
        opt_f64_range(s, k, lo, hi, "图像参数超出范围")?;
    }
    if let Some(win) = s.get("adaptive_window") {
        let n = as_js_integer(win).context("局部窗口参数无效")?;
        ensure!((3..=101).contains(&n) && n % 2 == 1, "局部窗口参数无效");
    }
    opt_bool(s, "invert", "图像参数格式无效")?;
    opt_bool(s, "auto_contrast", "图像参数格式无效")?;
    opt_str_in(
        s,
        "fit",
        &["contain", "cover", "stretch"],
        "图像缩放方式无效",
    )?;
    let tw = match s.get("target_width").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let n = as_js_integer(v).context("目标图像宽度无效")?;
            ensure!((1..=MAX_TARGET_EDGE).contains(&n), "目标图像宽度无效");
            Some(n)
        }
    };
    let th = match s.get("target_height").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let n = as_js_integer(v).context("目标图像高度无效")?;
            ensure!((1..=MAX_TARGET_EDGE).contains(&n), "目标图像高度无效");
            Some(n)
        }
    };
    if let (Some(w), Some(h)) = (tw, th) {
        ensure!(w.saturating_mul(h) <= MAX_TARGET_PIXELS, "目标图像像素超限");
    }
    Ok(())
}

fn validate_numeric_seq_fields(m: &JsonMap) -> Result<()> {
    let radix = m.get("radix").and_then(as_js_integer);
    ensure!(matches!(radix, Some(8 | 10 | 16)), "流水号进制无效");
    req_i64_range(m, "start", -999_999_999, 999_999_999, "流水号起始值无效")?;
    req_str_len(m, "start_text", 18, "流水号起始值无效")?;
    req_i64_range(m, "step", -999_999, 999_999, "流水号步长无效")?;
    req_i64_range(m, "repeat", 1, 10_000, "流水号重复次数无效")?;
    req_i64_range(m, "digits", 0, 16, "流水号位数无效")?;
    req_bool(m, "zero_fill", "流水号参数无效")?;
    req_bool(m, "thousand_sep", "流水号参数无效")?;
    req_str_len(m, "limit", 32, "流水号上下限过长")?;
    req_str_len(m, "format", MAX_SEQ_CHARS, "流水号格式过长")?;
    Ok(())
}

pub(super) fn validate_sequence(val: &Value) -> Result<()> {
    let s = val.as_object().context("流水号设置无效")?;
    for f in ["enabled", "reset_after_print", "reset_per_record"] {
        req_bool(s, f, "流水号参数无效")?;
    }
    req_str_len(s, "field", 50, "流水号参数过长")?;
    const MODES: &[&str] = &[
        "numeric",
        "octal",
        "hex",
        "alphabetic",
        "substring",
        "segments",
    ];
    req_str_in(s, "mode", MODES, "流水号模式无效")?;
    validate_numeric_seq_fields(s)?;
    req_str_len(s, "prefix", 500, "流水号参数过长")?;
    req_str_len(s, "suffix", 500, "流水号参数过长")?;
    req_str_len(s, "alpha_start", 32, "流水号参数过长")?;
    req_str_len(s, "substring_template", 500, "流水号参数过长")?;
    req_i64_range(s, "substring_start", 0, 500, "流水号局部递增无效")?;
    req_i64_range(s, "substring_length", 1, 500, "流水号局部递增无效")?;
    req_str_in(
        s,
        "substring_kind",
        &["numeric", "alphabetic"],
        "流水号局部递增无效",
    )?;
    req_i64_range(s, "continue_offset", 0, (1_i64 << 53) - 1, "流水号偏移无效")?;

    let arr = s
        .get("segments")
        .and_then(Value::as_array)
        .context("流水号分段设置无效")?;
    ensure!(
        !arr.is_empty() && arr.len() <= MAX_SEQ_SEGMENTS,
        "流水号分段设置无效"
    );
    for seg in arr {
        let m = seg.as_object().context("流水号分段设置无效")?;
        match m.get("kind").and_then(Value::as_str) {
            Some("string") => {
                req_str_len(m, "text", MAX_SEQ_CHARS, "流水号文字过长")?;
            }
            Some("newline") => {}
            Some("numeric") => validate_numeric_seq_fields(m)?,
            Some("alphabetic") => {
                req_str_len(m, "alpha_start", 32, "流水号起始值无效")?;
                req_i64_range(m, "step", -999_999, 999_999, "流水号步长无效")?;
                req_i64_range(m, "repeat", 1, 10_000, "流水号重复次数无效")?;
                req_str_len(m, "limit", 32, "流水号上下限过长")?;
            }
            _ => bail!("流水号分段类型无效"),
        }
    }
    Ok(())
}

pub(super) fn validate_guides(val: &Value) -> Result<()> {
    let list = val.as_array().context("参考线格式无效")?;
    ensure!(list.len() <= MAX_GUIDE_COUNT, "参考线数量超出上限");
    let mut seen = HashSet::with_capacity(list.len());
    for item in list {
        let g = item.as_object().context("参考线格式无效")?;
        let id = req_str(g, "id", "参考线缺少编号")?;
        let ok =
            !id.is_empty() && utf16_len(id) <= 128 && !has_control_chars(id) && seen.insert(id);
        ensure!(ok, "参考线编号无效或重复");
        req_str_in(g, "axis", &["x", "y"], "参考线方向无效")?;
        req_f64_range(g, "pos_mm", 0.0, 1000.0, "参考线位置超出范围")?;
    }
    Ok(())
}

pub(super) fn validate_guide_regions(val: &Value) -> Result<()> {
    let list = val.as_array().context("辅助区域格式无效")?;
    ensure!(list.len() <= MAX_GUIDE_REGION_COUNT, "辅助区域数量超出上限");
    for item in list {
        let r = item.as_object().context("辅助区域格式无效")?;
        req_f64_range(r, "x_mm", -10_000.0, 10_000.0, "辅助区域坐标无效")?;
        req_f64_range(r, "y_mm", -10_000.0, 10_000.0, "辅助区域坐标无效")?;
        req_f64_gt(r, "width_mm", 0.0, 10_000.0, "辅助区域尺寸无效")?;
        req_f64_gt(r, "height_mm", 0.0, 10_000.0, "辅助区域尺寸无效")?;
        opt_name(r, "name", "辅助区域名称无效")?;
    }
    Ok(())
}

pub(super) fn validate_print_prefs(prefs: Option<&Value>, mode: UnifiedColorMode) -> Result<()> {
    let p = prefs.and_then(Value::as_object).context("打印偏好无效")?;
    req_str_in(p, "mode", &["vivid", "color"], "打印模式无效")?;
    req_i64_range(p, "brightness", -3, 3, "亮度超出范围")?;
    let cb = p
        .get("color_balance")
        .and_then(Value::as_array)
        .context("色彩平衡无效")?;
    let cb_ok = cb.len() == 3
        && cb
            .iter()
            .all(|v| as_js_integer(v).is_some_and(|n| (-3..=3).contains(&n)));
    ensure!(cb_ok, "色彩平衡无效");
    let allowed_cuts: &[&str] = match mode {
        UnifiedColorMode::FullColor => &["full", "half"],
        UnifiedColorMode::BicolorBlackRed => &["full", "none"],
        UnifiedColorMode::Monochrome => &["full", "half", "none"],
    };
    req_str_in(p, "cut_mode", allowed_cuts, "切刀模式无效")?;
    Ok(())
}
