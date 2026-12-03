//! Schema v2 color label document validation and asset-reference extraction,
//! aligned field-for-field with `frontend/color-editor/src/model/validation.ts`
//! and `validation-objects.ts`.
#[path = "editor_store_color_objects.rs"]
mod objects;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const COLOR_DOCUMENT_SCHEMA_VERSION: i64 = 2;
pub const MAX_OBJECT_COUNT: usize = 200;
pub const MAX_TEXT_CONTENT_LENGTH: usize = 4_000;
pub const MAX_STICKER_PALETTE_SLOTS: usize = 8;
pub const MAX_DASH_SEGMENTS: usize = 16;

const MAX_BLEED_MM: f64 = 5.0;
const MIN_REFERENCE_DPI: f64 = 72.0;
const MAX_REFERENCE_DPI: f64 = 1_200.0;
const CROP_EPSILON: f64 = 1e-6;

const VC500W_MAX_LENGTH_MM: f64 = 17.0 * 25.4; // 431.8 mm
const QL_BICOLOR_WIDTH_MM: f64 = 62.0;
const QL_BICOLOR_MIN_LENGTH_MM: f64 = 12.7;
const QL_BICOLOR_MAX_LENGTH_MM: f64 = 1_000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EditorKind {
    #[default]
    Mono,
    Color,
    Unified,
}

impl EditorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Color => "color",
            Self::Unified => "unified",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "mono" => Ok(Self::Mono),
            "color" => Ok(Self::Color),
            "unified" => Ok(Self::Unified),
            _ => bail!("编辑器类型无效"),
        }
    }

    pub fn resolve(query: Option<&str>, body: Option<&str>) -> Result<Self> {
        match (query, body) {
            (Some(q), Some(b)) => {
                let qk = Self::parse(q)?;
                let bk = Self::parse(b)?;
                ensure!(qk == bk, "编辑器类型不一致");
                Ok(qk)
            }
            (Some(v), None) | (None, Some(v)) => Self::parse(v),
            (None, None) => Ok(Self::Mono),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ColorMode {
    FullColor,
    BicolorBlackRed,
}

fn is_identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_safe_asset_ref(s: &str) -> bool {
    is_identifier(s) && s != "." && s != ".." && !s.contains("..")
}

fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| {
        let code = c as u32;
        code < 0x20 || code == 0x7f
    })
}

fn as_finite_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

fn as_js_integer(v: &Value) -> Option<i64> {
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

fn parse_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_hex_byte(hi: u8, lo: u8) -> Option<u8> {
    Some((parse_hex_nibble(hi)? << 4) | parse_hex_nibble(lo)?)
}

fn parse_u8_channel(raw: &str) -> Option<u8> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let v: u16 = s.parse().ok()?;
    u8::try_from(v).ok()
}

fn parse_rgba_alpha(raw: &str) -> Option<u8> {
    let s = raw.trim();
    let valid_grammar = if s == "0" || s == "1" {
        true
    } else if let Some(rest) = s.strip_prefix("1.") {
        !rest.is_empty() && rest.bytes().all(|b| b == b'0')
    } else if let Some(rest) = s.strip_prefix("0.").or_else(|| s.strip_prefix('.')) {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    };
    if !valid_grammar {
        return None;
    }
    let alpha: f64 = s.parse().ok()?;
    if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
        return None;
    }
    Some((alpha * 255.0).round() as u8)
}

/// Parses strict CSS hex (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) or `rgb()`/`rgba()`
/// identically to `frontend/color-editor/src/model/color-ops.ts::parseColorRgba`.
pub fn parse_color_rgba(value: &str) -> Option<[u8; 4]> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        let bytes = hex.as_bytes();
        return match bytes.len() {
            3 => Some([
                parse_hex_byte(bytes[0], bytes[0])?,
                parse_hex_byte(bytes[1], bytes[1])?,
                parse_hex_byte(bytes[2], bytes[2])?,
                255,
            ]),
            4 => Some([
                parse_hex_byte(bytes[0], bytes[0])?,
                parse_hex_byte(bytes[1], bytes[1])?,
                parse_hex_byte(bytes[2], bytes[2])?,
                parse_hex_byte(bytes[3], bytes[3])?,
            ]),
            6 => Some([
                parse_hex_byte(bytes[0], bytes[1])?,
                parse_hex_byte(bytes[2], bytes[3])?,
                parse_hex_byte(bytes[4], bytes[5])?,
                255,
            ]),
            8 => Some([
                parse_hex_byte(bytes[0], bytes[1])?,
                parse_hex_byte(bytes[2], bytes[3])?,
                parse_hex_byte(bytes[4], bytes[5])?,
                parse_hex_byte(bytes[6], bytes[7])?,
            ]),
            _ => None,
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = lower.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() != 3 {
            return None;
        }
        return Some([
            parse_u8_channel(parts[0])?,
            parse_u8_channel(parts[1])?,
            parse_u8_channel(parts[2])?,
            255,
        ]);
    }

    if let Some(inner) = lower
        .strip_prefix("rgba(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() != 4 {
            return None;
        }
        return Some([
            parse_u8_channel(parts[0])?,
            parse_u8_channel(parts[1])?,
            parse_u8_channel(parts[2])?,
            parse_rgba_alpha(parts[3])?,
        ]);
    }

    None
}

