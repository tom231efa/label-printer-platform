//! Brother LBX image, shape, frame, symbol, table, and cable object converters.
use super::brother_lbx_barcode::import_barcode;
use super::brother_lbx_objects::{
    LbxContext, base_object, import_text, opt_pt_mm, parse_bool_flag, parse_fill, parse_stroke,
    pt_mm,
};
use super::guard::{
    XmlNode, encode_embedded_image, normalize_angle, parse_hex_rgb, rasterize_polygon_to_png,
    round_mm,
};
use anyhow::{Context, Result};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn import_image(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let Some(istyle) = n.object_field("image:imageStyle") else {
        ctx.warnings.insert("部分图片缺失，未能导入".into());
        return Ok(());
    };
    let inline_bytes: Option<Vec<u8>> = n.object_field("image:fileData").and_then(|fd| {
        let trimmed: String = fd.text.chars().filter(|c| !c.is_whitespace()).collect();
        if trimmed.is_empty() {
            None
        } else {
            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, trimmed).ok()
        }
    });
    let file_bytes: Option<&[u8]> = istyle
        .attr("fileName")
        .filter(|s| !s.is_empty())
        .and_then(|name| ctx.assets.and_then(|z| z.get(name)));

    let raw = match (file_bytes, inline_bytes.as_deref()) {
        (Some(b), _) => b,
        (None, Some(b)) => b,
        (None, None) => {
            ctx.warnings.insert("部分图片缺失，未能导入".into());
            return Ok(());
        }
    };

    let (mut obj, style) = base_object(n, "image", group_id, ctx)?;
    let transparent_rgb = istyle.child("image:transparent").and_then(|t| {
        if parse_bool_flag(t.attr("flag")) {
            t.attr("color").and_then(parse_hex_rgb)
        } else {
            None
        }
    });
    let encoded = encode_embedded_image(raw, transparent_rgb, &mut ctx.warnings)?;

    let flip = style.attr("flip").unwrap_or("NONE");
    let mirror_x = matches!(flip, "HORIZONTAL" | "HORIZONTAL_VERTICAL");
    let mirror_y = matches!(flip, "VERTICAL" | "HORIZONTAL_VERTICAL");

    let mut crop = json!({"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0});
    if let Some(trim) = istyle.child("image:trimming")
        && parse_bool_flag(trim.attr("flag"))
    {
        if trim.attr("shape") == Some("ELLIPSE") {
            ctx.warnings.insert("图片椭圆裁剪未保留".into());
        }
        if let (Some(org), Ok(Some(tx)), Ok(Some(ty)), Ok(Some(tw)), Ok(Some(th))) = (
            istyle.child("image:orgPos"),
            opt_pt_mm(trim, "trimOrgX"),
            opt_pt_mm(trim, "trimOrgY"),
            opt_pt_mm(trim, "trimOrgWidth"),
            opt_pt_mm(trim, "trimOrgHeight"),
        ) && let (Ok(Some(ow)), Ok(Some(oh))) =
            (opt_pt_mm(org, "width"), opt_pt_mm(org, "height"))
            && ow > 0.0
            && oh > 0.0
            && tw > 0.0
            && th > 0.0
        {
            let nx = (tx / ow).clamp(0.0, 0.99);
            let ny = (ty / oh).clamp(0.0, 0.99);
            let nw = (tw / ow).clamp(0.01, 1.0 - nx);
            let nh = (th / oh).clamp(0.01, 1.0 - ny);
            if nx > 0.001 || ny > 0.001 || nw < 0.999 || nh < 0.999 {
                crop = json!({
                    "x": round_mm(nx),
                    "y": round_mm(ny),
                    "width": round_mm(nw),
                    "height": round_mm(nh)
                });
            }
        }
    }

    if let Some(eff) = istyle.child("image:effect") {
        let non_default = eff.attr("effect").is_some_and(|e| e != "NONE")
            || eff.attr("brightness").is_some_and(|b| b != "50")
            || eff.attr("contrast").is_some_and(|c| c != "50");
        if non_default {
            ctx.warnings.insert("部分图片滤镜效果未保留".into());
        }
    }

    obj["source"] = json!(encoded.data_url);
    obj["fit"] = json!("stretch");
    obj["mirror_x"] = json!(mirror_x);
    obj["mirror_y"] = json!(mirror_y);
    obj["crop"] = crop;
    let _ = (encoded.width, encoded.height);
    ctx.push_object(obj)
}

pub(crate) fn import_rect(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let rstyle = n.object_field("draw:rectStyle");
    let shape = rstyle.and_then(|r| r.attr("shape")).unwrap_or("RECTANGLE");
    let kind = if shape == "ELLIPSE" {
        "ellipse"
    } else {
        "rect"
    };
    let (mut obj, style) = base_object(n, kind, group_id, ctx)?;
    let (stroke, stroke_mm, line_style, _) = parse_stroke(style, &mut ctx.warnings)?;
    let (fill, fill_pattern, pat_color) = parse_fill(style, &mut ctx.warnings);

    obj["stroke"] = json!(stroke);
    obj["stroke_mm"] = json!(stroke_mm);
    obj["line_style"] = json!(line_style);
    obj["fill"] = json!(fill);
    obj["fill_pattern"] = json!(fill_pattern);
    if !matches!(fill_pattern, "none" | "solid") {
        obj["pattern_color"] = json!(pat_color);
        obj["pattern_bg"] = json!("#ffffff");
    }
    if kind == "rect" {
        if shape == "ROUNDRECTANGLE" {
            let rx = rstyle
                .and_then(|r| opt_pt_mm(r, "roundnessX").ok().flatten())
                .unwrap_or(1.5)
                .clamp(0.0, 200.0);
            let ry = rstyle
                .and_then(|r| opt_pt_mm(r, "roundnessY").ok().flatten())
                .unwrap_or(rx)
                .clamp(0.0, 200.0);
            obj["radius_mm"] = json!(round_mm(rx));
            obj["radius_y_mm"] = json!(round_mm(ry));
        } else {
            obj["radius_mm"] = json!(0.0);
        }
    }
    ctx.push_object(obj)
}

fn parse_poly_points(raw: &str) -> Result<Vec<(f64, f64)>> {
    let mut pts = Vec::new();
    for tok in raw.split_whitespace() {
        let Some((xs, ys)) = tok.split_once(',') else {
            continue;
        };
        pts.push((pt_mm(xs)?, pt_mm(ys)?));
    }
    Ok(pts)
}

fn map_arrow_cap(raw: Option<&str>) -> &'static str {
    match raw.unwrap_or("SQUARE") {
        "ARROW1" | "ARROW2" => "arrow_filled",
        "ARROW3" => "arrow_open",
        _ => "none",
    }
}

