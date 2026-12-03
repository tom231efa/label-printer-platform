//! Brother P-touch Editor LBX (`.lbx` ZIP package and standalone LBX `.xml`) importer.
use super::brother_lbx_barcode::import_barcode;
use super::brother_lbx_objects::{
    LbxContext, import_arrangetext, import_datetime, import_text, pt_mm,
};
use super::brother_lbx_shapes::{
    import_frame, import_image, import_poly, import_rect, import_symbol, import_table_or_cable,
};
use super::guard::{
    MAX_NESTING_DEPTH, XmlNode, ZipContents, encode_embedded_image, normalize_mono_color,
    parse_xml_tree, round_mm,
};
use crate::print_profiles::{
    FoldLine, FoldLineStyle, LabelShape, LabelShapeKind, LabelTails, LaminateZone, ShapeAxis,
    ShapeRect,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Parses a Brother LBX XML document (with optional ZIP assets) into a validated platform document.
pub(crate) fn import_xml(xml: &str, assets: Option<&ZipContents>) -> Result<Value> {
    let tree = parse_xml_tree(xml)?;
    validate_namespaces(&tree, &tree)?;
    ensure!(
        tree.name == "pt:document"
            && tree.attr("xmlns:pt") == Some("http://schemas.brother.info/ptouch/2007/lbx/main"),
        "不支持的 LBX 文件格式"
    );

    let mut warnings = BTreeSet::new();
    let mut sheets = Vec::new();
    tree.collect("style:sheet", &mut sheets);
    if sheets.len() > 1 {
        warnings.insert("文件含多张，仅导入首张".into());
    }
    let sheet = sheets.first().copied().context("LBX 缺少标签内容")?;
    let paper = sheet
        .child("style:paper")
        .or_else(|| tree.find("style:paper"))
        .context("LBX 缺少纸张尺寸")?;
    let background = sheet.child("style:backGround");

    if tree.find("database:database").is_some() {
        warnings.insert("未导入外部数据库，请重新绑定".into());
    }
    if paper
        .attr("split")
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|n| n > 1)
    {
        warnings.insert("未保留分片拼接设置".into());
    }
    if let Some(pc) = paper.attr("paperColor")
        && !pc.eq_ignore_ascii_case("#FFFFFF")
    {
        let _ = normalize_mono_color(pc, &mut warnings);
        warnings.insert("彩色内容将按黑白打印".into());
    }
    if let Some(pi) = paper.attr("paperInk")
        && !pi.eq_ignore_ascii_case("#000000")
    {
        let _ = normalize_mono_color(pi, &mut warnings);
        warnings.insert("彩色内容将按黑白打印".into());
    }

    let landscape = paper.attr("orientation") == Some("landscape");
    let raw_w = pt_mm(paper.attr("width").context("LBX 缺少纸张宽度")?)?;
    let raw_h = pt_mm(paper.attr("height").context("LBX 缺少纸张高度")?)?;
    let ml_raw = paper
        .attr("marginLeft")
        .map(pt_mm)
        .transpose()?
        .unwrap_or(0.0)
        .max(0.0);
    let mr_raw = paper
        .attr("marginRight")
        .map(pt_mm)
        .transpose()?
        .unwrap_or(0.0)
        .max(0.0);
    let mt_raw = paper
        .attr("marginTop")
        .map(pt_mm)
        .transpose()?
        .unwrap_or(0.0)
        .max(0.0);
    let mb_raw = paper
        .attr("marginBottom")
        .map(pt_mm)
        .transpose()?
        .unwrap_or(0.0)
        .max(0.0);

    let (mut w, mut h, mut m_top, mut m_right, mut m_bottom, mut m_left) = if landscape {
        (raw_h, raw_w, ml_raw, mb_raw, mr_raw, mt_raw)
    } else {
        (raw_w, raw_h, mt_raw, mr_raw, mb_raw, ml_raw)
    };

    let auto_length = paper.attr("autoLength") == Some("true");
    if auto_length {
        warnings.insert("原文件为自动长度，请核对尺寸".into());
        // For continuous rolls (`autoLength="true"`), `paper.height` stores printer max length
        // while `style:backGround` holds the actual active printable region.
        if let Some(bg) = background {
            let bg_x = bg.attr("x").map(pt_mm).transpose()?.unwrap_or(0.0);
            let bg_y = bg.attr("y").map(pt_mm).transpose()?.unwrap_or(0.0);
            let bg_w = bg.attr("width").map(pt_mm).transpose()?.unwrap_or(0.0);
            let bg_h = bg.attr("height").map(pt_mm).transpose()?.unwrap_or(0.0);
            if landscape && bg_w > 0.5 {
                w = (bg_x + bg_w + m_right).max(1.0);
            } else if !landscape && bg_h > 0.5 {
                h = (bg_y + bg_h + m_bottom).max(1.0);
            }
        }
    }

    let mut ctx = LbxContext {
        assets,
        objects: Vec::new(),
        table_groups: Vec::new(),
        sequence: None,
        warnings,
    };

    // Emit sheet background image or non-empty fill pattern as the bottommost canvas object.
    if let Some(bg) = background {
        import_background(bg, &mut ctx)?;
    }

    if let Some(obj_list) = sheet.child("pt:objects") {
        import_object_list(obj_list, None, 0, &mut ctx)?;
    }

    // If autoLength is active, ensure canvas covers all imported objects' positive extents.
    if auto_length && !ctx.objects.is_empty() {
        let max_r = ctx
            .objects
            .iter()
            .filter_map(|o| Some(o["x_mm"].as_f64()? + o["width_mm"].as_f64()?))
            .fold(0.0_f64, f64::max);
        let max_b = ctx
            .objects
            .iter()
            .filter_map(|o| Some(o["y_mm"].as_f64()? + o["height_mm"].as_f64()?))
            .fold(0.0_f64, f64::max);
        if landscape && max_r + m_right > w {
            w = max_r + m_right;
        } else if !landscape && max_b + m_bottom > h {
            h = max_b + m_bottom;
        }
    }

    ensure!(
        w >= 1.0 && h >= 1.0 && (auto_length || (w <= 1000.01 && h <= 1000.01)),
        "LBX 尺寸超出支持范围"
    );
    if w > 1000.0 || h > 1000.0 {
        ctx.warnings.insert("标签超出 1000 mm 上限，已截断".into());
    }
    w = round_mm(w.clamp(1.0, 1000.0));
    h = round_mm(h.clamp(1.0, 1000.0));

    // Clamp margins strictly inside canvas bounds (`left+right < w`, `top+bottom < h`).
    let mut margin_adjusted = false;
    if m_left + m_right >= w {
        let cap = (w * 0.45).max(0.0);
        m_left = m_left.min(cap);
        m_right = m_right.min(cap);
        margin_adjusted = true;
    }
    if m_top + m_bottom >= h {
        let cap = (h * 0.45).max(0.0);
        m_top = m_top.min(cap);
        m_bottom = m_bottom.min(cap);
        margin_adjusted = true;
    }
    m_top = round_mm(m_top.clamp(0.0, 500.0));
    m_right = round_mm(m_right.clamp(0.0, 500.0));
    m_bottom = round_mm(m_bottom.clamp(0.0, 500.0));
    m_left = round_mm(m_left.clamp(0.0, 500.0));
    if m_left + m_right >= w {
        m_left = 0.0;
        m_right = 0.0;
        margin_adjusted = true;
    }
    if m_top + m_bottom >= h {
        m_top = 0.0;
        m_bottom = 0.0;
        margin_adjusted = true;
    }
    if margin_adjusted {
        ctx.warnings.insert("标签边距已按画布调整".into());
    }
    let margin_uniform = (m_top - m_right).abs() < 0.05
        && (m_top - m_bottom).abs() < 0.05
        && (m_top - m_left).abs() < 0.05;

    let mut document = json!({
        "schema_version": 1,
        "width_mm": w,
        "height_mm": h,
        "dpi": 360,
        "type_id": "general",
        "orientation": if landscape { "landscape" } else { "portrait" },
        "length_mode": if auto_length { "auto" } else { "fixed" },
        "margin_uniform": margin_uniform,
        "margins_mm": {
            "top": m_top,
            "right": m_right,
            "bottom": m_bottom,
            "left": m_left
        },
        "objects": ctx.objects,
        "image_settings": {},
        "table_groups": ctx.table_groups
    });
    if let Some(seq) = ctx.sequence {
        document["sequence"] = seq;
    }
    if let Some(shape) = infer_paper_label_shape(paper, raw_w, raw_h, auto_length) {
        document["label_shape"] = serde_json::to_value(shape)?;
    }

    crate::editor_store::validate_resource(crate::editor_store::ResourceKind::Template, &document)?;
    Ok(json!({
        "format": "brother_lbx_subset",
        "editable": true,
        "supported": true,
        "document": document,
        "warnings": ctx.warnings
    }))
}

