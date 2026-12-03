//! Schema v3 unified label document validation (canvas, background, page frame,
//! group tree, objects, tables, image settings, sequence, guides, print prefs)
//! and external asset-reference extraction.
#[path = "editor_store_unified_barcode.rs"]
mod barcode;
#[path = "editor_store_unified_extras.rs"]
mod extras;
#[path = "editor_store_unified_objects.rs"]
mod objects;

use crate::editor_store_color::{is_allowed_bicolor_color, parse_color_rgba};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const UNIFIED_DOCUMENT_SCHEMA_VERSION: i64 = 3;
pub const MAX_OBJECT_COUNT: usize = 200;
pub const MAX_GROUP_COUNT: usize = 100;
pub const MAX_GROUP_DEPTH: usize = 8;
pub const MAX_TABLE_GROUP_COUNT: usize = 100;
pub const MAX_GUIDE_COUNT: usize = 100;
pub const MAX_GUIDE_REGION_COUNT: usize = 100;
pub const MAX_TEXT_CONTENT_LENGTH: usize = 10_000;
pub const MAX_STICKER_PALETTE_SLOTS: usize = 8;
pub const MAX_DASH_SEGMENTS: usize = 16;

const MAX_OBJECT_NAME_LEN: usize = 100;
const MAX_BLEED_MM: f64 = 5.0;
const MIN_DPI: f64 = 72.0;
const MAX_DPI: f64 = 1_200.0;
const CROP_EPSILON: f64 = 1e-6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnifiedColorMode {
    Monochrome,
    BicolorBlackRed,
    FullColor,
}

impl UnifiedColorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monochrome => "monochrome",
            Self::BicolorBlackRed => "bicolor_black_red",
            Self::FullColor => "full_color",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "monochrome" => Ok(Self::Monochrome),
            "bicolor_black_red" => Ok(Self::BicolorBlackRed),
            "full_color" => Ok(Self::FullColor),
            _ => bail!("色彩模式无效"),
        }
    }
}

pub(crate) type JsonMap = Map<String, Value>;

pub(crate) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub(crate) fn is_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub(crate) fn is_safe_asset_ref(s: &str) -> bool {
    is_identifier(s) && s != "." && s != ".." && !s.contains("..")
}

pub(crate) fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| (c as u32) < 0x20 || (c as u32) == 0x7f)
}

pub(crate) fn is_opaque_color(value: &str) -> bool {
    parse_color_rgba(value).is_some_and(|[_, _, _, a]| a == 255)
}

pub(crate) fn as_finite_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

pub(crate) fn as_js_integer(v: &Value) -> Option<i64> {
    if let Some(i) = v.as_i64() {
        return Some(i);
    }
    let f = v.as_f64()?;
    if f.is_finite() && f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 {
        Some(f as i64)
    } else {
        None
    }
}

pub(crate) fn req_str<'a>(m: &'a JsonMap, k: &str, msg: &str) -> Result<&'a str> {
    m.get(k).and_then(Value::as_str).context(msg.to_owned())
}

pub(crate) fn req_bool(m: &JsonMap, k: &str, msg: &str) -> Result<bool> {
    m.get(k).and_then(Value::as_bool).context(msg.to_owned())
}

pub(crate) fn req_f64(m: &JsonMap, k: &str, msg: &str) -> Result<f64> {
    m.get(k).and_then(as_finite_f64).context(msg.to_owned())
}

pub(crate) fn req_i64(m: &JsonMap, k: &str, msg: &str) -> Result<i64> {
    m.get(k).and_then(as_js_integer).context(msg.to_owned())
}

pub(crate) fn req_f64_range(m: &JsonMap, k: &str, lo: f64, hi: f64, msg: &str) -> Result<f64> {
    let n = req_f64(m, k, msg)?;
    ensure!((lo..=hi).contains(&n), "{msg}");
    Ok(n)
}

