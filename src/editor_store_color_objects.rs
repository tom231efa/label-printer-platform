//! Object-level validation for schema v2 color label documents, matching
//! `frontend/color-editor/src/model/validation-objects.ts`.
use super::{
    ColorMode, MAX_DASH_SEGMENTS, MAX_OBJECT_COUNT, MAX_STICKER_PALETTE_SLOTS,
    MAX_TEXT_CONTENT_LENGTH, as_finite_f64, as_js_integer, has_control_chars, is_identifier,
    is_safe_asset_ref, validate_color, validate_color_syntax, validate_crop_rect,
    validate_image_filter,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value};
use std::collections::HashSet;

const MAX_ASSET_PIXEL_DIMENSION: i64 = 16_384;
const MAX_STROKE_WIDTH_MM: f64 = 50.0;

fn validate_dash(value: Option<&Value>) -> Result<()> {
    let arr = value.and_then(Value::as_array).context("虚线参数无效")?;
    ensure!(arr.len() <= MAX_DASH_SEGMENTS, "虚线参数无效");
    for seg in arr {
        let n = as_finite_f64(seg).context("虚线参数无效")?;
        ensure!(n >= 0.0, "虚线参数无效");
    }
    Ok(())
}

fn validate_text_object(obj: &Map<String, Value>, mode: ColorMode) -> Result<()> {
    let content = obj
        .get("content")
        .and_then(Value::as_str)
        .context("文字内容无效")?;
    ensure!(
        content.encode_utf16().count() <= MAX_TEXT_CONTENT_LENGTH,
        "文字内容过长"
    );

    let font = obj
        .get("font_family")
        .and_then(Value::as_str)
        .context("字体名称无效")?;
    ensure!(
        !font.trim().is_empty() && font.encode_utf16().count() <= 200 && !has_control_chars(font),
        "字体名称无效"
    );

    let size_pt = obj
        .get("font_size_pt")
        .and_then(as_finite_f64)
        .context("文字排版参数无效")?;
    ensure!((1.0..=500.0).contains(&size_pt), "文字排版参数无效");

    for flag in ["bold", "italic", "underline", "vertical"] {
        ensure!(
            obj.get(flag).is_some_and(Value::is_boolean),
            "对象开关属性无效"
        );
    }

    ensure!(
        matches!(
            obj.get("align").and_then(Value::as_str),
            Some("left" | "center" | "right")
        ),
        "文字对齐方式无效"
    );

    let line_height = obj
        .get("line_height")
        .and_then(as_finite_f64)
        .context("文字排版参数无效")?;
    ensure!((0.5..=5.0).contains(&line_height), "文字排版参数无效");

    let letter_spacing = obj
        .get("letter_spacing")
        .and_then(as_finite_f64)
        .context("文字排版参数无效")?;
    ensure!(
        (-50.0..=200.0).contains(&letter_spacing),
        "文字排版参数无效"
    );

    let fill = obj
        .get("fill")
        .and_then(Value::as_object)
        .context("文字填充无效")?;
    ensure!(
        fill.get("kind").and_then(Value::as_str) == Some("solid"),
        "文字填充无效"
    );
    validate_color(fill.get("color"), mode)?;

    let deco = obj
        .get("deco")
        .and_then(Value::as_object)
        .context("文字装饰参数无效")?;
    let style = deco
        .get("style")
        .and_then(Value::as_str)
        .context("文字装饰参数无效")?;
    ensure!(
        matches!(style, "none" | "outline" | "shadow" | "shadow_outline"),
        "文字装饰参数无效"
    );
    let has_outline = matches!(style, "outline" | "shadow_outline");
    let has_shadow = matches!(style, "shadow" | "shadow_outline");

    let stroke_w = deco
        .get("stroke_width_mm")
        .and_then(as_finite_f64)
        .context("文字装饰参数无效")?;
    ensure!((0.0..=20.0).contains(&stroke_w), "文字装饰参数无效");

    if has_outline {
        validate_color(deco.get("stroke_color"), mode)?;
    } else {
        validate_color_syntax(deco.get("stroke_color"))?;
    }
    if has_shadow {
        validate_color(deco.get("shadow_color"), mode)?;
    } else {
        validate_color_syntax(deco.get("shadow_color"))?;
    }

    let blur = deco
        .get("shadow_blur_mm")
        .and_then(as_finite_f64)
        .context("文字装饰参数无效")?;
    ensure!((0.0..=20.0).contains(&blur), "文字装饰参数无效");
    ensure!(
        deco.get("shadow_offset_x_mm")
            .and_then(as_finite_f64)
            .is_some()
            && deco
                .get("shadow_offset_y_mm")
                .and_then(as_finite_f64)
                .is_some(),
        "文字装饰参数无效"
    );
    Ok(())
}

