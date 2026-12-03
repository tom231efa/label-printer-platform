//! Strict validation for `LabelShape`, manual `cut_lines`, and `guide_regions[].no_print`
//! shared across v1 (mono) documents, v3 (unified) documents, and PDF export.

use crate::print_profiles::{
    CenterHole, FoldLine, FoldLineStyle, FolderTabSpec, KeepoutEnforcement, KeepoutZone,
    KeepoutZoneKind, LabelShape, LabelShapeKind, LabelTails, LaminateZone, ManualCutLineShape,
    ManualCutLinesSpec, MultiColumnLayout, ShapeAxis, ShapeCircle, ShapeEdge, ShapeRect,
};
use anyhow::{Context, Result, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const MAX_FOLD_LINES: usize = 32;
pub const MAX_KEEPOUT_ZONES: usize = 64;
pub const MAX_MANUAL_CUT_SHAPES: usize = 16;
pub const MAX_CUT_LINE_ITEMS: usize = 100;
const MAX_GUIDE_REGIONS: usize = 100;
const MAX_DIM_MM: f64 = 1_000.0;
const MAX_OUTSIDE_COORD_MM: f64 = 2_000.0;
const MAX_CANVAS_COORD_MM: f64 = 10_000.0;

type JsonMap = Map<String, Value>;

fn fin_f64(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

fn check_range(v: f64, lo: f64, hi: f64, msg: &str) -> Result<()> {
    ensure!(v.is_finite() && (lo..=hi).contains(&v), "{msg}");
    Ok(())
}

fn check_gt(v: f64, lo: f64, hi: f64, msg: &str) -> Result<()> {
    ensure!(v.is_finite() && v > lo && v <= hi, "{msg}");
    Ok(())
}

fn opt_f64(m: &JsonMap, k: &str, msg: &str) -> Result<Option<f64>> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(fin_f64(v).context(msg.to_owned())?)),
    }
}

fn opt_bool_strict(m: &JsonMap, k: &str, msg: &str) -> Result<Option<bool>> {
    match m.get(k) {
        None => Ok(None),
        Some(v) => Ok(Some(v.as_bool().context(msg.to_owned())?)),
    }
}

fn opt_bool_nullable(m: &JsonMap, k: &str, msg: &str) -> Result<Option<bool>> {
    match m.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(v.as_bool().context(msg.to_owned())?)),
    }
}

fn parse_enum<T: DeserializeOwned>(v: &Value, msg: &str) -> Result<T> {
    ensure!(v.is_string(), "{msg}");
    serde_json::from_value(v.clone()).map_err(|_| anyhow::anyhow!("{msg}"))
}

fn parse_shape_rect(val: &Value, msg: &str) -> Result<ShapeRect> {
    let m = val.as_object().context(msg.to_owned())?;
    Ok(ShapeRect {
        feed_start_mm: opt_f64(m, "feed_start_mm", msg)?,
        feed_end_mm: opt_f64(m, "feed_end_mm", msg)?,
        cross_start_mm: opt_f64(m, "cross_start_mm", msg)?,
        cross_end_mm: opt_f64(m, "cross_end_mm", msg)?,
    })
}

fn validate_shape_rect(r: &ShapeRect, allow_negative: bool, msg: &str) -> Result<()> {
    let (lo, hi) = if allow_negative {
        (-MAX_DIM_MM, MAX_OUTSIDE_COORD_MM)
    } else {
        (0.0, MAX_DIM_MM)
    };
    for v in [
        r.feed_start_mm,
        r.feed_end_mm,
        r.cross_start_mm,
        r.cross_end_mm,
    ]
    .into_iter()
    .flatten()
    {
        check_range(v, lo, hi, msg)?;
    }
    if let (Some(s), Some(e)) = (r.feed_start_mm, r.feed_end_mm) {
        ensure!(e > s, "{msg}");
    }
    if let (Some(s), Some(e)) = (r.cross_start_mm, r.cross_end_mm) {
        ensure!(e > s, "{msg}");
    }
    Ok(())
}