pub(crate) fn req_f64_gt(m: &JsonMap, k: &str, lo: f64, hi: f64, msg: &str) -> Result<f64> {
    let n = req_f64(m, k, msg)?;
    ensure!(n > lo && n <= hi, "{msg}");
    Ok(n)
}

pub(crate) fn req_i64_range(m: &JsonMap, k: &str, lo: i64, hi: i64, msg: &str) -> Result<i64> {
    let n = req_i64(m, k, msg)?;
    ensure!((lo..=hi).contains(&n), "{msg}");
    Ok(n)
}

pub(crate) fn req_str_len<'a>(m: &'a JsonMap, k: &str, max: usize, msg: &str) -> Result<&'a str> {
    let s = req_str(m, k, msg)?;
    ensure!(utf16_len(s) <= max, "{msg}");
    Ok(s)
}

pub(crate) fn req_str_in<'a>(m: &'a JsonMap, k: &str, ok: &[&str], msg: &str) -> Result<&'a str> {
    let s = req_str(m, k, msg)?;
    ensure!(ok.contains(&s), "{msg}");
    Ok(s)
}

pub(crate) fn opt_bool(m: &JsonMap, k: &str, msg: &str) -> Result<()> {
    if let Some(v) = m.get(k) {
        ensure!(v.is_boolean(), "{msg}");
    }
    Ok(())
}

pub(crate) fn opt_f64_range(m: &JsonMap, k: &str, lo: f64, hi: f64, msg: &str) -> Result<()> {
    if let Some(v) = m.get(k) {
        let n = as_finite_f64(v).context(msg.to_owned())?;
        ensure!((lo..=hi).contains(&n), "{msg}");
    }
    Ok(())
}

pub(crate) fn opt_i64_range(m: &JsonMap, k: &str, lo: i64, hi: i64, msg: &str) -> Result<()> {
    if let Some(v) = m.get(k) {
        let n = as_js_integer(v).context(msg.to_owned())?;
        ensure!((lo..=hi).contains(&n), "{msg}");
    }
    Ok(())
}

pub(crate) fn opt_str_len(m: &JsonMap, k: &str, max: usize, msg: &str) -> Result<()> {
    if let Some(v) = m.get(k) {
        let s = v.as_str().context(msg.to_owned())?;
        ensure!(utf16_len(s) <= max, "{msg}");
    }
    Ok(())
}

pub(crate) fn opt_str_in(m: &JsonMap, k: &str, ok: &[&str], msg: &str) -> Result<()> {
    if let Some(v) = m.get(k) {
        let s = v.as_str().context(msg.to_owned())?;
        ensure!(ok.contains(&s), "{msg}");
    }
    Ok(())
}

pub(crate) fn opt_name(m: &JsonMap, k: &str, msg: &str) -> Result<()> {
    if let Some(v) = m.get(k) {
        let s = v.as_str().context(msg.to_owned())?;
        ensure!(
            utf16_len(s) <= MAX_OBJECT_NAME_LEN && !has_control_chars(s),
            "{msg}"
        );
    }
    Ok(())
}

/// Checks strict membership in the opaque monochrome palette (`#000000`, `#FFFFFF`).
pub fn is_allowed_monochrome_color(value: &str) -> bool {
    matches!(
        parse_color_rgba(value),
        Some([0, 0, 0, 255] | [255, 255, 255, 255])
    )
}

/// Checks whether a color string is opaque and permitted under `mode`.
pub fn is_allowed_color_for_mode(value: &str, mode: UnifiedColorMode) -> bool {
    match mode {
        UnifiedColorMode::Monochrome => is_allowed_monochrome_color(value),
        UnifiedColorMode::BicolorBlackRed => is_allowed_bicolor_color(value),
        UnifiedColorMode::FullColor => is_opaque_color(value),
    }
}

