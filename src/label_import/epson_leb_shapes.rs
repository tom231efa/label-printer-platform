//! Epson `.leb` / `.lea` line, shape, image, decorative frame, and table grid converters.
use super::{
    epson_leb::{LebContext, LebReader, MAX_DIB_BYTES, MAX_TABLE_DIM, colorref_to_hex},
    epson_leb_objects::parse_rect_geom,
    guard::{encode_embedded_image, normalize_angle, normalize_mono_color, round_mm},
};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageEncoder, Rgba, RgbaImage};
use serde_json::json;
use std::collections::BTreeSet;

struct Pen {
    style: u32,
    width_001mm: f64,
    colorref: u32,
}

fn parse_pen(r: &mut LebReader<'_>) -> Result<Pen> {
    Ok(Pen {
        style: r.read_u32()?,
        width_001mm: r.read_f64()?,
        colorref: r.read_u32()?,
    })
}

struct Arrow {
    start_cap: u32,
    end_cap: u32,
    cap_angle: u32,
    cap_len_001mm: f64,
}

fn parse_arrow(r: &mut LebReader<'_>) -> Result<Arrow> {
    let start_cap = r.read_u32()?;
    let end_cap = r.read_u32()?;
    let cap_angle = r.read_u32()?;
    let _ = r.read_u32()?;
    let cap_len_001mm = r.read_f64()?;
    Ok(Arrow {
        start_cap,
        end_cap,
        cap_angle,
        cap_len_001mm,
    })
}

struct Brush {
    mode: u32,
    pattern: u32,
    fg_colorref: u32,
    bg_colorref: u32,
}

fn parse_brush(r: &mut LebReader<'_>) -> Result<Brush> {
    let mode = r.read_u32()?;
    let pattern = r.read_u32()?;
    let fg_colorref = r.read_u32()?;
    let bg_colorref = r.read_u32()?;
    r.skip(4 + 4 + 8 + 16 + 4 + 32 + 32)?;
    Ok(Brush {
        mode,
        pattern,
        fg_colorref,
        bg_colorref,
    })
}

struct ShapeParams {
    p2: (f64, f64),
    p3: (f64, f64),
    sides: u32,
}

fn parse_shape_params(r: &mut LebReader<'_>) -> Result<ShapeParams> {
    let _p1 = r.read_point()?;
    let p2 = r.read_point()?;
    let p3 = r.read_point()?;
    let sides = r.read_u32()?;
    let _u2 = r.read_u32()?;
    let _f1 = r.read_f64()?;
    Ok(ShapeParams { p2, p3, sides })
}

pub(crate) struct SubDib {
    pub(crate) dib: Vec<u8>,
}

pub(crate) fn parse_sub_dib(r: &mut LebReader<'_>) -> Result<SubDib> {
    let _w = r.read_u32()?;
    let _h = r.read_u32()?;
    let sz = r.read_u32()? as usize;
    ensure!(sz <= MAX_DIB_BYTES, "内嵌位图超过 20 MB");
    let dib = r.read_bytes(sz)?.to_vec();
    Ok(SubDib { dib })
}

pub(crate) fn dib_to_bmp(dib: &[u8]) -> Result<Vec<u8>> {
    ensure!(dib.len() >= 40, "内嵌位图头损坏");
    let bi_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    ensure!(bi_size >= 40 && bi_size <= dib.len(), "内嵌位图头大小无效");
    let bit_count = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]) as usize;
    let palette_bytes = if clr_used > 0 {
        clr_used.saturating_mul(4)
    } else if bit_count <= 8 && bit_count > 0 {
        (1usize << bit_count).saturating_mul(4)
    } else if bi_size == 40 && compression == 3 {
        12
    } else {
        0
    };
    let pixel_off = 14usize
        .saturating_add(bi_size)
        .saturating_add(palette_bytes);
    let total_size = 14usize.saturating_add(dib.len());
    ensure!(total_size <= u32::MAX as usize, "内嵌位图过大");

    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(total_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_off as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Ok(out)
}