fn validate_image_object(obj: &Map<String, Value>) -> Result<()> {
    let aid = obj
        .get("asset_id")
        .and_then(Value::as_str)
        .context("图片编号无效")?;
    ensure!(is_safe_asset_ref(aid), "图片编号无效");

    let nw = obj
        .get("natural_width")
        .and_then(as_js_integer)
        .context("图片尺寸无效")?;
    let nh = obj
        .get("natural_height")
        .and_then(as_js_integer)
        .context("图片尺寸无效")?;
    ensure!(
        (1..=MAX_ASSET_PIXEL_DIMENSION).contains(&nw)
            && (1..=MAX_ASSET_PIXEL_DIMENSION).contains(&nh),
        "图片尺寸无效"
    );

    validate_crop_rect(obj.get("crop_rect"))?;
    ensure!(
        matches!(
            obj.get("trim_shape").and_then(Value::as_str),
            Some(
                "rectangle"
                    | "ellipse"
                    | "heart"
                    | "star"
                    | "explosion"
                    | "scalloped"
                    | "zigzagged"
                    | "banner"
            )
        ),
        "裁切形状无效"
    );
    validate_image_filter(obj.get("filter"))?;
    ensure!(
        matches!(
            obj.get("bicolor_mode").and_then(Value::as_str),
            Some("threshold" | "dither")
        ),
        "黑红分色方式无效"
    );
    Ok(())
}

fn validate_shape_object(obj: &Map<String, Value>, mode: ColorMode) -> Result<()> {
    ensure!(
        matches!(
            obj.get("shape_kind").and_then(Value::as_str),
            Some("rectangle" | "rounded_rectangle" | "circle" | "triangle" | "hexagon" | "star")
        ),
        "图形类型无效"
    );
    let radius = obj
        .get("corner_radius_mm")
        .and_then(as_finite_f64)
        .context("圆角半径无效")?;
    ensure!(radius >= 0.0, "圆角半径无效");

    let fill = obj
        .get("fill")
        .and_then(Value::as_object)
        .context("图形填充无效")?;
    match fill.get("kind").and_then(Value::as_str) {
        Some("solid") => validate_color(fill.get("color"), mode)?,
        Some("none") => {}
        _ => bail!("图形填充无效"),
    }

    let stroke_w = obj
        .get("stroke_width_mm")
        .and_then(as_finite_f64)
        .context("描边参数无效")?;
    ensure!(
        (0.0..=MAX_STROKE_WIDTH_MM).contains(&stroke_w),
        "描边参数无效"
    );
    if stroke_w > 0.0 {
        validate_color(obj.get("stroke_color"), mode)?;
    } else {
        validate_color_syntax(obj.get("stroke_color"))?;
    }
    validate_dash(obj.get("dash"))
}