pub(crate) fn validate_color(value: Option<&Value>, mode: UnifiedColorMode) -> Result<()> {
    let s = value.and_then(Value::as_str).context("颜色格式无效")?;
    ensure!(is_opaque_color(s), "颜色格式无效");
    match mode {
        UnifiedColorMode::Monochrome => ensure!(is_allowed_monochrome_color(s), "黑白模式仅限黑白"),
        UnifiedColorMode::BicolorBlackRed => {
            ensure!(is_allowed_bicolor_color(s), "黑红模式仅限黑白红");
        }
        UnifiedColorMode::FullColor => {}
    }
    Ok(())
}

pub(crate) fn validate_color_syntax(value: Option<&Value>) -> Result<()> {
    let s = value.and_then(Value::as_str).context("颜色格式无效")?;
    ensure!(is_opaque_color(s), "颜色格式无效");
    Ok(())
}

pub(crate) fn validate_crop_rect(value: Option<&Value>) -> Result<()> {
    let r = value.and_then(Value::as_object).context("裁剪区域无效")?;
    let x = req_f64(r, "x", "裁剪区域无效")?;
    let y = req_f64(r, "y", "裁剪区域无效")?;
    let w = req_f64(r, "w", "裁剪区域无效")?;
    let h = req_f64(r, "h", "裁剪区域无效")?;
    let ok = (0.0..=1.0).contains(&x)
        && (0.0..=1.0).contains(&y)
        && (w > 0.0 && w <= 1.0 && h > 0.0 && h <= 1.0)
        && (x + w <= 1.0 + CROP_EPSILON && y + h <= 1.0 + CROP_EPSILON);
    ensure!(ok, "裁剪区域无效");
    Ok(())
}

pub(crate) fn validate_image_filter(value: Option<&Value>, mode: UnifiedColorMode) -> Result<()> {
    let f = value.and_then(Value::as_object).context("滤镜参数无效")?;
    let preset = req_str_in(
        f,
        "preset",
        &["none", "mono", "fade", "vivid", "warm_red", "cool_blue"],
        "滤镜参数无效",
    )?;
    let b = req_f64_range(f, "brightness", -100.0, 100.0, "滤镜参数无效")?;
    let c = req_f64_range(f, "contrast", -100.0, 100.0, "滤镜参数无效")?;
    let s = req_f64_range(f, "saturation", -100.0, 100.0, "滤镜参数无效")?;
    if mode != UnifiedColorMode::FullColor {
        let identity = preset == "none" && b == 0.0 && c == 0.0 && s == 0.0;
        ensure!(identity, "当前模式不支持图片滤镜");
    }
    Ok(())
}

struct CanvasSummary {
    width_mm: f64,
    height_mm: f64,
    orientation: &'static str,
    type_id: String,
    label_shape_kind: Option<&'static str>,
}