pub(crate) fn import_poly(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let pstyle = n.object_field("draw:polyStyle");
    let shape = pstyle.and_then(|p| p.attr("shape")).unwrap_or("LINE");
    let pts = pstyle
        .and_then(|p| p.child("draw:polyLinePoints"))
        .and_then(|p| p.attr("points"))
        .map(parse_poly_points)
        .transpose()?
        .unwrap_or_default();

    if shape == "LINE" {
        let (mut obj, style) = base_object(n, "line", group_id, ctx)?;
        let (stroke, stroke_mm, line_style, has_stroke) = parse_stroke(style, &mut ctx.warnings)?;
        let final_stroke = if has_stroke { stroke } else { "#000000".into() };
        if pts.len() >= 2 {
            let (x1, y1) = pts[0];
            let (x2, y2) = *pts.last().expect("pts.len >= 2");
            let dx = x2 - x1;
            let dy = y2 - y1;
            let len = dx.hypot(dy).clamp(0.2, 2000.0);
            let h = stroke_mm.max(0.6);
            let cx = (x1 + x2) * 0.5;
            let cy = (y1 + y2) * 0.5;
            let angle = normalize_angle(dy.atan2(dx).to_degrees());
            obj["x_mm"] = json!(round_mm((cx - len * 0.5).clamp(-2000.0, 2000.0)));
            obj["y_mm"] = json!(round_mm((cy - h * 0.5).clamp(-2000.0, 2000.0)));
            obj["width_mm"] = json!(round_mm(len));
            obj["height_mm"] = json!(round_mm(h));
            obj["rotation"] = json!(round_mm(angle));
        }
        obj["stroke"] = json!(final_stroke);
        obj["fill"] = json!("none");
        obj["fill_pattern"] = json!("none");
        obj["stroke_mm"] = json!(stroke_mm);
        obj["line_style"] = json!(line_style);
        obj["line_start_cap"] = json!(map_arrow_cap(pstyle.and_then(|p| p.attr("arrowBegin"))));
        obj["line_end_cap"] = json!(map_arrow_cap(pstyle.and_then(|p| p.attr("arrowEnd"))));
        obj["cap_angle"] = json!(30.0);
        obj["cap_length_mm"] = json!(2.0);
        return ctx.push_object(obj);
    }

    if pts.len() >= 2 {
        let (mut obj, style) = base_object(n, "image", group_id, ctx)?;
        let (stroke, stroke_mm, _, has_stroke) = parse_stroke(style, &mut ctx.warnings)?;
        let (fill, fill_pat, _) = parse_fill(style, &mut ctx.warnings);
        let fill_opt = if fill_pat != "none" {
            Some(fill == "#ffffff")
        } else {
            None
        };
        let closed = shape == "POLYGON" && pts.len() >= 3;
        let (bx, by, bw, bh, url) = rasterize_polygon_to_png(
            &pts,
            closed,
            stroke_mm,
            has_stroke,
            stroke == "#ffffff",
            fill_opt,
        )?;
        obj["x_mm"] = json!(round_mm(bx.clamp(-2000.0, 2000.0)));
        obj["y_mm"] = json!(round_mm(by.clamp(-2000.0, 2000.0)));
        obj["width_mm"] = json!(round_mm(bw.clamp(0.2, 2000.0)));
        obj["height_mm"] = json!(round_mm(bh.clamp(0.2, 2000.0)));
        obj["rotation"] = json!(0.0);
        obj["source"] = json!(url);
        obj["fit"] = json!("stretch");
        obj["mirror_x"] = json!(false);
        obj["mirror_y"] = json!(false);
        obj["crop"] = json!({"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0});
        ctx.warnings.insert("自定义多边形已转为图片".into());
        return ctx.push_object(obj);
    }
    ctx.warnings.insert("已跳过不支持的多边形".into());
    Ok(())
}

pub(crate) fn import_frame(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let (mut obj, style) = base_object(n, "rect", group_id, ctx)?;
    let (stroke, stroke_mm, line_style, has_stroke) = parse_stroke(style, &mut ctx.warnings)?;
    let (fill, fill_pattern, _) = parse_fill(style, &mut ctx.warnings);
    obj["stroke"] = json!(if has_stroke { stroke } else { "#000000".into() });
    obj["stroke_mm"] = json!(stroke_mm);
    obj["line_style"] = json!(line_style);
    obj["fill"] = json!(fill);
    obj["fill_pattern"] = json!(fill_pattern);
    obj["radius_mm"] = json!(0.0);
    ctx.warnings.insert("装饰边框已简化为矩形框".into());
    ctx.push_object(obj)
}

pub(crate) fn import_symbol(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let (mut obj, _) = base_object(n, "text", group_id, ctx)?;
    let sstyle = n.object_field("draw:symbolStyle");
    let code = sstyle
        .and_then(|s| s.attr("code"))
        .and_then(|v| v.parse::<u32>().ok())
        .and_then(char::from_u32)
        .filter(|c| !c.is_control())
        .map(|c| c.to_string())
        .unwrap_or_else(|| "■".into());
    let h = obj["height_mm"].as_f64().unwrap_or(4.0);
    obj["text"] = json!(code);
    obj["font_family"] = json!("Microsoft YaHei");
    obj["font_size_mm"] = json!(round_mm((h * 0.85).clamp(0.5, 200.0)));
    obj["bold"] = json!(false);
    obj["italic"] = json!(false);
    obj["underline"] = json!(false);
    obj["align"] = json!("center");
    obj["valign"] = json!("middle");
    obj["vertical"] = json!(false);
    obj["letter_spacing_mm"] = json!(0);
    obj["line_height"] = json!(1.0);
    obj["color"] = json!("#000000");
    ctx.warnings.insert("专用符号字体未能保留".into());
    ctx.push_object(obj)
}

fn parse_grid_axis(raw: &str) -> Result<Vec<f64>> {
    let mut vals = Vec::new();
    for tok in raw.split_whitespace() {
        vals.push(pt_mm(tok)?);
    }
    Ok(vals)
}

struct CellRectStyle<'a> {
    table_id: &'a str,
    group_id: &'a str,
    stroke: &'a str,
    stroke_mm: f64,
    line_style: &'a str,
}

fn make_cell_rect(
    style: &CellRectStyle<'_>,
    r: usize,
    c: usize,
    bounds: (f64, f64, f64, f64),
) -> serde_json::Value {
    let (x0, y0, w, h) = bounds;
    json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "type": "rect",
        "table_group": style.table_id,
        "table_cell": format!("{r}:{c}"),
        "group_id": style.group_id,
        "x_mm": round_mm(x0.clamp(-2000.0, 2000.0)),
        "y_mm": round_mm(y0.clamp(-2000.0, 2000.0)),
        "width_mm": round_mm(w.clamp(0.1, 2000.0)),
        "height_mm": round_mm(h.clamp(0.1, 2000.0)),
        "rotation": 0.0,
        "locked": false,
        "hidden": false,
        "stroke": style.stroke,
        "stroke_mm": style.stroke_mm,
        "line_style": style.line_style,
        "fill": "none",
        "fill_pattern": "none",
        "radius_mm": 0.0
    })
}