/// Validates every geometric and contract invariant on a parsed [`LabelShape`].
pub fn validate_label_shape(shape: &LabelShape) -> Result<()> {
    if let Some(r) = shape.corner_radius_mm {
        check_range(r, 0.0, MAX_DIM_MM, "标签圆角超出范围")?;
    }
    if let Some(h) = &shape.center_hole {
        check_gt(h.diameter_mm, 0.0, MAX_DIM_MM, "中心孔直径无效")?;
        if let Some(v) = h.feed_offset_mm {
            check_range(v, -MAX_DIM_MM, MAX_DIM_MM, "中心孔偏移无效")?;
        }
        if let Some(v) = h.cross_offset_mm {
            check_range(v, -MAX_DIM_MM, MAX_DIM_MM, "中心孔偏移无效")?;
        }
    }
    if let Some(t) = &shape.tails {
        for v in [t.leading_mm, t.trailing_mm].into_iter().flatten() {
            check_range(v, 0.0, MAX_DIM_MM, "尾翼长度无效")?;
        }
        for v in [t.leading_width_mm, t.trailing_width_mm]
            .into_iter()
            .flatten()
        {
            check_gt(v, 0.0, MAX_DIM_MM, "尾翼宽度无效")?;
        }
    }
    ensure!(shape.folds.len() <= MAX_FOLD_LINES, "折线数量超出上限");
    for f in &shape.folds {
        ensure!(
            f.position_mm.is_some() || f.position_ratio.is_some(),
            "折线缺少位置"
        );
        if let Some(mm) = f.position_mm {
            check_range(mm, 0.0, MAX_DIM_MM, "折线位置超出范围")?;
        }
        if let Some(ratio) = f.position_ratio {
            check_range(ratio, 0.0, 1.0, "折线比例须在 0–1 之间")?;
        }
    }
    ensure!(
        shape.keepout_zones.len() <= MAX_KEEPOUT_ZONES,
        "禁印区数量超出上限"
    );
    for z in &shape.keepout_zones {
        ensure!(
            z.rect.is_some() ^ z.circle.is_some(),
            "禁印区须指定矩形或圆形"
        );
        if let Some(rect) = &z.rect {
            validate_shape_rect(rect, false, "禁印区矩形范围无效")?;
        }
        if let Some(c) = &z.circle {
            check_gt(c.diameter_mm, 0.0, MAX_DIM_MM, "禁印区圆径无效")?;
            if let Some(v) = c.feed_mm {
                check_range(v, 0.0, MAX_DIM_MM, "禁印区圆心坐标无效")?;
            }
            if let Some(v) = c.cross_mm {
                check_range(v, 0.0, MAX_DIM_MM, "禁印区圆心坐标无效")?;
            }
        }
        if let Some(r) = z.corner_radius_mm {
            check_range(r, 0.0, MAX_DIM_MM, "禁印区圆角超出范围")?;
        }
    }
    if let Some(lam) = &shape.laminate_zone {
        validate_shape_rect(&lam.region, lam.outside_printable, "覆膜区范围无效")?;
    }
    if let Some(tab) = &shape.tab {
        for v in [tab.span_mm, tab.depth_mm].into_iter().flatten() {
            check_gt(v, 0.0, MAX_DIM_MM, "索引耳尺寸无效")?;
        }
        for v in [tab.offset_mm, tab.corner_radius_mm].into_iter().flatten() {
            check_range(v, 0.0, MAX_DIM_MM, "索引耳参数无效")?;
        }
    }
    if let Some(mc) = &shape.manual_cut_lines {
        ensure!(
            mc.shapes.len() <= MAX_MANUAL_CUT_SHAPES,
            "裁切形状数量超出上限"
        );
        if let Some(inset) = mc.min_edge_inset_mm {
            check_range(inset, 0.0, 500.0, "裁切内边距无效")?;
        }
    }
    if let Some(col) = &shape.multi_column {
        ensure!(col.columns >= 2, "多列排布至少 2 列");
        check_range(col.cross_gap_mm, 0.0, MAX_DIM_MM, "多列间距无效")?;
    }
    Ok(())
}