fn validate_canvas(canvas: Option<&Value>) -> Result<CanvasSummary> {
    let c = canvas.and_then(Value::as_object).context("画布参数无效")?;
    let w = req_f64_range(c, "width_mm", 1.0, 1000.0, "标签尺寸或分辨率超出范围")?;
    let h = req_f64_range(c, "height_mm", 1.0, 1000.0, "标签尺寸或分辨率超出范围")?;
    let dpi = req_f64_range(c, "dpi", MIN_DPI, MAX_DPI, "标签尺寸或分辨率超出范围")?;
    let (pxw, pxh) = ((w * dpi / 25.4).ceil(), (h * dpi / 25.4).ceil());
    let within_px = pxw <= 20_000.0 && pxh <= 20_000.0 && pxw * pxh <= 16_000_000.0;
    ensure!(within_px, "画布超出尺寸上限");

    let type_id = req_str_len(c, "type_id", 128, "版式类型无效")?;
    ensure!(!has_control_chars(type_id), "版式类型无效");
    let orientation = match req_str(c, "orientation", "画布方向无效")? {
        "landscape" => "landscape",
        "portrait" => "portrait",
        _ => bail!("画布方向无效"),
    };
    req_str_in(c, "length_mode", &["fixed", "auto"], "长度模式无效")?;
    req_str_in(
        c,
        "margin_preset",
        &["none", "small", "medium", "large", "custom"],
        "边距预设无效",
    )?;
    req_bool(c, "margin_uniform", "统一边距设置无效")?;

    let margins = c
        .get("margins_mm")
        .and_then(Value::as_object)
        .context("边距参数无效")?;
    let top = req_f64_range(margins, "top", 0.0, 500.0, "边距须在 0–500 mm 之间")?;
    let right = req_f64_range(margins, "right", 0.0, 500.0, "边距须在 0–500 mm 之间")?;
    let bottom = req_f64_range(margins, "bottom", 0.0, 500.0, "边距须在 0–500 mm 之间")?;
    let left = req_f64_range(margins, "left", 0.0, 500.0, "边距须在 0–500 mm 之间")?;
    ensure!(left + right < w && top + bottom < h, "边距超出画布尺寸");
    req_f64_range(c, "bleed_mm", 0.0, MAX_BLEED_MM, "出血参数无效")?;

    let label_shape_kind = match c.get("label_shape") {
        Some(v) => Some(
            crate::editor_store::shape::validate_label_shape_value(v)?
                .kind
                .as_media_shape_str(),
        ),
        None => None,
    };
    if let Some(cut_lines) = c.get("cut_lines") {
        crate::editor_store::shape::validate_cut_lines(cut_lines)?;
    }
    if let Some(media_selection) = c.get("media_selection") {
        validate_media_selection(media_selection)?;
    }

    Ok(CanvasSummary {
        width_mm: w,
        height_mm: h,
        orientation,
        type_id: type_id.to_owned(),
        label_shape_kind,
    })
}

fn validate_media_selection(raw: &Value) -> Result<()> {
    let ms = raw.as_object().context("耗材选择参数无效")?;
    req_str_in(ms, "mode", &["follow_loaded", "manual"], "耗材选择模式无效")?;
    for (key, max_len) in [
        ("adapter", 64usize),
        ("media_id", 128usize),
        ("label", 128usize),
        ("kind", 64usize),
    ] {
        if let Some(v) = ms.get(key) {
            let s = v.as_str().context("耗材选择参数无效")?;
            ensure!(
                utf16_len(s) <= max_len && !has_control_chars(s),
                "耗材选择参数无效"
            );
        }
    }
    for key in ["width_mm", "length_mm"] {
        if let Some(v) = ms.get(key)
            && !v.is_null()
        {
            let n = as_finite_f64(v).context("耗材尺寸超出范围")?;
            ensure!(n > 0.0 && n <= 1000.0, "耗材尺寸超出范围");
        }
    }
    if let Some(v) = ms.get("media_type")
        && !v.is_null()
    {
        let n = as_js_integer(v).context("耗材类型代码无效")?;
        ensure!((0..=255).contains(&n), "耗材类型代码无效");
    }
    if let Some(v) = ms.get("media_code")
        && !v.is_null()
    {
        let s = v.as_str().context("耗材规格代码无效")?;
        ensure!(
            utf16_len(s) <= 64 && !has_control_chars(s),
            "耗材规格代码无效"
        );
    }
    opt_bool(ms, "custom", "耗材自定义标记无效")?;
    Ok(())
}