fn map_pen(pen: &Pen, ctx: &mut LebContext) -> (String, f64, &'static str) {
    let stroke_mm = ctx.scale_len(pen.width_001mm / 100.0).clamp(0.05, 10.0);
    if pen.style == 0 {
        return ("transparent".into(), round_mm(stroke_mm), "solid");
    }
    let color = normalize_mono_color(&colorref_to_hex(pen.colorref), &mut ctx.warnings).to_string();
    let line_style = match pen.style {
        2 => "dash",
        3 => "dot",
        4 => "dash_dot",
        _ => "solid",
    };
    (color, round_mm(stroke_mm), line_style)
}

fn map_arrow_cap(cap: u32) -> &'static str {
    match cap {
        0 => "none",
        1 => "arrow_filled",
        2 => "arrow_open",
        3 => "circle",
        4 => "diamond",
        5 => "square",
        _ => "arrow_filled",
    }
}

fn map_brush(brush: &Brush, warnings: &mut BTreeSet<String>) -> (String, &'static str, String) {
    let fg = normalize_mono_color(&colorref_to_hex(brush.fg_colorref), warnings).to_string();
    let bg = normalize_mono_color(&colorref_to_hex(brush.bg_colorref), warnings).to_string();
    match brush.mode {
        0 => ("none".into(), "none", bg),
        1 => (fg, "solid", bg),
        2 => {
            let pat = match brush.pattern {
                0 => "horizontal",
                1 => "vertical",
                2 => "diag_right",
                3 => "diag_left",
                4 => "cross",
                5 => "diag_cross",
                6 => "dots_light",
                _ => "dots_dense",
            };
            (fg, pat, bg)
        }
        4 => {
            warnings.insert("渐变填充已转为纯色".into());
            (fg, "solid", bg)
        }
        _ => (fg, "solid", bg),
    }
}

pub(crate) fn import_line_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    let pen = parse_pen(r)?;
    let arrow = parse_arrow(r)?;
    let (stroke, stroke_mm, line_style) = map_pen(&pen, ctx);

    let (x1, y1, x2, y2) = if geom.pts.len() >= 2 {
        let p0 = ctx.to_mm(geom.pts[0].0, geom.pts[0].1);
        let p1 = ctx.to_mm(geom.pts[1].0, geom.pts[1].1);
        (p0.0, p0.1, p1.0, p1.1)
    } else {
        (0.0, 0.0, 10.0, 0.0)
    };
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len = dx.hypot(dy).clamp(0.2, 2000.0);
    let h = stroke_mm.max(0.6);
    let cx = (x1 + x2) * 0.5;
    let cy = (y1 + y2) * 0.5;
    let angle = normalize_angle(dy.atan2(dx).to_degrees());

    let cap_angle = f64::from(arrow.cap_angle).clamp(1.0, 80.0);
    let cap_len_mm = ctx.scale_len(arrow.cap_len_001mm / 100.0).clamp(0.1, 8.0);

    let id = ctx.next_obj_id("line");
    let mut obj = json!({
        "id": id,
        "type": "line",
        "x_mm": round_mm((cx - len * 0.5).clamp(-2000.0, 2000.0)),
        "y_mm": round_mm((cy - h * 0.5).clamp(-2000.0, 2000.0)),
        "width_mm": round_mm(len),
        "height_mm": round_mm(h),
        "rotation": round_mm(angle),
        "locked": geom.locked,
        "hidden": false,
        "stroke": stroke,
        "fill": "none",
        "fill_pattern": "none",
        "stroke_mm": stroke_mm,
        "line_style": line_style,
        "line_start_cap": map_arrow_cap(arrow.start_cap),
        "line_end_cap": map_arrow_cap(arrow.end_cap),
        "cap_angle": round_mm(cap_angle),
        "cap_length_mm": round_mm(cap_len_mm)
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }
    ctx.push_object(obj)
}