/// Parses and validates a raw JSON `label_shape` payload against the cross-layer contract.
pub fn validate_label_shape_value(val: &Value) -> Result<LabelShape> {
    let m = val.as_object().context("标签外形格式无效")?;
    let kind: LabelShapeKind =
        parse_enum(m.get("kind").context("缺少标签外形")?, "不支持的标签外形")?;
    let mut shape = LabelShape::new(kind);
    shape.corner_radius_mm = opt_f64(m, "corner_radius_mm", "标签圆角无效")?;

    if let Some(v) = m.get("center_hole")
        && !v.is_null()
    {
        let h = v.as_object().context("中心孔格式无效")?;
        let diameter_mm = h
            .get("diameter_mm")
            .and_then(fin_f64)
            .context("中心孔直径无效")?;
        shape.center_hole = Some(CenterHole {
            diameter_mm,
            feed_offset_mm: opt_f64(h, "feed_offset_mm", "中心孔偏移无效")?,
            cross_offset_mm: opt_f64(h, "cross_offset_mm", "中心孔偏移无效")?,
        });
    }

    if let Some(v) = m.get("tails")
        && !v.is_null()
    {
        let t = v.as_object().context("尾翼格式无效")?;
        shape.tails = Some(LabelTails {
            leading_mm: opt_f64(t, "leading_mm", "尾翼长度无效")?,
            trailing_mm: opt_f64(t, "trailing_mm", "尾翼长度无效")?,
            leading_width_mm: opt_f64(t, "leading_width_mm", "尾翼宽度无效")?,
            trailing_width_mm: opt_f64(t, "trailing_width_mm", "尾翼宽度无效")?,
        });
    }

    if let Some(v) = m.get("folds") {
        let list = v.as_array().context("折线列表格式无效")?;
        ensure!(list.len() <= MAX_FOLD_LINES, "折线数量超出上限");
        for item in list {
            let f = item.as_object().context("折线格式无效")?;
            let position_axis: ShapeAxis = parse_enum(
                f.get("position_axis").context("折线缺少方向")?,
                "折线方向无效",
            )?;
            let style = match f.get("style") {
                None | Some(Value::Null) => None,
                Some(s) => Some(parse_enum::<FoldLineStyle>(s, "折线样式无效")?),
            };
            shape.folds.push(FoldLine {
                position_axis,
                position_mm: opt_f64(f, "position_mm", "折线位置无效")?,
                position_ratio: opt_f64(f, "position_ratio", "折线比例无效")?,
                style,
                invert_back_panel: opt_bool_nullable(f, "invert_back_panel", "折线翻转设置无效")?,
            });
        }
    }

    if let Some(v) = m.get("keepout_zones") {
        let list = v.as_array().context("禁印区列表格式无效")?;
        ensure!(list.len() <= MAX_KEEPOUT_ZONES, "禁印区数量超出上限");
        for item in list {
            let z = item.as_object().context("禁印区格式无效")?;
            let zkind: KeepoutZoneKind =
                parse_enum(z.get("kind").context("禁印区缺少类型")?, "禁印区类型无效")?;
            let enforcement = match z.get("enforcement") {
                None | Some(Value::Null) => None,
                Some(e) => Some(parse_enum::<KeepoutEnforcement>(e, "禁印区策略无效")?),
            };
            let rect = match z.get("rect") {
                None | Some(Value::Null) => None,
                Some(r) => Some(parse_shape_rect(r, "禁印区矩形范围无效")?),
            };
            let circle = match z.get("circle") {
                None | Some(Value::Null) => None,
                Some(c) => {
                    let cm = c.as_object().context("禁印区圆形格式无效")?;
                    let diameter_mm = cm
                        .get("diameter_mm")
                        .and_then(fin_f64)
                        .context("禁印区圆径无效")?;
                    Some(ShapeCircle {
                        feed_mm: opt_f64(cm, "feed_mm", "禁印区圆心坐标无效")?,
                        cross_mm: opt_f64(cm, "cross_mm", "禁印区圆心坐标无效")?,
                        diameter_mm,
                    })
                }
            };
            shape.keepout_zones.push(KeepoutZone {
                kind: zkind,
                enforcement,
                rect,
                circle,
                corner_radius_mm: opt_f64(z, "corner_radius_mm", "禁印区圆角无效")?,
            });
        }
    }

    if let Some(v) = m.get("laminate_zone")
        && !v.is_null()
    {
        let lam = v.as_object().context("覆膜区格式无效")?;
        let outside_printable =
            opt_bool_strict(lam, "outside_printable", "覆膜区边界开关无效")?.unwrap_or(false);
        let region = parse_shape_rect(
            lam.get("region").context("缺少覆膜区范围")?,
            "覆膜区范围无效",
        )?;
        shape.laminate_zone = Some(LaminateZone {
            region,
            outside_printable,
        });
    }

    if let Some(v) = m.get("tab")
        && !v.is_null()
    {
        let tab = v.as_object().context("索引耳格式无效")?;
        let edge: ShapeEdge =
            parse_enum(tab.get("edge").context("索引耳缺少位置")?, "索引耳位置无效")?;
        shape.tab = Some(FolderTabSpec {
            edge,
            span_mm: opt_f64(tab, "span_mm", "索引耳宽度无效")?,
            depth_mm: opt_f64(tab, "depth_mm", "索引耳深度无效")?,
            offset_mm: opt_f64(tab, "offset_mm", "索引耳偏移无效")?,
            corner_radius_mm: opt_f64(tab, "corner_radius_mm", "索引耳圆角无效")?,
        });
    }

    if let Some(v) = m.get("manual_cut_lines")
        && !v.is_null()
    {
        let mc = v.as_object().context("手动裁切配置无效")?;
        let supported = mc
            .get("supported")
            .and_then(Value::as_bool)
            .context("手动裁切开关无效")?;
        let mut shapes = Vec::new();
        if let Some(raw_shapes) = mc.get("shapes") {
            let list = raw_shapes.as_array().context("裁切形状列表无效")?;
            ensure!(list.len() <= MAX_MANUAL_CUT_SHAPES, "裁切形状数量超出上限");
            for s in list {
                shapes.push(parse_enum::<ManualCutLineShape>(s, "不支持的裁切形状")?);
            }
        }
        shape.manual_cut_lines = Some(ManualCutLinesSpec {
            supported,
            shapes,
            min_edge_inset_mm: opt_f64(mc, "min_edge_inset_mm", "裁切内边距无效")?,
        });
    }

    if let Some(v) = m.get("multi_column")
        && !v.is_null()
    {
        let col = v.as_object().context("多列排布格式无效")?;
        let raw_cols = col.get("columns").context("缺少多列数量")?;
        let cols_i = raw_cols
            .as_i64()
            .or_else(|| {
                raw_cols
                    .as_f64()
                    .filter(|f| f.is_finite() && f.fract() == 0.0 && *f >= 0.0 && *f <= 255.0)
                    .map(|f| f as i64)
            })
            .context("多列数量无效")?;
        ensure!((2..=255).contains(&cols_i), "多列排布至少 2 列");
        let cross_gap_mm = col
            .get("cross_gap_mm")
            .and_then(fin_f64)
            .context("多列间距无效")?;
        shape.multi_column = Some(MultiColumnLayout {
            columns: cols_i as u8,
            cross_gap_mm,
        });
    }

    validate_label_shape(&shape)?;
    Ok(shape)
}