fn validate_background(bg: Option<&Value>, mode: UnifiedColorMode) -> Result<()> {
    let b = bg.and_then(Value::as_object).context("背景参数无效")?;
    match b.get("kind").and_then(Value::as_str) {
        Some("color") if mode == UnifiedColorMode::Monochrome => {
            let s = req_str(b, "color", "颜色格式无效")?;
            let is_white = parse_color_rgba(s) == Some([255, 255, 255, 255]);
            ensure!(is_white, "黑白模式背景须为白色");
            Ok(())
        }
        Some("color") => validate_color(b.get("color"), mode),
        Some("pattern") => {
            ensure!(
                mode != UnifiedColorMode::Monochrome,
                "黑白模式不支持纹理背景"
            );
            let pid = req_str(b, "pattern_id", "背景参数无效")?;
            ensure!(is_identifier(pid), "背景参数无效");
            validate_color(b.get("primary_color"), mode)?;
            validate_color(b.get("secondary_color"), mode)?;
            req_f64_range(b, "scale", 0.1, 10.0, "背景参数无效")?;
            req_f64_range(b, "rotation_deg", -360.0, 360.0, "背景参数无效")?;
            Ok(())
        }
        Some("image") => {
            ensure!(
                mode == UnifiedColorMode::FullColor,
                "仅彩色模式支持照片背景"
            );
            let aid = req_str(b, "asset_id", "图片编号无效")?;
            ensure!(is_safe_asset_ref(aid), "图片编号无效");
            req_str_in(b, "fit", &["cover", "contain", "stretch"], "背景参数无效")?;
            validate_crop_rect(b.get("crop_rect"))?;
            validate_image_filter(b.get("filter"), mode)?;
            req_f64_range(b, "opacity", 0.0, 1.0, "透明度超出范围")?;
            Ok(())
        }
        _ => bail!("不支持该背景类型"),
    }
}

fn validate_page_frame(frame: Option<&Value>, mode: UnifiedColorMode) -> Result<()> {
    let val = frame.context("边框参数无效")?;
    if val.is_null() {
        return Ok(());
    }
    let f = val.as_object().context("边框参数无效")?;
    let fid = req_str(f, "frame_id", "边框参数无效")?;
    ensure!(is_identifier(fid), "边框参数无效");
    validate_color(f.get("primary_color"), mode)?;
    validate_color(f.get("secondary_color"), mode)?;
    req_f64_range(f, "inset_mm", 0.0, 50.0, "边框参数无效")?;
    req_f64_range(f, "stroke_scale", 0.1, 10.0, "边框参数无效")?;
    Ok(())
}

fn validate_groups(groups: Option<&Value>) -> Result<HashMap<String, Option<String>>> {
    let list = groups.and_then(Value::as_array).context("编组列表无效")?;
    ensure!(list.len() <= MAX_GROUP_COUNT, "编组数量超出上限");
    let mut parents = HashMap::with_capacity(list.len());
    for item in list {
        let g = item.as_object().context("编组格式无效")?;
        let id = req_str(g, "id", "编组编号无效")?;
        ensure!(
            is_identifier(id) && !parents.contains_key(id),
            "编组编号无效或重复"
        );
        let name = req_str(g, "name", "编组名称无效")?;
        let name_ok = utf16_len(name) <= MAX_OBJECT_NAME_LEN && !has_control_chars(name);
        ensure!(name_ok, "编组名称无效");
        let parent_val = g.get("parent_id").context("父编组编号无效")?;
        let parent_id = if parent_val.is_null() {
            None
        } else {
            let pid = parent_val.as_str().context("父编组编号无效")?;
            ensure!(is_identifier(pid) && pid != id, "父编组编号无效");
            Some(pid.to_owned())
        };
        for flag in ["collapsed", "visible", "locked"] {
            req_bool(g, flag, "编组开关属性无效")?;
        }
        parents.insert(id.to_owned(), parent_id);
    }
    for (id, parent) in &parents {
        let mut cursor = parent.as_deref();
        let mut depth = 1usize;
        let mut seen = HashSet::from([id.as_str()]);
        while let Some(pid) = cursor {
            ensure!(parents.contains_key(pid), "父编组不存在");
            ensure!(seen.insert(pid), "编组存在循环引用");
            depth += 1;
            ensure!(depth <= MAX_GROUP_DEPTH, "编组嵌套深度超出上限");
            cursor = parents.get(pid).and_then(|p| p.as_deref());
        }
    }
    Ok(parents)
}