pub(crate) fn import_table_or_cable(
    n: &XmlNode,
    is_cable: bool,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    if is_cable {
        ctx.warnings.insert("线缆自动排版规则未保留".into());
    }
    let style = n.object_field("pt:objectStyle").context("表格缺少样式")?;
    let origin_x = pt_mm(style.attr("x").context("表格缺少位置")?)?;
    let origin_y = pt_mm(style.attr("y").context("表格缺少位置")?)?;
    let total_w = pt_mm(style.attr("width").context("表格缺少宽度")?)?.max(0.5);
    let total_h = pt_mm(style.attr("height").context("表格缺少高度")?)?.max(0.5);
    let (stroke, stroke_mm, line_style, has_stroke) = parse_stroke(style, &mut ctx.warnings)?;
    let border_stroke = if has_stroke {
        stroke.as_str()
    } else {
        "#000000"
    };

    let grid = n
        .object_field("table:gridPosition")
        .or_else(|| n.object_field("cable:gridPosition"));
    let col_xs = grid
        .and_then(|g| g.attr("x"))
        .map(parse_grid_axis)
        .transpose()?
        .unwrap_or_else(|| vec![0.0, total_w]);
    let row_ys = grid
        .and_then(|g| g.attr("y"))
        .map(parse_grid_axis)
        .transpose()?
        .unwrap_or_else(|| vec![0.0, total_h]);

    let cols = col_xs.len().saturating_sub(1);
    let rows = row_ys.len().saturating_sub(1);
    let table_id = uuid::Uuid::new_v4().to_string();
    let effective_group = group_id.unwrap_or(&table_id);

    let cell_nodes: Vec<&XmlNode> = n
        .object_field("table:cells")
        .map(|cc| {
            cc.children
                .iter()
                .filter(|c| c.name == "table:cell")
                .collect()
        })
        .unwrap_or_default();

    let can_table_group = (1..=20).contains(&rows)
        && (1..=20).contains(&cols)
        && rows * cols <= 100
        && ctx.table_groups.len() < 100;

    if !can_table_group {
        ctx.warnings.insert("表格结构已展开为普通对象".into());
        for cell in &cell_nodes {
            for child in &cell.children {
                match child.name.as_str() {
                    "text:text" => import_text(child, Some(effective_group), ctx)?,
                    "barcode:barcode" => import_barcode(child, Some(effective_group), ctx)?,
                    "draw:poly" => import_poly(child, Some(effective_group), ctx)?,
                    _ => {}
                }
            }
        }
        return Ok(());
    }

    let mut cell_map: BTreeMap<(usize, usize), (&XmlNode, usize, usize)> = BTreeMap::new();
    let mut covered = BTreeSet::new();
    for cell in &cell_nodes {
        let cx = cell
            .attr("addressX")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .saturating_sub(1);
        let cy = cell
            .attr("addressY")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .saturating_sub(1);
        let sx = cell
            .attr("spanX")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let sy = cell
            .attr("spanY")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        if cx < cols && cy < rows && cx + sx <= cols && cy + sy <= rows {
            let overlap =
                (cy..(cy + sy)).any(|r| (cx..(cx + sx)).any(|c| covered.contains(&(r, c))));
            if !overlap {
                for r in cy..(cy + sy) {
                    for c in cx..(cx + sx) {
                        covered.insert((r, c));
                    }
                }
                cell_map.insert((cy, cx), (cell, sy, sx));
            }
        }
    }

    let cell_style = CellRectStyle {
        table_id: &table_id,
        group_id: effective_group,
        stroke: border_stroke,
        stroke_mm,
        line_style,
    };
    let mut tg_cells = Vec::new();
    let mut first_font_mm = 3.0_f64;

    for r in 0..rows {
        for c in 0..cols {
            if let Some(&(cell, sy, sx)) = cell_map.get(&(r, c)) {
                let x0 = origin_x + col_xs[c];
                let x1 = origin_x + col_xs[c + sx];
                let y0 = origin_y + row_ys[r];
                let y1 = origin_y + row_ys[r + sy];
                ctx.push_object(make_cell_rect(
                    &cell_style,
                    r,
                    c,
                    (x0, y0, (x1 - x0).max(0.2), (y1 - y0).max(0.2)),
                ))?;

                let mut cell_text = String::new();
                for child in &cell.children {
                    let before = ctx.objects.len();
                    match child.name.as_str() {
                        "text:text" => {
                            import_text(child, Some(effective_group), ctx)?;
                            if let Some(added) = ctx.objects.get_mut(before) {
                                added["table_group"] = json!(table_id);
                                added["table_cell"] = json!(format!("{r}:{c}"));
                                if let Some(t) = added["text"].as_str() {
                                    cell_text = t.to_owned();
                                }
                                if let Some(fs) = added["font_size_mm"].as_f64() {
                                    first_font_mm = fs;
                                }
                            }
                        }
                        "barcode:barcode" => {
                            import_barcode(child, Some(effective_group), ctx)?;
                            if let Some(added) = ctx.objects.get_mut(before) {
                                added["table_group"] = json!(table_id);
                                added["table_cell"] = json!(format!("{r}:{c}"));
                            }
                        }
                        "draw:poly" => import_poly(child, Some(effective_group), ctx)?,
                        _ => {}
                    }
                }
                tg_cells.push(json!({
                    "row": r,
                    "col": c,
                    "rowspan": sy,
                    "colspan": sx,
                    "kind": "text",
                    "text": cell_text
                }));
            } else if !covered.contains(&(r, c)) {
                let x0 = origin_x + col_xs[c];
                let x1 = origin_x + col_xs[c + 1];
                let y0 = origin_y + row_ys[r];
                let y1 = origin_y + row_ys[r + 1];
                ctx.push_object(make_cell_rect(
                    &cell_style,
                    r,
                    c,
                    (x0, y0, (x1 - x0).max(0.2), (y1 - y0).max(0.2)),
                ))?;
                tg_cells.push(json!({
                    "row": r,
                    "col": c,
                    "rowspan": 1,
                    "colspan": 1,
                    "kind": "text",
                    "text": ""
                }));
            }
        }
    }

    let mut table_entry = json!({
        "id": table_id,
        "rows": rows,
        "columns": cols,
        "x_mm": round_mm(origin_x),
        "y_mm": round_mm(origin_y),
        "width_mm": round_mm(total_w),
        "height_mm": round_mm(total_h),
        "line_width_mm": stroke_mm,
        "line_style": if line_style == "double" { "solid" } else { line_style },
        "font_size_mm": round_mm(first_font_mm.clamp(0.5, 200.0)),
        "padding_mm": 0.5,
        "cells": tg_cells
    });
    if !has_stroke {
        table_entry["borders"] = json!({
            "outer": { "style": "none", "width_mm": stroke_mm },
            "inner_h": { "style": "none", "width_mm": stroke_mm },
            "inner_v": { "style": "none", "width_mm": stroke_mm }
        });
    }
    ctx.table_groups.push(table_entry);
    Ok(())
}