pub(crate) fn import_fig_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    let pen = parse_pen(r)?;
    let _arrow = parse_arrow(r)?;
    let brush = parse_brush(r)?;
    let shape = parse_shape_params(r)?;
    let fig_kind = r.read_u32()?;

    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    let (stroke, stroke_mm, line_style) = map_pen(&pen, ctx);
    let (fill, fill_pattern, pat_bg) = map_brush(&brush, &mut ctx.warnings);

    let kind = match fig_kind {
        1 => "rect",
        2 => "polygon",
        3 => "ellipse",
        4 => "arc",
        _ => {
            ctx.warnings.insert("部分图形已转为矩形".into());
            "rect"
        }
    };

    let id = ctx.next_obj_id(kind);
    let mut obj = json!({
        "id": id,
        "type": kind,
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(normalize_angle(geom.angle_deg)),
        "locked": geom.locked,
        "hidden": false,
        "stroke": stroke,
        "stroke_mm": stroke_mm,
        "line_style": line_style,
        "fill": if fill_pattern == "none" { "none" } else { fill.as_str() },
        "fill_pattern": fill_pattern
    });
    if !matches!(fill_pattern, "none" | "solid") {
        obj["pattern_color"] = json!(fill);
        obj["pattern_bg"] = json!(pat_bg);
    }
    match kind {
        "rect" => {
            obj["radius_mm"] = json!(0.0);
        }
        "polygon" => {
            obj["sides"] = json!(i64::from(shape.sides.clamp(3, 60)));
            obj["star"] = json!(false);
            obj["star_ratio"] = json!(50.0);
        }
        "arc" => {
            let start_deg = normalize_angle(shape.p2.1.atan2(shape.p2.0).to_degrees() + 90.0);
            let mut end_deg = normalize_angle(shape.p3.1.atan2(shape.p3.0).to_degrees() + 90.0);
            if end_deg <= start_deg + 0.01 {
                end_deg += 360.0;
            }
            obj["arc_kind"] = json!("pie");
            obj["start_angle"] = json!(round_mm(start_deg));
            obj["end_angle"] = json!(round_mm(end_deg.clamp(-360.0, 720.0)));
        }
        _ => {}
    }
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }
    ctx.push_object(obj)
}

pub(crate) fn import_image_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    r.skip(0x38)?;
    let _fmt = r.read_u32()?;
    let raw_sz = r.read_u32()? as usize;
    let img_bytes = if raw_sz == 0 {
        let sub = parse_sub_dib(r)?;
        dib_to_bmp(&sub.dib)?
    } else {
        ensure!(raw_sz <= MAX_DIB_BYTES, "内嵌图片超过 20 MB");
        r.read_bytes(raw_sz)?.to_vec()
    };
    r.skip(12)?;
    if ctx.doc_ver >= 12 {
        let _ = r.read_cstring()?;
    }

    let encoded = encode_embedded_image(&img_bytes, None, &mut ctx.warnings)?;
    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    let id = ctx.next_obj_id("img");
    let mut obj = json!({
        "id": id,
        "type": "image",
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(normalize_angle(geom.angle_deg)),
        "locked": geom.locked,
        "hidden": false,
        "source": encoded.data_url,
        "fit": "stretch",
        "mirror_x": (geom.flip_flags & 1) != 0,
        "mirror_y": (geom.flip_flags & 2) != 0,
        "crop": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0}
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }
    ctx.push_object(obj)
}