pub fn is_valid_color_string(value: &str) -> bool {
    parse_color_rgba(value).is_some()
}

/// Checks strict membership in the opaque QL black/red/white palette
/// (`#000000`, `#D62828`, `#FFFFFF`).
pub fn is_allowed_bicolor_color(value: &str) -> bool {
    matches!(
        parse_color_rgba(value),
        Some([0, 0, 0, 255] | [214, 40, 40, 255] | [255, 255, 255, 255])
    )
}

fn validate_color(value: Option<&Value>, mode: ColorMode) -> Result<()> {
    let s = value.and_then(Value::as_str).context("颜色格式无效")?;
    ensure!(is_valid_color_string(s), "颜色格式无效");
    if mode == ColorMode::BicolorBlackRed {
        ensure!(is_allowed_bicolor_color(s), "黑红模式仅限黑白红");
    }
    Ok(())
}

fn validate_color_syntax(value: Option<&Value>) -> Result<()> {
    let s = value.and_then(Value::as_str).context("颜色格式无效")?;
    ensure!(is_valid_color_string(s), "颜色格式无效");
    Ok(())
}

fn vc500w_min_length_mm(width_mm: f64) -> Option<f64> {
    if width_mm == 9.0 || width_mm == 12.0 {
        Some(16.0)
    } else if width_mm == 19.0 {
        Some(19.0)
    } else if width_mm == 25.0 {
        Some(25.4)
    } else if width_mm == 50.0 {
        Some(50.0)
    } else {
        None
    }
}

fn validate_crop_rect(value: Option<&Value>) -> Result<()> {
    let rect = value.and_then(Value::as_object).context("裁剪区域无效")?;
    let x = rect
        .get("x")
        .and_then(as_finite_f64)
        .context("裁剪区域无效")?;
    let y = rect
        .get("y")
        .and_then(as_finite_f64)
        .context("裁剪区域无效")?;
    let w = rect
        .get("w")
        .and_then(as_finite_f64)
        .context("裁剪区域无效")?;
    let h = rect
        .get("h")
        .and_then(as_finite_f64)
        .context("裁剪区域无效")?;
    ensure!(
        (0.0..=1.0).contains(&x)
            && (0.0..=1.0).contains(&y)
            && w > 0.0
            && w <= 1.0
            && h > 0.0
            && h <= 1.0
            && x + w <= 1.0 + CROP_EPSILON
            && y + h <= 1.0 + CROP_EPSILON,
        "裁剪区域无效"
    );
    Ok(())
}

fn validate_image_filter(value: Option<&Value>) -> Result<()> {
    let filter = value.and_then(Value::as_object).context("滤镜参数无效")?;
    let preset = filter
        .get("preset")
        .and_then(Value::as_str)
        .context("滤镜参数无效")?;
    ensure!(
        matches!(
            preset,
            "none" | "mono" | "fade" | "vivid" | "warm_red" | "cool_blue"
        ),
        "滤镜参数无效"
    );
    for key in ["brightness", "contrast", "saturation"] {
        let num = filter
            .get(key)
            .and_then(as_finite_f64)
            .context("滤镜参数无效")?;
        ensure!((-100.0..=100.0).contains(&num), "滤镜参数无效");
    }
    Ok(())
}

