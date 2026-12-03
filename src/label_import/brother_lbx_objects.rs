//! Shared Brother LBX context, style parsers, and text/datetime/arc-text converters.
use super::guard::{
    MAX_OBJECTS, XmlNode, ZipContents, check_font_fallback, format_valid_local_datetime,
    normalize_angle, normalize_mono_color, round_mm,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) struct LbxContext<'a> {
    pub(crate) assets: Option<&'a ZipContents>,
    pub(crate) objects: Vec<Value>,
    pub(crate) table_groups: Vec<Value>,
    pub(crate) sequence: Option<Value>,
    pub(crate) warnings: BTreeSet<String>,
}

impl<'a> LbxContext<'a> {
    pub(crate) fn push_object(&mut self, obj: Value) -> Result<()> {
        ensure!(self.objects.len() < MAX_OBJECTS, "标签对象最多 200 个");
        self.objects.push(obj);
        Ok(())
    }
}

pub(crate) fn pt_mm(s: &str) -> Result<f64> {
    let trimmed = s.trim();
    let raw = trimmed.strip_suffix("pt").context("坐标单位不支持")?;
    let v = raw.parse::<f64>().context("坐标数值无效")?;
    ensure!(v.is_finite() && v.abs() < 100_000.0, "坐标数值无效");
    Ok(v * 25.4 / 72.0)
}

pub(crate) fn opt_pt_mm(node: &XmlNode, attr: &str) -> Result<Option<f64>> {
    node.attr(attr).map(pt_mm).transpose()
}

pub(crate) fn parse_bool_flag(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim),
        Some("true" | "TRUE" | "1" | "255" | "-1")
    )
}

fn pen_line_style(raw: Option<&str>) -> &'static str {
    match raw.unwrap_or("SOLID") {
        "DASH" => "dash",
        "DOT" => "dot",
        "DASHDOT" => "dash_dot",
        "DASHDOTDOT" => "dash_dot_dot",
        _ => "solid",
    }
}

pub(crate) fn parse_stroke(
    style_node: &XmlNode,
    warnings: &mut BTreeSet<String>,
) -> Result<(String, f64, &'static str, bool)> {
    let Some(pen) = style_node.child("pt:pen") else {
        return Ok(("#000000".into(), 0.25, "solid", true));
    };
    let pen_style = pen.attr("style").unwrap_or("SOLID");
    if pen_style == "NULL" {
        return Ok(("transparent".into(), 0.25, "solid", false));
    }
    let color = pen
        .attr("color")
        .map(|c| normalize_mono_color(c, warnings))
        .unwrap_or("#000000");
    let wx = opt_pt_mm(pen, "widthX")?.unwrap_or(0.25);
    let wy = opt_pt_mm(pen, "widthY")?.unwrap_or(wx);
    let stroke_mm = round_mm(((wx + wy) * 0.5).clamp(0.05, 10.0));
    Ok((
        color.into(),
        stroke_mm,
        pen_line_style(Some(pen_style)),
        true,
    ))
}

pub(crate) fn parse_fill(
    style_node: &XmlNode,
    warnings: &mut BTreeSet<String>,
) -> (&'static str, &'static str, &'static str) {
    let Some(brush) = style_node.child("pt:brush") else {
        return ("none", "none", "#000000");
    };
    let bstyle = brush.attr("style").unwrap_or("NULL");
    if bstyle == "NULL" {
        return ("none", "none", "#000000");
    }
    let color = brush
        .attr("color")
        .map(|c| normalize_mono_color(c, warnings))
        .unwrap_or("#000000");
    match bstyle {
        "SOLID" => (color, "solid", color),
        "PATTERN" => match brush.attr("id").unwrap_or("0") {
            "0" => ("#ffffff", "solid", "#ffffff"),
            "1" => (color, "solid", color),
            "2" => (color, "dots_light", color),
            "3" => (color, "dots_dense", color),
            _ => (color, "solid", color),
        },
        "HATCH" | "HATCHED" => {
            let pat = match brush
                .attr("hatch")
                .or_else(|| brush.attr("id"))
                .unwrap_or("")
            {
                "HORIZONTAL" | "0" => "horizontal",
                "VERTICAL" | "1" => "vertical",
                "FDIAGONAL" | "2" => "diag_left",
                "BDIAGONAL" | "3" => "diag_right",
                "CROSS" | "4" => "cross",
                "DIAGCROSS" | "5" => "diag_cross",
                _ => "diag_right",
            };
            (color, pat, color)
        }
        _ => ("none", "none", "#000000"),
    }
}