/// Validates a `schema_version: 3` unified label document and returns its compact summary JSON.
pub fn validate_unified_document(doc: &Value) -> Result<Value> {
    let root = doc.as_object().context("文档格式无效")?;
    let ver = root.get("schema_version").and_then(as_js_integer);
    ensure!(
        ver == Some(UNIFIED_DOCUMENT_SCHEMA_VERSION),
        "不支持的文档版本"
    );
    let mode = UnifiedColorMode::parse(req_str(root, "color_mode", "色彩模式无效")?)?;

    let canvas = validate_canvas(root.get("canvas"))?;
    validate_background(root.get("background"), mode)?;
    validate_page_frame(root.get("page_frame"), mode)?;
    let groups = validate_groups(root.get("groups"))?;
    let object_count = objects::validate_objects(root.get("objects"), mode, &groups)?;

    extras::validate_table_groups(root.get("table_groups").context("缺少表格列表")?, mode)?;
    extras::validate_mono_image_settings(root.get("image_settings").context("缺少图像参数")?)?;
    extras::validate_sequence(root.get("sequence").context("缺少流水号设置")?)?;
    extras::validate_guides(root.get("guides").context("缺少参考线列表")?)?;
    req_bool(root, "guides_locked", "参考线锁定设置无效")?;
    let guide_regions = root.get("guide_regions").context("缺少辅助区域列表")?;
    extras::validate_guide_regions(guide_regions)?;
    crate::editor_store::shape::validate_guide_region_no_print(guide_regions)?;
    req_bool(root, "mirror_output", "镜像设置无效")?;
    extras::validate_print_prefs(root.get("print_prefs"), mode)?;

    let mut summary = json!({
        "schema_version": UNIFIED_DOCUMENT_SCHEMA_VERSION,
        "color_mode": mode.as_str(),
        "type_id": canvas.type_id,
        "width_mm": canvas.width_mm,
        "height_mm": canvas.height_mm,
        "orientation": canvas.orientation,
        "objects": object_count,
        "groups": groups.len(),
    });
    if let Some(kind) = canvas.label_shape_kind {
        summary["label_shape_kind"] = json!(kind);
    }
    Ok(summary)
}

/// Inserts every external `asset_id` referenced by a v2 or v3 document into `out`:
/// background image, image objects, and `kind == "image"` table-cell images.
pub(crate) fn collect_doc_asset_refs_into(doc: &Value, out: &mut impl Extend<String>) {
    if let Some(bg) = doc.get("background").and_then(Value::as_object)
        && bg.get("kind").and_then(Value::as_str) == Some("image")
        && let Some(id) = bg.get("asset_id").and_then(Value::as_str)
        && !id.is_empty()
    {
        out.extend(std::iter::once(id.to_owned()));
    }
    if let Some(objs) = doc.get("objects").and_then(Value::as_array) {
        for obj in objs {
            if obj.get("type").and_then(Value::as_str) == Some("image")
                && let Some(id) = obj.get("asset_id").and_then(Value::as_str)
                && !id.is_empty()
            {
                out.extend(std::iter::once(id.to_owned()));
            }
        }
    }
    if let Some(tables) = doc.get("table_groups").and_then(Value::as_array) {
        for table in tables {
            if let Some(cells) = table.get("cells").and_then(Value::as_array) {
                for cell in cells {
                    if cell.get("kind").and_then(Value::as_str) == Some("image")
                        && let Some(img) = cell.get("image").and_then(Value::as_object)
                        && let Some(id) = img.get("asset_id").and_then(Value::as_str)
                        && !id.is_empty()
                    {
                        out.extend(std::iter::once(id.to_owned()));
                    }
                }
            }
        }
    }
}

/// Extracts all unique external `asset_id` references from a unified document, sorted lexicographically.
pub fn extract_unified_asset_references(doc: &Value) -> Vec<String> {
    let mut refs = BTreeSet::new();
    collect_doc_asset_refs_into(doc, &mut refs);
    refs.into_iter().collect()
}