fn validate_canvas(canvas: Option<&Value>, mode: ColorMode) -> Result<(f64, f64, &'static str)> {
    let c = canvas.and_then(Value::as_object).context("画布参数无效")?;
    let width_mm = c
        .get("width_mm")
        .and_then(as_finite_f64)
        .context("画布宽度不受支持")?;
    let length_mm = c
        .get("length_mm")
        .and_then(as_finite_f64)
        .context("画布长度超出范围")?;

    match mode {
        ColorMode::FullColor => {
            let min_len = vc500w_min_length_mm(width_mm).context("画布宽度不受支持")?;
            ensure!(
                (min_len..=VC500W_MAX_LENGTH_MM).contains(&length_mm),
                "画布长度超出范围"
            );
        }
        ColorMode::BicolorBlackRed => {
            ensure!(width_mm == QL_BICOLOR_WIDTH_MM, "画布宽度不受支持");
            ensure!(
                (QL_BICOLOR_MIN_LENGTH_MM..=QL_BICOLOR_MAX_LENGTH_MM).contains(&length_mm),
                "画布长度超出范围"
            );
        }
    }

    ensure!(
        c.get("auto_length").is_some_and(Value::is_boolean),
        "画布参数无效"
    );
    let orientation = match c.get("orientation").and_then(Value::as_str) {
        Some("horizontal") => "horizontal",
        Some("vertical") => "vertical",
        _ => bail!("画布方向无效"),
    };
    ensure!(
        matches!(
            c.get("margin_preset").and_then(Value::as_str),
            Some("none" | "small" | "medium" | "large" | "custom")
        ),
        "边距预设无效"
    );

    let margins = c
        .get("margin_mm")
        .and_then(Value::as_object)
        .context("边距参数无效")?;
    let top = margins
        .get("top")
        .and_then(as_finite_f64)
        .context("边距参数无效")?;
    let right = margins
        .get("right")
        .and_then(as_finite_f64)
        .context("边距参数无效")?;
    let bottom = margins
        .get("bottom")
        .and_then(as_finite_f64)
        .context("边距参数无效")?;
    let left = margins
        .get("left")
        .and_then(as_finite_f64)
        .context("边距参数无效")?;
    ensure!(
        top >= 0.0 && right >= 0.0 && bottom >= 0.0 && left >= 0.0,
        "边距参数无效"
    );
    let (display_w, display_h) = if orientation == "horizontal" {
        (length_mm, width_mm)
    } else {
        (width_mm, length_mm)
    };
    ensure!(
        left + right < display_w && top + bottom < display_h,
        "边距超出画布尺寸"
    );

    let bleed = c
        .get("bleed_mm")
        .and_then(as_finite_f64)
        .context("出血参数无效")?;
    ensure!((0.0..=MAX_BLEED_MM).contains(&bleed), "出血参数无效");

    let dpi = c
        .get("reference_dpi")
        .and_then(as_finite_f64)
        .context("参考分辨率无效")?;
    ensure!(
        (MIN_REFERENCE_DPI..=MAX_REFERENCE_DPI).contains(&dpi),
        "参考分辨率无效"
    );

    Ok((width_mm, length_mm, orientation))
}

fn validate_background(bg: Option<&Value>, mode: ColorMode) -> Result<()> {
    let b = bg.and_then(Value::as_object).context("背景参数无效")?;
    match b.get("kind").and_then(Value::as_str) {
        Some("color") => validate_color(b.get("color"), mode),
        Some("pattern") => {
            let pid = b
                .get("pattern_id")
                .and_then(Value::as_str)
                .context("背景参数无效")?;
            ensure!(is_identifier(pid), "背景参数无效");
            validate_color(b.get("primary_color"), mode)?;
            validate_color(b.get("secondary_color"), mode)?;
            let scale = b
                .get("scale")
                .and_then(as_finite_f64)
                .context("背景参数无效")?;
            ensure!((0.1..=10.0).contains(&scale), "背景参数无效");
            let rot = b
                .get("rotation_deg")
                .and_then(as_finite_f64)
                .context("背景参数无效")?;
            ensure!((-360.0..=360.0).contains(&rot), "背景参数无效");
            Ok(())
        }
        Some("image") => {
            let aid = b
                .get("asset_id")
                .and_then(Value::as_str)
                .context("图片编号无效")?;
            ensure!(is_safe_asset_ref(aid), "图片编号无效");
            ensure!(
                matches!(
                    b.get("fit").and_then(Value::as_str),
                    Some("cover" | "contain" | "stretch")
                ),
                "背景参数无效"
            );
            validate_crop_rect(b.get("crop_rect"))?;
            validate_image_filter(b.get("filter"))?;
            let opacity = b
                .get("opacity")
                .and_then(as_finite_f64)
                .context("透明度超出范围")?;
            ensure!((0.0..=1.0).contains(&opacity), "透明度超出范围");
            Ok(())
        }
        _ => bail!("不支持该背景类型"),
    }
}