pub(crate) fn base_object<'n>(
    n: &'n XmlNode,
    kind: &str,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<(Value, &'n XmlNode)> {
    let style = n.object_field("pt:objectStyle").context("对象缺少样式")?;
    let x = pt_mm(style.attr("x").context("对象缺少位置属性")?)?;
    let y = pt_mm(style.attr("y").context("对象缺少位置属性")?)?;
    let w = pt_mm(style.attr("width").context("对象缺少位置属性")?)?;
    let h = pt_mm(style.attr("height").context("对象缺少位置属性")?)?;
    ensure!(x.abs() <= 2000.0 && y.abs() <= 2000.0, "对象坐标超出范围");
    let angle_raw = style.attr("angle").unwrap_or("0").parse::<f64>()?;
    ensure!(angle_raw.is_finite(), "旋转角无效");
    let angle = normalize_angle(angle_raw);

    let mut obj = json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "type": kind,
        "x_mm": round_mm(x),
        "y_mm": round_mm(y),
        "width_mm": round_mm(w.clamp(0.1, 2000.0)),
        "height_mm": round_mm(h.clamp(0.1, 2000.0)),
        "rotation": round_mm(angle),
        "locked": false,
        "hidden": false,
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }
    if let Some(flip) = style.attr("flip")
        && flip != "NONE"
        && kind != "image"
    {
        ctx.warnings.insert("部分对象翻转效果未保留".into());
    }
    if let Some(expanded) = style.child("pt:expanded") {
        if let Some(name) = expanded.attr("objectName").map(str::trim)
            && !name.is_empty()
        {
            let truncated: String = name.chars().take(100).collect();
            obj["name"] = json!(truncated);
        }
        if let Some(lock_str) = expanded.attr("lock")
            && let Ok(bits) = lock_str.parse::<u32>()
        {
            if bits & 1 != 0 {
                obj["edit_locked"] = json!(true);
            }
            if bits & 2 != 0 {
                obj["locked"] = json!(true);
            }
        }
        if let Some(status) = expanded.attr("linkStatus")
            && status != "NONE"
            && let Some(link_id) = expanded.attr("linkID")
            && !link_id.is_empty()
            && link_id != "0"
        {
            obj["link_id"] = json!(format!("lbx-link-{link_id}"));
        }
        if expanded.attr("templateMergeType") == Some("FIELD") {
            ctx.warnings.insert("未导入外部数据库，请重新绑定".into());
        }
    }
    Ok((obj, style))
}