/// Validates a `canvas.cut_lines` (`ManualCutLineItem[]`) JSON array.
pub fn validate_cut_lines(val: &Value) -> Result<()> {
    let list = val.as_array().context("裁切线格式无效")?;
    ensure!(list.len() <= MAX_CUT_LINE_ITEMS, "裁切线数量超出上限");
    let mut seen_ids = HashSet::with_capacity(list.len());
    for item in list {
        let m = item.as_object().context("裁切线格式无效")?;
        let id = m
            .get("id")
            .and_then(Value::as_str)
            .context("裁切线缺少编号")?;
        let id_ok = !id.is_empty()
            && id.encode_utf16().count() <= 128
            && !id.chars().any(char::is_control)
            && seen_ids.insert(id);
        ensure!(id_ok, "裁切线编号无效或重复");
        let shape: ManualCutLineShape =
            parse_enum(m.get("shape").context("裁切线缺少形状")?, "裁切线形状无效")?;
        let x = m.get("x_mm").and_then(fin_f64).context("裁切线坐标无效")?;
        let y = m.get("y_mm").and_then(fin_f64).context("裁切线坐标无效")?;
        check_range(
            x,
            -MAX_CANVAS_COORD_MM,
            MAX_CANVAS_COORD_MM,
            "裁切线坐标无效",
        )?;
        check_range(
            y,
            -MAX_CANVAS_COORD_MM,
            MAX_CANVAS_COORD_MM,
            "裁切线坐标无效",
        )?;
        let w = m
            .get("width_mm")
            .and_then(fin_f64)
            .context("裁切线尺寸无效")?;
        let h = m
            .get("height_mm")
            .and_then(fin_f64)
            .context("裁切线尺寸无效")?;
        check_range(w, 0.0, MAX_CANVAS_COORD_MM, "裁切线尺寸无效")?;
        check_range(h, 0.0, MAX_CANVAS_COORD_MM, "裁切线尺寸无效")?;
        if shape == ManualCutLineShape::Line {
            ensure!(w > 0.0 || h > 0.0, "裁切线长度须大于 0");
        } else {
            ensure!(w > 0.0 && h > 0.0, "裁切线宽高须大于 0");
        }
        if let Some(cr) = opt_f64(m, "corner_radius_mm", "裁切线圆角无效")? {
            check_range(cr, 0.0, MAX_DIM_MM, "裁切线圆角无效")?;
        }
        if let Some(rot) = opt_f64(m, "rotation_deg", "裁切线角度无效")? {
            check_range(rot, -360.0, 360.0, "裁切线角度无效")?;
        }
        let _ = opt_bool_nullable(m, "printable", "裁切线打印开关无效")?;
    }
    Ok(())
}