fn composite_sotowaku_png(
    d0: &SubDib,
    d1: &SubDib,
    d2: &SubDib,
    target_w_mm: f64,
    target_h_mm: f64,
) -> Result<String> {
    let i0 = image::load_from_memory(&dib_to_bmp(&d0.dib)?)?.to_rgba8();
    let i1 = image::load_from_memory(&dib_to_bmp(&d1.dib)?)?.to_rgba8();
    let i2 = image::load_from_memory(&dib_to_bmp(&d2.dib)?)?.to_rgba8();
    let h = i0.height().max(i1.height()).max(i2.height()).clamp(1, 2000);
    let aspect = (target_w_mm / target_h_mm.max(0.2)).clamp(0.2, 40.0);
    let cap_w = i0.width().saturating_add(i2.width());
    let total_w = ((f64::from(h) * aspect).round() as u32)
        .max(cap_w.max(1))
        .min(2000);
    let mut canvas = RgbaImage::from_pixel(total_w, h, Rgba([0, 0, 0, 0]));

    let blit_mono = |dst: &mut RgbaImage, src: &RgbaImage, ox: u32, max_w: u32| {
        let cw = src.width().min(max_w);
        let ch = src.height().min(dst.height());
        for y in 0..ch {
            for x in 0..cw {
                let [r, g, b, _] = src.get_pixel(x, y).0;
                let luma =
                    (u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722) / 10_000;
                if luma < 235 && ox + x < dst.width() {
                    dst.put_pixel(ox + x, y, Rgba([luma as u8, luma as u8, luma as u8, 255]));
                }
            }
        }
    };

    blit_mono(&mut canvas, &i0, 0, i0.width());
    let mid_start = i0.width().min(total_w);
    let right_start = total_w.saturating_sub(i2.width());
    if i1.width() > 0 && right_start > mid_start {
        let mut cur = mid_start;
        while cur < right_start {
            blit_mono(&mut canvas, &i1, cur, right_start - cur);
            cur = cur.saturating_add(i1.width());
        }
    }
    blit_mono(&mut canvas, &i2, right_start, i2.width());

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new_with_quality(
        &mut png,
        image::codecs::png::CompressionType::Fast,
        image::codecs::png::FilterType::Sub,
    )
    .write_image(canvas.as_raw(), total_w, h, image::ExtendedColorType::Rgba8)?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

pub(crate) fn import_sotowaku_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    r.skip(0x38)?;
    let d0 = parse_sub_dib(r)?;
    let d1 = parse_sub_dib(r)?;
    let d2 = parse_sub_dib(r)?;
    let _u_d0 = r.read_u8()?;

    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    ctx.warnings.insert("装饰外框已转为图片".into());

    if let Ok(url) = composite_sotowaku_png(&d0, &d1, &d2, width_mm, height_mm) {
        let id = ctx.next_obj_id("frame");
        let mut obj = json!({
            "id": id,
            "type": "image",
            "x_mm": round_mm(x_mm),
            "y_mm": round_mm(y_mm),
            "width_mm": round_mm(width_mm),
            "height_mm": round_mm(height_mm),
            "rotation": round_mm(normalize_angle(geom.angle_deg)),
            "locked": geom.locked,
            "hidden": false,
            "source": url,
            "fit": "stretch",
            "mirror_x": false,
            "mirror_y": false,
            "crop": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0}
        });
        if let Some(gid) = group_id {
            obj["group_id"] = json!(gid);
        }
        return ctx.push_object(obj);
    }

    let id = ctx.next_obj_id("frame-rect");
    let mut fallback = json!({
        "id": id,
        "type": "rect",
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(normalize_angle(geom.angle_deg)),
        "locked": geom.locked,
        "hidden": false,
        "stroke": "#000000",
        "stroke_mm": 0.4,
        "line_style": "solid",
        "fill": "none",
        "fill_pattern": "none",
        "radius_mm": 0.0
    });
    if let Some(gid) = group_id {
        fallback["group_id"] = json!(gid);
    }
    ctx.push_object(fallback)
}

fn parse_hyou_line_style(block: &[u8], off: usize, ctx: &LebContext) -> (f64, &'static str, bool) {
    if block.len() < off + 16 {
        return (0.25, "solid", true);
    }
    let style = u32::from_le_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]);
    let raw_w = f64::from_le_bytes([
        block[off + 8],
        block[off + 9],
        block[off + 10],
        block[off + 11],
        block[off + 12],
        block[off + 13],
        block[off + 14],
        block[off + 15],
    ]);
    let stroke_mm = if raw_w.is_finite() && raw_w > 0.0 && raw_w < 1000.0 {
        ctx.scale_len(raw_w / 100.0).clamp(0.05, 10.0)
    } else {
        0.25
    };
    let ls = match style {
        2 => "dash",
        3 => "dot",
        4 => "dash_dot",
        _ => "solid",
    };
    (round_mm(stroke_mm), ls, style != 0)
}