fn validate_frame(frame: Option<&Value>, mode: ColorMode) -> Result<()> {
    let Some(val) = frame else {
        bail!("边框参数无效");
    };
    if val.is_null() {
        return Ok(());
    }
    let f = val.as_object().context("边框参数无效")?;
    let fid = f
        .get("frame_id")
        .and_then(Value::as_str)
        .context("边框参数无效")?;
    ensure!(is_identifier(fid), "边框参数无效");
    validate_color(f.get("primary_color"), mode)?;
    validate_color(f.get("secondary_color"), mode)?;
    let inset = f
        .get("inset_mm")
        .and_then(as_finite_f64)
        .context("边框参数无效")?;
    ensure!((0.0..=50.0).contains(&inset), "边框参数无效");
    let stroke_scale = f
        .get("stroke_scale")
        .and_then(as_finite_f64)
        .context("边框参数无效")?;
    ensure!((0.1..=10.0).contains(&stroke_scale), "边框参数无效");
    Ok(())
}

fn validate_print_prefs(prefs: Option<&Value>, mode: ColorMode) -> Result<()> {
    let p = prefs.and_then(Value::as_object).context("打印偏好无效")?;
    ensure!(
        matches!(
            p.get("mode").and_then(Value::as_str),
            Some("vivid" | "color")
        ),
        "打印模式无效"
    );
    let brightness = p
        .get("brightness")
        .and_then(as_js_integer)
        .context("亮度超出范围")?;
    ensure!((-3..=3).contains(&brightness), "亮度超出范围");

    let cb = p
        .get("color_balance")
        .and_then(Value::as_array)
        .context("色彩平衡无效")?;
    ensure!(cb.len() == 3, "色彩平衡无效");
    for channel in cb {
        let v = as_js_integer(channel).context("色彩平衡无效")?;
        ensure!((-3..=3).contains(&v), "色彩平衡无效");
    }

    let cut = p
        .get("cut_mode")
        .and_then(Value::as_str)
        .context("切刀模式无效")?;
    match mode {
        ColorMode::FullColor => ensure!(matches!(cut, "full" | "half"), "切刀模式无效"),
        ColorMode::BicolorBlackRed => ensure!(matches!(cut, "full" | "none"), "切刀模式无效"),
    }
    Ok(())
}

/// Validates a `schema_version: 2` color label document against all frontend model rules
/// and returns its compact summary metadata JSON.
pub fn validate_color_document(doc: &Value) -> Result<Value> {
    let root = doc.as_object().context("文档格式无效")?;
    ensure!(
        root.get("schema_version").and_then(as_js_integer) == Some(COLOR_DOCUMENT_SCHEMA_VERSION),
        "不支持的文档版本"
    );
    let (mode, mode_str) = match root.get("color_mode").and_then(Value::as_str) {
        Some("full_color") => (ColorMode::FullColor, "full_color"),
        Some("bicolor_black_red") => (ColorMode::BicolorBlackRed, "bicolor_black_red"),
        _ => bail!("色彩模式无效"),
    };

    let (width_mm, length_mm, orientation) = validate_canvas(root.get("canvas"), mode)?;
    validate_background(root.get("background"), mode)?;
    validate_frame(root.get("frame"), mode)?;
    let object_count = objects::validate_objects(root.get("objects"), mode)?;
    validate_print_prefs(root.get("print_prefs"), mode)?;

    Ok(json!({
        "schema_version": COLOR_DOCUMENT_SCHEMA_VERSION,
        "color_mode": mode_str,
        "width_mm": width_mm,
        "length_mm": length_mm,
        "orientation": orientation,
        "objects": object_count,
    }))
}

/// Extracts all unique external `asset_id` references from a color document, sorted lexicographically.
pub fn extract_asset_references(doc: &Value) -> Vec<String> {
    let mut refs = BTreeSet::new();
    if let Some(bg) = doc.get("background").and_then(Value::as_object)
        && bg.get("kind").and_then(Value::as_str) == Some("image")
        && let Some(id) = bg.get("asset_id").and_then(Value::as_str)
        && !id.is_empty()
    {
        refs.insert(id.to_owned());
    }
    if let Some(objects) = doc.get("objects").and_then(Value::as_array) {
        for obj in objects {
            if obj.get("type").and_then(Value::as_str) == Some("image")
                && let Some(id) = obj.get("asset_id").and_then(Value::as_str)
                && !id.is_empty()
            {
                refs.insert(id.to_owned());
            }
        }
    }
    refs.into_iter().collect()
}