fn apply_font_info(
    obj: &mut Value,
    font_info: Option<&XmlNode>,
    ctx: &mut LbxContext<'_>,
) -> Result<f64> {
    let log_font = font_info.and_then(|fi| fi.child("text:logFont"));
    let font_ext = font_info.and_then(|fi| fi.child("text:fontExt"));

    let family = log_font
        .and_then(|f| f.attr("name"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Microsoft YaHei");
    check_font_fallback(family, &mut ctx.warnings);
    obj["font_family"] = json!(family);

    let size_mm = font_ext
        .and_then(|f| f.attr("size"))
        .map(pt_mm)
        .transpose()?
        .unwrap_or(4.0)
        .clamp(0.5, 200.0);
    obj["font_size_mm"] = json!(round_mm(size_mm));

    let weight = log_font
        .and_then(|f| f.attr("weight"))
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(400);
    obj["bold"] = json!(weight >= 600);
    obj["italic"] = json!(parse_bool_flag(log_font.and_then(|f| f.attr("italic"))));

    let underline_raw = font_ext.and_then(|f| f.attr("underline")).unwrap_or("0");
    obj["underline"] = json!(matches!(underline_raw, "1" | "-1" | "true"));
    if underline_raw == "2" {
        obj["double_underline"] = json!(true);
    }

    let strike_raw = font_ext.and_then(|f| f.attr("strikeout")).unwrap_or("0");
    obj["strike"] = json!(matches!(strike_raw, "1" | "-1" | "true"));
    if strike_raw == "2" {
        obj["double_strike"] = json!(true);
    }

    let mut effect = "none";
    let mut shadow = false;
    let mut invert = false;
    match font_ext
        .and_then(|f| f.attr("effect"))
        .unwrap_or("NOEFFECT")
    {
        "SHADOWLIGHT" => effect = "shadow_light",
        "SHADOW" => {
            effect = "shadow";
            shadow = true;
        }
        "HORIZONTAL" => effect = "horizontal_stripe",
        "OUTLINE" => effect = "outline",
        "SURROUND" => effect = "surround",
        "FRAMEOUT" => effect = "frame",
        "REVERSAL" => invert = true,
        _ => {}
    }
    obj["text_effect"] = json!(effect);
    obj["shadow"] = json!(shadow);
    if invert {
        obj["invert_text"] = json!(true);
    }

    let color = font_ext
        .and_then(|f| f.attr("textColor"))
        .map(|c| normalize_mono_color(c, &mut ctx.warnings))
        .unwrap_or("#000000");
    obj["color"] = json!(color);
    Ok(size_mm)
}

fn check_mixed_string_items(n: &XmlNode, ctx: &mut LbxContext<'_>) {
    let mut signatures = BTreeSet::new();
    for item in n.children.iter().filter(|c| c.name == "text:stringItem") {
        if let Some(fi) = item.child("text:ptFontInfo") {
            let lf = fi.child("text:logFont");
            let fe = fi.child("text:fontExt");
            let sig = (
                lf.and_then(|x| x.attr("name")).unwrap_or(""),
                lf.and_then(|x| x.attr("weight")).unwrap_or(""),
                parse_bool_flag(lf.and_then(|x| x.attr("italic"))),
                fe.and_then(|x| x.attr("size")).unwrap_or(""),
                fe.and_then(|x| x.attr("underline")).unwrap_or("0"),
                fe.and_then(|x| x.attr("strikeout")).unwrap_or("0"),
                fe.and_then(|x| x.attr("effect")).unwrap_or("NOEFFECT"),
            );
            signatures.insert(sig);
        }
    }
    if signatures.len() > 1 {
        ctx.warnings.insert("混排文字已统一为单一字样".into());
    }
}

pub(crate) fn import_text(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let (mut obj, style) = base_object(n, "text", group_id, ctx)?;
    let font_info = n.object_field("text:ptFontInfo");
    let size_mm = apply_font_info(&mut obj, font_info, ctx)?;
    check_mixed_string_items(n, ctx);

    let mut text = n
        .object_field("pt:data")
        .map(|d| d.text.clone())
        .unwrap_or_default();

    if let Some(num) = n.object_field("pt:numbering")
        && let Some(area) = num.child("pt:numArea")
        && let (Some(bgn), Some(end)) = (
            area.attr("bgn").and_then(|v| v.parse::<usize>().ok()),
            area.attr("end").and_then(|v| v.parse::<usize>().ok()),
        )
    {
        let char_len = text.chars().count();
        if end >= bgn && end < char_len {
            let span_len = end - bgn + 1;
            let sub: String = text.chars().skip(bgn).take(span_len).collect();
            let kind = if sub.chars().all(|c| c.is_ascii_digit()) {
                "numeric"
            } else {
                "alphabetic"
            };
            if ctx.sequence.is_none() && char_len <= 500 {
                ctx.sequence = Some(json!({
                    "enabled": true,
                    "field": "打印序号",
                    "mode": "substring",
                    "substring_template": text,
                    "substring_start": bgn,
                    "substring_length": span_len,
                    "substring_kind": kind,
                    "step": 1,
                    "repeat": 1,
                    "continue_offset": 0,
                    "reset_after_print": true,
                    "reset_per_record": false
                }));
                text = "{{打印序号}}".to_owned();
            } else {
                ctx.warnings.insert("部分连号规则已简化".into());
            }
        }
    }

    if text.chars().count() > 10_000 {
        text = text.chars().take(10_000).collect();
    }
    obj["text"] = json!(text);

    let align = n.object_field("text:textAlign");
    obj["align"] = json!(match align.and_then(|a| a.attr("horizontalAlignment")) {
        Some("CENTER") => "center",
        Some("RIGHT") => "right",
        Some("JUSTIFY" | "EQUALLEN") => "justify",
        _ => "left",
    });
    obj["valign"] = json!(match align.and_then(|a| a.attr("verticalAlignment")) {
        Some("CENTER") => "middle",
        Some("BOTTOM") => "bottom",
        _ => "top",
    });
    obj["baseline"] = json!(match align.and_then(|a| a.attr("inLineAlignment")) {
        Some("CENTER") => "center",
        _ => "standard",
    });

    if let Some(ctrl) = n.object_field("text:textControl") {
        let auto_lf = parse_bool_flag(ctrl.attr("autoLF"));
        let clip_frame = parse_bool_flag(ctrl.attr("clipFrame"));
        let shrink = parse_bool_flag(ctrl.attr("shrink"));
        let (mode, wrap, fix_frame) = match ctrl.attr("control").unwrap_or("FREE") {
            "AUTOLEN" => ("auto_length", false, false),
            "FIXEDFRAME" => (
                if auto_lf {
                    "fixed_frame_wrap"
                } else {
                    "fixed_frame"
                },
                auto_lf,
                true,
            ),
            "LONGTEXT" => ("long_text", true, false),
            "LONGTEXTFIXED" => {
                if clip_frame && !shrink {
                    ("clip", auto_lf, true)
                } else if auto_lf {
                    ("fixed_frame_wrap", true, true)
                } else {
                    ("fixed_frame", false, true)
                }
            }
            _ => ("free_size", auto_lf, false),
        };
        obj["text_box_mode"] = json!(mode);
        obj["wrap_text"] = json!(wrap);
        obj["fix_frame_size"] = json!(fix_frame);
        obj["keep_aspect"] = json!(parse_bool_flag(ctrl.attr("aspectNormal")));
    }

    let tstyle = n.object_field("text:textStyle");
    obj["vertical"] = json!(parse_bool_flag(tstyle.and_then(|s| s.attr("vertical"))));
    let char_space_pct = tstyle
        .and_then(|s| s.attr("charSpace"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    obj["letter_spacing_mm"] = json!(round_mm(
        (size_mm * char_space_pct / 100.0).clamp(-5.0, 50.0)
    ));

    let line_space_pct = tstyle
        .and_then(|s| s.attr("lineSpace"))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    obj["line_height"] = json!(round_mm((1.2 + line_space_pct / 100.0).clamp(0.7, 3.0)));
    obj["text_scale_x"] = json!(1);
    obj["text_scale_y"] = json!(1);
    obj["text_path"] = json!("straight");

    let (fill_color, fill_pat, _) = parse_fill(style, &mut ctx.warnings);
    if fill_pat != "none" && fill_color != "none" {
        obj["background_fill"] = json!("solid");
        obj["background_color"] = json!(fill_color);
    }

    ctx.push_object(obj)
}

fn map_brother_datetime_format(mode: &str, code: &str, ctx: &mut LbxContext<'_>) -> &'static str {
    ctx.warnings.insert("已转换日期格式，请核对".into());
    if mode.eq_ignore_ascii_case("TIME") {
        return match code {
            "0" => "HH:mm",
            "1" => "HH:mm:ss",
            "2" | "3" => "hh:mm A",
            "4" => "HH时mm分",
            _ => "HH:mm",
        };
    }
    match code {
        "0" | "7" => "YYYY/MM/DD",
        "1" => "YY/MM/DD",
        "2" => "MM/DD/YYYY",
        "3" | "9" => "MM/DD/YY",
        "4" | "11" => "DD/MM/YYYY",
        "5" => "DD/MM/YY",
        "6" => "YYYY-MM-DD",
        "8" => "M/D/YYYY",
        "10" => "YYYY.MM.DD",
        _ => "YYYY-MM-DD",
    }
}

pub(crate) fn import_datetime(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let (mut obj, _) = base_object(n, "datetime", group_id, ctx)?;
    apply_font_info(&mut obj, n.object_field("text:ptFontInfo"), ctx)?;

    let dt_style = n.object_field("text:dateTimeStyle");
    let mode = dt_style.and_then(|s| s.attr("mode")).unwrap_or("DATE");
    let fmt_code = dt_style.and_then(|s| s.attr("format")).unwrap_or("0");
    obj["dt_format"] = json!(map_brother_datetime_format(mode, fmt_code, ctx));
    obj["dt_update_mode"] = json!(
        if parse_bool_flag(dt_style.and_then(|s| s.attr("atPrint"))) {
            "at_print"
        } else {
            "manual"
        }
    );
    obj["dt_half_width"] = json!(
        dt_style
            .and_then(|s| s.attr("halfWidthDigits"))
            .map(|v| parse_bool_flag(Some(v)))
            .unwrap_or(true)
    );
    obj["align"] = json!(match dt_style.and_then(|a| a.attr("horizontalAlignment")) {
        Some("CENTER") => "center",
        Some("RIGHT") => "right",
        Some("JUSTIFY" | "EQUALLEN") => "justify",
        _ => "left",
    });
    obj["valign"] = json!(match dt_style.and_then(|a| a.attr("verticalAlignment")) {
        Some("CENTER") => "middle",
        Some("BOTTOM") => "bottom",
        _ => "top",
    });
    obj["vertical"] = json!(parse_bool_flag(dt_style.and_then(|s| s.attr("vertical"))));
    obj["text_box_mode"] = json!(
        if parse_bool_flag(dt_style.and_then(|s| s.attr("fixedFrame"))) {
            "fixed_frame"
        } else {
            "free_size"
        }
    );
    obj["keep_aspect"] = json!(parse_bool_flag(
        dt_style.and_then(|s| s.attr("aspectNormal"))
    ));
    obj["letter_spacing_mm"] = json!(0);
    obj["line_height"] = json!(1.2);
    obj["text_scale_x"] = json!(1);
    obj["text_scale_y"] = json!(1);
    obj["text_path"] = json!("straight");

    let mut offset = json!({"years":0,"months":0,"weeks":0,"days":0,"hours":0,"minutes":0});
    if let Some(ds) = dt_style
        && parse_bool_flag(ds.attr("addtion"))
        && let Some(period) = ds.attr("addPeriod").and_then(|v| v.parse::<i64>().ok())
    {
        let clamped = period.clamp(-9999, 9999);
        let unit_key = match ds.attr("units").unwrap_or("DAYS") {
            "YEARS" => "years",
            "MONTHS" => "months",
            "WEEKS" => "weeks",
            "HOURS" => "hours",
            "MINUTES" => "minutes",
            _ => "days",
        };
        offset[unit_key] = json!(clamped);
    }
    obj["dt_offset"] = offset;
    if let Some(field) = dt_style
        .and_then(|ds| ds.attr("additionMergeFieldName"))
        .filter(|s| !s.trim().is_empty())
    {
        obj["dt_offset_field"] = json!(field.chars().take(500).collect::<String>());
    } else {
        obj["dt_offset_field"] = json!("");
    }
    obj["dt_offset_field_unit"] = json!("days");
    obj["dt_offset_field_sign"] = json!(1);

    if let Some(dt_val) = n.object_field("text:dateAndTime")
        && let Some(date_s) = dt_val.attr("date")
    {
        let parts: Vec<&str> = date_s.split('-').collect();
        if parts.len() == 3
            && let (Ok(y), Ok(m), Ok(d)) = (
                parts[0].parse::<i32>(),
                parts[1].parse::<u32>(),
                parts[2].parse::<u32>(),
            )
        {
            let h = dt_val
                .attr("hour")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            let min = dt_val
                .attr("minute")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            if let Some(iso) = format_valid_local_datetime(y, m, d, h, min, 0) {
                obj["dt_fixed_value"] = json!(iso);
            }
        }
    }
    ctx.push_object(obj)
}

pub(crate) fn import_arrangetext(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let (mut obj, _) = base_object(n, "text", group_id, ctx)?;
    apply_font_info(&mut obj, n.object_field("text:ptFontInfo"), ctx)?;
    let text = n
        .object_field("pt:data")
        .map(|d| d.text.chars().take(10_000).collect::<String>())
        .unwrap_or_default();
    obj["text"] = json!(text);
    obj["align"] = json!("center");
    obj["valign"] = json!("middle");
    obj["vertical"] = json!(false);
    obj["letter_spacing_mm"] = json!(0);
    obj["line_height"] = json!(1.2);
    obj["text_scale_x"] = json!(1);
    obj["text_scale_y"] = json!(1);

    let astyle = n.object_field("text:arrangeTextStyle");
    let cat = astyle.and_then(|s| s.attr("category")).unwrap_or("CIRCLE");
    if matches!(cat, "CIRCLE" | "ARC") {
        let apos = n.object_field("text:arrangeTextPosition");
        let bgn = apos
            .and_then(|p| p.attr("beginOfRange"))
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(240.0);
        let end = apos
            .and_then(|p| p.attr("endOfRange"))
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(120.0);
        let mut span = (end - bgn).rem_euclid(360.0);
        if span < 10.0 {
            span = 120.0;
        }
        let span = span.clamp(15.0, 330.0);
        let reverse = parse_bool_flag(astyle.and_then(|s| s.attr("reverse")));
        let w = obj["width_mm"].as_f64().unwrap_or(16.0);
        let h = obj["height_mm"].as_f64().unwrap_or(16.0);
        obj["text_path"] = json!("arc");
        obj["arc_degrees"] = json!(round_mm(if reverse { -span } else { span }));
        obj["arc_radius_mm"] = json!(round_mm((w.min(h) * 0.45).max(2.0)));
        ctx.warnings.insert("弧形文字排版请核对".into());
    } else {
        obj["text_path"] = json!("straight");
        ctx.warnings.insert("艺术字路径已转为普通文字".into());
    }
    ctx.push_object(obj)
}