pub(crate) fn import_hyou_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    r.skip(8)?;
    if ctx.doc_ver >= 7 {
        r.skip(0x10 + 0x68 + 0xA8 + 12)?;
    }
    let _sz = r.read_point()?;
    let _f = r.read_f64()?;
    let hdr = r.read_bytes(0x58)?.to_vec();
    let rows = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
    let cols = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]) as usize;
    ensure!(
        rows <= MAX_TABLE_DIM && cols <= MAX_TABLE_DIM,
        "表格行列超限"
    );

    let mut row_defs = Vec::with_capacity(rows.saturating_sub(1));
    for _ in 0..rows.saturating_sub(1) {
        row_defs.push(r.read_bytes(0x58)?.to_vec());
    }
    let mut col_defs = Vec::with_capacity(cols.saturating_sub(1));
    for _ in 0..cols.saturating_sub(1) {
        col_defs.push(r.read_bytes(0x58)?.to_vec());
    }
    let geom = parse_rect_geom(r, ctx.doc_ver)?;

    let gid = group_id
        .map(str::to_owned)
        .unwrap_or_else(|| ctx.next_obj_id("tbl"));
    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    let (outer_w, outer_style, outer_vis) = parse_hyou_line_style(&hdr, 0x10, ctx);

    if outer_vis {
        let id = ctx.next_obj_id("tbl-box");
        let box_obj = json!({
            "id": id,
            "type": "rect",
            "group_id": gid,
            "x_mm": round_mm(x_mm),
            "y_mm": round_mm(y_mm),
            "width_mm": round_mm(width_mm),
            "height_mm": round_mm(height_mm),
            "rotation": round_mm(normalize_angle(geom.angle_deg)),
            "locked": geom.locked,
            "hidden": false,
            "stroke": "#000000",
            "stroke_mm": outer_w,
            "line_style": outer_style,
            "fill": "none",
            "fill_pattern": "none",
            "radius_mm": 0.0
        });
        ctx.push_object(box_obj)?;
    }

    for def in row_defs.iter().chain(col_defs.iter()) {
        let (lw, ls, vis) = parse_hyou_line_style(def, 0x40, ctx);
        if !vis {
            continue;
        }
        let coords: Vec<f64> = (0..4)
            .map(|i| {
                let s = i * 8;
                f64::from_le_bytes([
                    def[s],
                    def[s + 1],
                    def[s + 2],
                    def[s + 3],
                    def[s + 4],
                    def[s + 5],
                    def[s + 6],
                    def[s + 7],
                ])
            })
            .collect();
        if !coords.iter().all(|v| v.is_finite()) {
            continue;
        }
        let (p0x, p0y) = ctx.to_mm(coords[0], coords[1]);
        let (p1x, p1y) = ctx.to_mm(coords[2], coords[3]);
        let dx = p1x - p0x;
        let dy = p1y - p0y;
        let len = dx.hypot(dy).clamp(0.2, 2000.0);
        let h = lw.max(0.6);
        let cx = (p0x + p1x) * 0.5;
        let cy = (p0y + p1y) * 0.5;
        let angle = normalize_angle(dy.atan2(dx).to_degrees());
        let id = ctx.next_obj_id("tbl-ln");
        let line_obj = json!({
            "id": id,
            "type": "line",
            "group_id": gid,
            "x_mm": round_mm((cx - len * 0.5).clamp(-2000.0, 2000.0)),
            "y_mm": round_mm((cy - h * 0.5).clamp(-2000.0, 2000.0)),
            "width_mm": round_mm(len),
            "height_mm": round_mm(h),
            "rotation": round_mm(angle),
            "locked": geom.locked,
            "hidden": false,
            "stroke": "#000000",
            "fill": "none",
            "fill_pattern": "none",
            "stroke_mm": lw,
            "line_style": ls,
            "line_start_cap": "none",
            "line_end_cap": "none",
            "cap_angle": 30.0,
            "cap_length_mm": 2.0
        });
        ctx.push_object(line_obj)?;
    }
    Ok(())
}