fn import_background(bg: &XmlNode, ctx: &mut LbxContext<'_>) -> Result<()> {
    let bx = bg.attr("x").map(pt_mm).transpose()?.unwrap_or(0.0);
    let by = bg.attr("y").map(pt_mm).transpose()?.unwrap_or(0.0);
    let bw = bg.attr("width").map(pt_mm).transpose()?.unwrap_or(0.0);
    let bh = bg.attr("height").map(pt_mm).transpose()?.unwrap_or(0.0);
    if bw < 0.5 || bh < 0.5 {
        return Ok(());
    }
    if bg.attr("userPattern") == Some("IMAGE") {
        if let Some(detail) = bg.child("style:userPatternDetail")
            && let Some(fname) = detail.attr("fileName").filter(|s| !s.is_empty())
            && let Some(raw) = ctx.assets.and_then(|z| z.get(fname))
        {
            let encoded = encode_embedded_image(raw, None, &mut ctx.warnings)?;
            return ctx.push_object(json!({
                "id": uuid::Uuid::new_v4().to_string(),
                "type": "image",
                "name": "背景图",
                "x_mm": round_mm(bx.clamp(-2000.0, 2000.0)),
                "y_mm": round_mm(by.clamp(-2000.0, 2000.0)),
                "width_mm": round_mm(bw.clamp(0.1, 2000.0)),
                "height_mm": round_mm(bh.clamp(0.1, 2000.0)),
                "rotation": 0.0,
                "locked": false,
                "hidden": false,
                "source": encoded.data_url,
                "fit": "stretch",
                "mirror_x": false,
                "mirror_y": false,
                "crop": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0}
            }));
        }
        ctx.warnings.insert("部分图片缺失，未能导入".into());
        return Ok(());
    }

    let bstyle = bg.attr("brushStyle").unwrap_or("NULL");
    let bid = bg.attr("brushId").unwrap_or("0");
    if (bstyle == "PATTERN" && bid != "0") || bstyle == "SOLID" {
        let color = bg
            .attr("color")
            .map(|c| normalize_mono_color(c, &mut ctx.warnings))
            .unwrap_or("#000000");
        let fill_pattern = match bid {
            "2" => "dots_light",
            "3" => "dots_dense",
            _ => "solid",
        };
        ctx.warnings.insert("背景填充图案已转为底层矩形".into());
        ctx.push_object(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "type": "rect",
            "name": "背景填充",
            "x_mm": round_mm(bx.clamp(-2000.0, 2000.0)),
            "y_mm": round_mm(by.clamp(-2000.0, 2000.0)),
            "width_mm": round_mm(bw.clamp(0.1, 2000.0)),
            "height_mm": round_mm(bh.clamp(0.1, 2000.0)),
            "rotation": 0.0,
            "locked": false,
            "hidden": false,
            "stroke": "transparent",
            "stroke_mm": 0.25,
            "line_style": "solid",
            "fill": color,
            "fill_pattern": fill_pattern,
            "radius_mm": 0.0
        }))?;
    }
    Ok(())
}