fn validate_line_object(obj: &Map<String, Value>, mode: ColorMode) -> Result<()> {
    for coord in ["x1_mm", "y1_mm", "x2_mm", "y2_mm"] {
        ensure!(
            obj.get(coord).and_then(as_finite_f64).is_some(),
            "线条坐标无效"
        );
    }
    let stroke_w = obj
        .get("stroke_width_mm")
        .and_then(as_finite_f64)
        .context("描边参数无效")?;
    ensure!(
        stroke_w > 0.0 && stroke_w <= MAX_STROKE_WIDTH_MM,
        "描边参数无效"
    );
    validate_color(obj.get("stroke_color"), mode)?;
    validate_dash(obj.get("dash"))?;
    ensure!(
        obj.get("start_cap").and_then(Value::as_str) == Some("none")
            && obj.get("end_cap").and_then(Value::as_str) == Some("none"),
        "不支持该线条端点"
    );
    Ok(())
}

fn validate_sticker_object(obj: &Map<String, Value>, mode: ColorMode) -> Result<()> {
    let sid = obj
        .get("sticker_id")
        .and_then(Value::as_str)
        .context("贴纸编号无效")?;
    ensure!(is_identifier(sid), "贴纸编号无效");

    let overrides = obj
        .get("palette_overrides")
        .and_then(Value::as_object)
        .context("贴纸色槽无效")?;
    ensure!(
        overrides.len() <= MAX_STICKER_PALETTE_SLOTS,
        "贴纸色槽超出上限"
    );
    for (slot, color) in overrides {
        ensure!(
            !slot.trim().is_empty() && !has_control_chars(slot),
            "贴纸色槽无效"
        );
        validate_color(Some(color), mode)?;
    }
    Ok(())
}

pub(super) fn validate_objects(objects: Option<&Value>, mode: ColorMode) -> Result<usize> {
    let list = objects
        .and_then(Value::as_array)
        .context("缺少编辑对象列表")?;
    ensure!(list.len() <= MAX_OBJECT_COUNT, "对象数量超出上限");

    let mut seen_ids = HashSet::with_capacity(list.len());
    for item in list {
        let obj = item.as_object().context("对象格式无效")?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .context("对象编号无效")?;
        ensure!(is_identifier(id), "对象编号无效");
        ensure!(seen_ids.insert(id), "对象编号重复");

        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .context("对象名称无效")?;
        ensure!(
            name.encode_utf16().count() <= 200 && !has_control_chars(name),
            "对象名称无效"
        );

        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .context("不支持该对象类型")?;
        let is_line = kind == "line";

        let x = obj
            .get("x_mm")
            .and_then(as_finite_f64)
            .context("对象几何参数无效")?;
        let y = obj
            .get("y_mm")
            .and_then(as_finite_f64)
            .context("对象几何参数无效")?;
        let w = obj
            .get("width_mm")
            .and_then(as_finite_f64)
            .context("对象几何参数无效")?;
        let h = obj
            .get("height_mm")
            .and_then(as_finite_f64)
            .context("对象几何参数无效")?;
        let _ = (x, y);
        if is_line {
            ensure!(w >= 0.0 && h >= 0.0, "对象几何参数无效");
        } else {
            ensure!(w > 0.0 && h > 0.0, "对象几何参数无效");
        }

        let rot = obj
            .get("rotation_deg")
            .and_then(as_finite_f64)
            .context("旋转角度超出范围")?;
        ensure!((-360.0..=360.0).contains(&rot), "旋转角度超出范围");

        let opacity = obj
            .get("opacity")
            .and_then(as_finite_f64)
            .context("透明度超出范围")?;
        ensure!((0.0..=1.0).contains(&opacity), "透明度超出范围");

        for flag in ["flip_x", "flip_y", "visible", "locked"] {
            ensure!(
                obj.get(flag).is_some_and(Value::is_boolean),
                "对象开关属性无效"
            );
        }

        match kind {
            "text" => validate_text_object(obj, mode)?,
            "image" => validate_image_object(obj)?,
            "shape" => validate_shape_object(obj, mode)?,
            "line" => validate_line_object(obj, mode)?,
            "sticker" => validate_sticker_object(obj, mode)?,
            "cutline" => bail!("暂不支持该对象类型"),
            _ => bail!("不支持该对象类型"),
        }
    }
    Ok(list.len())
}