/// Validates optional `no_print` booleans on each `guide_regions` item (v3 companion check).
pub fn validate_guide_region_no_print(val: &Value) -> Result<()> {
    let Some(list) = val.as_array() else {
        return Ok(());
    };
    for item in list {
        if let Some(obj) = item.as_object()
            && let Some(np) = obj.get("no_print")
        {
            ensure!(np.is_boolean(), "辅助区域禁印开关无效");
        }
    }
    Ok(())
}

/// Validates optional v1 template shape fields (`label_shape`, `cut_lines`, `guide_regions`)
/// and attaches `label_shape_kind` to `summary` when `label_shape` is present.
pub fn validate_v1_shape_fields(data: &Value, summary: &mut Value) -> Result<()> {
    if let Some(shape_val) = data.get("label_shape")
        && !shape_val.is_null()
    {
        let shape = validate_label_shape_value(shape_val)?;
        summary["label_shape_kind"] = json!(shape.kind.as_media_shape_str());
    }
    if let Some(cut_val) = data.get("cut_lines")
        && !cut_val.is_null()
    {
        validate_cut_lines(cut_val)?;
    }
    if let Some(regions) = data.get("guide_regions")
        && !regions.is_null()
    {
        let list = regions.as_array().context("辅助区域格式无效")?;
        ensure!(list.len() <= MAX_GUIDE_REGIONS, "辅助区域数量超出上限");
        for item in list {
            let r = item.as_object().context("辅助区域格式无效")?;
            let x = r
                .get("x_mm")
                .and_then(fin_f64)
                .context("辅助区域坐标无效")?;
            let y = r
                .get("y_mm")
                .and_then(fin_f64)
                .context("辅助区域坐标无效")?;
            let w = r
                .get("width_mm")
                .and_then(fin_f64)
                .context("辅助区域尺寸无效")?;
            let h = r
                .get("height_mm")
                .and_then(fin_f64)
                .context("辅助区域尺寸无效")?;
            check_range(
                x,
                -MAX_CANVAS_COORD_MM,
                MAX_CANVAS_COORD_MM,
                "辅助区域坐标无效",
            )?;
            check_range(
                y,
                -MAX_CANVAS_COORD_MM,
                MAX_CANVAS_COORD_MM,
                "辅助区域坐标无效",
            )?;
            check_gt(w, 0.0, MAX_CANVAS_COORD_MM, "辅助区域尺寸无效")?;
            check_gt(h, 0.0, MAX_CANVAS_COORD_MM, "辅助区域尺寸无效")?;
            if let Some(name_val) = r.get("name")
                && !name_val.is_null()
            {
                let name = name_val.as_str().context("辅助区域名称无效")?;
                ensure!(
                    name.encode_utf16().count() <= 100 && !name.chars().any(char::is_control),
                    "辅助区域名称无效"
                );
            }
            if let Some(np) = r.get("no_print")
                && !np.is_null()
            {
                ensure!(np.is_boolean(), "辅助区域禁印开关无效");
            }
        }
    }
    Ok(())
}