fn import_object_list(
    container: &XmlNode,
    group_id: Option<&str>,
    depth: usize,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    ensure!(depth <= MAX_NESTING_DEPTH, "标签分组嵌套过深");
    for child in &container.children {
        match child.name.as_str() {
            "pt:group" => {
                let nested_gid = group_id
                    .map(str::to_owned)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                if let Some(objs) = child.child("pt:objects") {
                    import_object_list(objs, Some(&nested_gid), depth + 1, ctx)?;
                }
            }
            "text:text" => import_text(child, group_id, ctx)?,
            "text:datetime" => import_datetime(child, group_id, ctx)?,
            "text:arrangetext" => import_arrangetext(child, group_id, ctx)?,
            "barcode:barcode" => import_barcode(child, group_id, ctx)?,
            "image:image" => import_image(child, group_id, ctx)?,
            "draw:rect" => import_rect(child, group_id, ctx)?,
            "draw:poly" => import_poly(child, group_id, ctx)?,
            "draw:frame" => import_frame(child, group_id, ctx)?,
            "draw:symbol" => import_symbol(child, group_id, ctx)?,
            "table:table" => import_table_or_cable(child, false, group_id, ctx)?,
            "cable:cable" => import_table_or_cable(child, true, group_id, ctx)?,
            "image:clipart" => {
                ctx.warnings.insert("内置剪贴画未能导入".into());
            }
            "image:picture" => {
                ctx.warnings.insert("内置插图未能导入".into());
            }
            "pt:calendar" => {
                ctx.warnings.insert("日历对象未能导入".into());
            }
            "pt:oleObject" => {
                ctx.warnings.insert("嵌入外部对象未能导入".into());
            }
            "draw:sine" => {
                ctx.warnings.insert("波浪线对象未能导入".into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_namespaces(node: &XmlNode, root: &XmlNode) -> Result<()> {
    let expected = |prefix: &str| match prefix {
        "pt" => Some("http://schemas.brother.info/ptouch/2007/lbx/main"),
        "style" => Some("http://schemas.brother.info/ptouch/2007/lbx/style"),
        "text" => Some("http://schemas.brother.info/ptouch/2007/lbx/text"),
        "draw" => Some("http://schemas.brother.info/ptouch/2007/lbx/draw"),
        "image" => Some("http://schemas.brother.info/ptouch/2007/lbx/image"),
        "barcode" => Some("http://schemas.brother.info/ptouch/2007/lbx/barcode"),
        "database" => Some("http://schemas.brother.info/ptouch/2007/lbx/database"),
        "table" => Some("http://schemas.brother.info/ptouch/2007/lbx/table"),
        "cable" => Some("http://schemas.brother.info/ptouch/2007/lbx/cable"),
        _ => None,
    };
    if let Some((prefix, _)) = node.name.split_once(':')
        && let Some(uri) = expected(prefix)
    {
        ensure!(
            root.attr(&format!("xmlns:{prefix}")) == Some(uri),
            "LBX 文件格式不受支持"
        );
    }
    for (key, value) in &node.attrs {
        if let Some(prefix) = key.strip_prefix("xmlns:")
            && let Some(uri) = expected(prefix)
        {
            ensure!(value == uri, "LBX 文件格式不受支持");
        }
    }
    for child in &node.children {
        validate_namespaces(child, root)?;
    }
    Ok(())
}

fn feed_mid_fold() -> FoldLine {
    FoldLine {
        position_axis: ShapeAxis::Feed,
        position_mm: None,
        position_ratio: Some(0.5),
        style: Some(FoldLineStyle::Fold),
        invert_back_panel: Some(true),
    }
}

fn cross_mid_fold() -> FoldLine {
    FoldLine {
        position_axis: ShapeAxis::Cross,
        position_mm: None,
        position_ratio: Some(0.5),
        style: Some(FoldLineStyle::Fold),
        invert_back_panel: Some(true),
    }
}

/// Maps `style:paper` format codes and printer family metadata into a canonical [`LabelShape`].
/// Format IDs are shared across printer families (e.g. `415..=424`, `427..=433`, `447`, `457..=458`),
/// so disambiguation combines `printerName` family hints with physical paper dimensions.
fn infer_paper_label_shape(
    paper: &XmlNode,
    raw_w_mm: f64,
    raw_h_mm: f64,
    auto_length: bool,
) -> Option<LabelShape> {
    let fmt: u32 = paper.attr("format")?.trim().parse().ok()?;
    let prn = paper.attr("printerName").unwrap_or("").to_ascii_lowercase();
    let is_pt = prn.contains("pt-") || prn.contains("gl-") || prn.contains("rl-");
    let is_ql = prn.contains("ql-");
    let is_td_rj = prn.contains("td-") || prn.contains("rj-") || prn.contains("pj-");
    let is_tp = prn.contains("tp-");
    let is_sc = prn.contains("sc-");
    let is_vc = prn.contains("vc-");

    match fmt {
        // 58 mm CD/DVD round label with 22 mm unprintable center hole.
        273 if !is_td_rj
            && (50.0..=66.0).contains(&raw_w_mm)
            && (50.0..=66.0).contains(&raw_h_mm) =>
        {
            Some(LabelShape::round_with_center_hole(22.0))
        }
        // 12 mm / 24 mm solid round die-cut labels.
        362 if !is_td_rj
            && (10.0..=15.0).contains(&raw_w_mm)
            && (10.0..=15.0).contains(&raw_h_mm) =>
        {
            Some(LabelShape::round())
        }
        363 if !is_td_rj
            && (20.0..=28.0).contains(&raw_w_mm)
            && (20.0..=28.0).contains(&raw_h_mm) =>
        {
            Some(LabelShape::round())
        }
        // Specialized die-cut label formats (price tag, wristband, eyeglass, self-expiring).
        460 if !is_td_rj && !is_tp => Some(LabelShape {
            folds: vec![feed_mid_fold()],
            ..LabelShape::new(LabelShapeKind::PriceTag)
        }),
        461 if !is_td_rj && !is_tp => Some(LabelShape {
            tails: Some(LabelTails {
                leading_mm: Some(80.01),
                trailing_mm: Some(35.98),
                leading_width_mm: None,
                trailing_width_mm: None,
            }),
            ..LabelShape::new(LabelShapeKind::Wristband)
        }),
        462 | 463 if !is_td_rj && !is_tp => Some(LabelShape {
            folds: vec![feed_mid_fold()],
            ..LabelShape::new(LabelShapeKind::Glasses)
        }),
        464 if !is_td_rj && !is_tp => Some(LabelShape::new(LabelShapeKind::SelfExpiring)),
        // Colliding range: heat-shrink tubes on tape printers vs RD rolls/die-cut on TD/RJ.
        415..=424 => {
            if is_pt || (!is_td_rj && !is_ql && !is_tp && !is_sc && raw_w_mm <= 36.5) {
                Some(LabelShape::new(LabelShapeKind::Tube))
            } else if fmt == 415 || auto_length {
                Some(LabelShape::new(LabelShapeKind::Continuous))
            } else {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            }
        }
        // Colliding range: PVC tubes on tape printers vs RD die-cut labels on TD/RJ.
        427..=433 => {
            if is_pt || (!is_td_rj && !is_ql && !is_tp && !is_sc && raw_w_mm <= 15.0) {
                Some(LabelShape::new(LabelShapeKind::Tube))
            } else if auto_length {
                Some(LabelShape::new(LabelShapeKind::Continuous))
            } else {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            }
        }
        // Colliding ID 447: 21x45 mm pre-cut flag label on tape printers vs RD rectangular on TD/RJ.
        447 => {
            if is_pt || (!is_td_rj && !is_tp && raw_w_mm <= 25.0 && raw_h_mm <= 55.0) {
                Some(LabelShape {
                    folds: vec![cross_mid_fold()],
                    tails: Some(LabelTails {
                        leading_mm: None,
                        trailing_mm: Some(40.0),
                        leading_width_mm: None,
                        trailing_width_mm: Some(7.0),
                    }),
                    ..LabelShape::new(LabelShapeKind::Flag)
                })
            } else if auto_length {
                Some(LabelShape::new(LabelShapeKind::Continuous))
            } else {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            }
        }
        // Colliding IDs 457/458: 24/36 mm self-laminating tape vs ribbon rolls on ribbon printers.
        457 | 458 => {
            if is_pt || (!is_tp && !is_td_rj && !is_sc && raw_w_mm <= 38.0) {
                let cross_start_mm = if fmt == 458 || raw_w_mm >= 30.0 {
                    15.0
                } else {
                    10.0
                };
                Some(LabelShape {
                    laminate_zone: Some(LaminateZone {
                        region: ShapeRect {
                            cross_start_mm: Some(cross_start_mm),
                            ..ShapeRect::default()
                        },
                        outside_printable: false,
                    }),
                    ..LabelShape::new(LabelShapeKind::SelfLaminating)
                })
            } else if is_tp || auto_length {
                Some(LabelShape::new(LabelShapeKind::Continuous))
            } else {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            }
        }
        459 if is_tp => Some(LabelShape::new(LabelShapeKind::Continuous)),
        // Standard continuous tapes / rolls.
        257..=263 => {
            if is_pt || is_ql || is_vc || is_tp || auto_length {
                Some(LabelShape::new(LabelShapeKind::Continuous))
            } else {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            }
        }
        264 => {
            if is_sc {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            } else if is_ql || is_vc || is_pt || auto_length {
                Some(LabelShape::new(LabelShapeKind::Continuous))
            } else {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            }
        }
        265..=266 | 426 | 438..=442 | 453..=456 | 465..=466 | 480..=481 | 513..=514 => {
            Some(LabelShape::new(LabelShapeKind::Continuous))
        }
        // Standard rectangular die-cut / stamp formats.
        120..=122 | 269..=272 | 274..=275 | 283 | 358 | 365..=389 | 467..=468 | 472 => {
            Some(LabelShape::new(LabelShapeKind::Rectangular))
        }
        _ => None,
    }
}
