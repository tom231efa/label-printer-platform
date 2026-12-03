//! Epson `.leb` / `.lea` object dispatcher plus text, date, frame, group, and numbering converters.
use super::{
    epson_leb::{LebContext, LebReader, MAX_CHUNK_BYTES, MAX_POINTS, colorref_to_hex},
    epson_leb_barcode::{emit_barcode_object, parse_frame_barcode, parse_standalone_barcode},
    epson_leb_shapes::{
        dib_to_bmp, import_fig_obj, import_hyou_obj, import_image_obj, import_line_obj,
        import_sotowaku_obj, parse_sub_dib,
    },
    guard::{
        self, check_font_fallback, encode_embedded_image, format_valid_local_datetime,
        normalize_angle, normalize_mono_color, round_mm,
    },
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) struct RectGeom {
    pub(crate) pts: Vec<(f64, f64)>,
    pub(crate) angle_deg: f64,
    pub(crate) flip_flags: u16,
    pub(crate) locked: bool,
}

impl RectGeom {
    pub(crate) fn box_mm(&self, ctx: &LebContext) -> (f64, f64, f64, f64) {
        if self.pts.len() >= 2 {
            let (x0, y0) = ctx.to_mm(self.pts[0].0, self.pts[0].1);
            let (x1, y1) = ctx.to_mm(self.pts[1].0, self.pts[1].1);
            let x = x0.min(x1).clamp(-2000.0, 2000.0);
            let y = y0.min(y1).clamp(-2000.0, 2000.0);
            let w = (x1 - x0).abs().clamp(0.2, 2000.0);
            let h = (y1 - y0).abs().clamp(0.2, 2000.0);
            (x, y, w, h)
        } else {
            (0.0, 0.0, 10.0, 10.0)
        }
    }
}

pub(crate) fn parse_rect_geom(r: &mut LebReader<'_>, doc_ver: u32) -> Result<RectGeom> {
    let n_pts = r.read_u32()? as usize;
    ensure!(n_pts <= MAX_POINTS, "对象顶点数超限");
    let mut pts = Vec::with_capacity(n_pts.min(64));
    for _ in 0..n_pts {
        pts.push(r.read_point()?);
    }
    let flags = r.read_u32()?;
    let lock_word = if doc_ver >= 12 { r.read_u16()? } else { 0 };
    let angle_deg = r.read_f64()?;
    let flip_flags = r.read_u16()?;
    Ok(RectGeom {
        pts,
        angle_deg,
        flip_flags,
        locked: lock_word != 0 || (flags & 0x100) != 0,
    })
}

pub(crate) fn parse_num_link_block(r: &mut LebReader<'_>) -> Result<()> {
    let _ = r.read_u32()?;
    let _ = r.read_cstring()?;
    let _ = r.read_u32()?;
    let _ = r.read_cstring()?;
    let _ = r.read_cstring()?;
    let _ = r.read_u32()?;
    let _ = r.read_u32()?;
    let _ = r.read_cstring()?;
    let _ = r.read_cstring()?;
    let _ = r.read_u32()?;
    let _ = r.read_cstring()?;
    let _ = r.read_u32()?;
    let _ = r.read_u32()?;
    Ok(())
}

fn decode_utf16le_z(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Dispatches one framed object chunk (`0xFFFF`, `schema`, `name_len`, `class_name`, body).
pub(crate) fn import_object_chunk(
    chunk: &[u8],
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    ensure!(ctx.depth < guard::MAX_NESTING_DEPTH, "对象嵌套过深");
    let mut r = LebReader::new(chunk, 0)?;
    let tag = r.read_u16()?;
    ensure!(tag == 0xFFFF, "对象头标记无效");
    let _schema = r.read_u16()?;
    let name_len = usize::from(r.read_u16()?);
    ensure!(name_len > 0 && name_len <= 128, "对象类型名长度无效");
    let class_name = std::str::from_utf8(r.read_bytes(name_len)?)
        .unwrap_or("")
        .to_owned();

    match class_name.as_str() {
        "CLw707TextParts" => import_text_obj(&mut r, false, group_id, ctx),
        "CLw707DateParts" => import_text_obj(&mut r, true, group_id, ctx),
        "CLw707LineParts" => import_line_obj(&mut r, group_id, ctx),
        "CLw707FigParts" => import_fig_obj(&mut r, group_id, ctx),
        "CLw707ImageParts" => import_image_obj(&mut r, group_id, ctx),
        "CLw707SotowakuParts" => import_sotowaku_obj(&mut r, group_id, ctx),
        "CLw707HyouParts" => import_hyou_obj(&mut r, group_id, ctx),
        "CLw707BarcodeParts" => {
            let (geom, bc) = parse_standalone_barcode(&mut r, ctx.doc_ver)?;
            emit_barcode_object(&geom, &bc, "", group_id, ctx)
        }
        "CLw707FrameParts" => import_frame_obj(&mut r, group_id, ctx),
        "CLw707GroupParts" => import_group_obj(&mut r, group_id, ctx),
        "CLw707MultiNumberingParts" => import_multinum_obj(&mut r, group_id, ctx),
        _ => {
            ctx.warnings.insert("已忽略不支持的对象".into());
            Ok(())
        }
    }
}

fn map_epson_date_format(fmt_id: u32, warnings: &mut BTreeSet<String>) -> &'static str {
    match fmt_id {
        0 => "MM/DD/YYYY",
        1 => "YYYY/MM/DD",
        2 => "YY/MM/DD",
        3 => "YYYY-MM-DD",
        4 => "DD/MM/YYYY",
        5 => "YYYY.MM.DD",
        6 => "YYYY年MM月DD日",
        7 => "YYYY/MM/DD HH:mm",
        8 => "YYYY/M/D H:mm",
        17 => "YY/M/D ddd hh:mm A",
        20..=22 => {
            warnings.insert("部分日期格式已转为标准格式".into());
            "YYYY/MM/DD"
        }
        30 => "HH:mm",
        31 => "HH:mm:ss",
        32 => "hh:mm A",
        _ => {
            warnings.insert("部分日期格式已转为标准格式".into());
            "YYYY-MM-DD"
        }
    }
}

fn import_text_obj(
    r: &mut LebReader<'_>,
    is_date: bool,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    let _ = r.read_u32()?;
    let _ = r.read_f64()?;
    let _ = r.read_u32()?;
    let _ = r.read_f64()?;
    let b54_0 = r.read_u32()?;
    let b54_1 = r.read_u32()?;
    let _b54_2 = r.read_u32()?;
    let _b54_3 = r.read_u32()?;
    r.skip(0x68)?;
    if ctx.doc_ver >= 9 {
        r.skip(8)?;
    }

    let n_chars = usize::from(r.read_u16()?);
    let n_styles = usize::from(r.read_u16()?);
    let n_lines = usize::from(r.read_u16()?);
    let char_stride = if ctx.doc_ver >= 9 { 38usize } else { 21usize };
    let blob_sz = n_styles
        .checked_mul(0xA8)
        .and_then(|v| v.checked_add(n_lines.checked_mul(0x30)?))
        .and_then(|v| v.checked_add(n_chars.checked_mul(char_stride)?))
        .ok_or_else(|| anyhow::anyhow!("文本块大小溢出"))?;
    ensure!(blob_sz <= MAX_CHUNK_BYTES, "文本块大小超限");
    let blob = r.read_bytes(blob_sz)?;

    if ctx.doc_ver >= 7 {
        r.skip(8 + 32 + 32 + 12)?;
    }
    let date_fields = if is_date {
        Some([
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
            r.read_u32()?,
        ])
    } else {
        None
    };

    let raw_text = if n_chars > 0 {
        let units: Vec<u16> = blob[..n_chars * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    } else {
        String::new()
    };

    let style_off = n_chars * 3;
    let mut font_family = "Microsoft YaHei".to_string();
    let mut font_size_mm = 4.0_f64;
    let mut bold = false;
    let mut italic = false;
    let mut underline = false;
    let mut strike = false;
    let mut text_effect = "none";
    let mut color = "#000000";
    let mut bg_fill = "transparent";
    let mut bg_color = "#ffffff";

    if n_styles > 1 {
        ctx.warnings.insert("部分混排样式已统一".into());
    }
    if n_styles >= 1 && style_off + 0xA8 <= blob.len() {
        let st = &blob[style_off..style_off + 0xA8];
        let face = decode_utf16le_z(&st[..0x40]);
        if !face.trim().is_empty() {
            check_font_fallback(&face, &mut ctx.warnings);
            font_family = face;
        }
        let tenth_pt = u16::from_le_bytes([st[0x44], st[0x45]]);
        if tenth_pt > 0 {
            let mm = (f64::from(tenth_pt) / 10.0) * 25.4 / 72.0;
            font_size_mm = ctx.scale_len(mm).clamp(0.5, 200.0);
        }
        let bits = u16::from_le_bytes([st[0x52], st[0x53]]);
        bold = (bits & 0x01) != 0;
        italic = (bits & 0x02) != 0;
        underline = (bits & 0x04) != 0;
        strike = (bits & 0x08) != 0;

        let eff = u32::from_le_bytes([st[0x60], st[0x61], st[0x62], st[0x63]]);
        text_effect = match eff {
            2 => "outline",
            3 | 4 => "shadow",
            _ => "none",
        };
        let fg_ref = u32::from_le_bytes([st[0x68], st[0x69], st[0x6A], st[0x6B]]);
        let bg_ref = u32::from_le_bytes([st[0x6C], st[0x6D], st[0x6E], st[0x6F]]);
        color = normalize_mono_color(&colorref_to_hex(fg_ref), &mut ctx.warnings);
        let bg_norm = normalize_mono_color(&colorref_to_hex(bg_ref), &mut ctx.warnings);
        if color == "#ffffff" && bg_norm == "#000000" {
            bg_fill = "solid";
            bg_color = "#000000";
        }
    }

    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    let align = match b54_1 {
        1 => "center",
        2 => "right",
        3 => "justify",
        _ => "left",
    };

    let id = ctx.next_obj_id(if is_date { "date" } else { "text" });
    let mut obj = json!({
        "id": id,
        "type": if is_date { "datetime" } else { "text" },
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(normalize_angle(geom.angle_deg)),
        "locked": geom.locked,
        "hidden": false,
        "font_family": font_family,
        "font_size_mm": round_mm(font_size_mm),
        "bold": bold,
        "italic": italic,
        "underline": underline,
        "strike": strike,
        "shadow": text_effect == "shadow",
        "text_effect": text_effect,
        "align": align,
        "valign": "middle",
        "vertical": b54_0 == 0,
        "letter_spacing_mm": 0,
        "line_height": 1.2,
        "color": color,
        "background_fill": bg_fill,
        "background_color": bg_color
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }

    if let Some(df) = date_fields {
        let dt_format = map_epson_date_format(df[0], &mut ctx.warnings);
        let year = 1900i32.saturating_add(df[1] as i32);
        let fixed = format_valid_local_datetime(year, df[2], df[3], df[4], df[5], 0)
            .unwrap_or_else(|| "2026-01-01T00:00:00".to_string());
        obj["dt_format"] = json!(dt_format);
        obj["dt_update_mode"] = json!(if df[6] == 0 { "manual" } else { "at_print" });
        obj["dt_fixed_value"] = json!(fixed);
        obj["dt_half_width"] = json!(true);
    } else {
        obj["text"] = json!(raw_text.chars().take(10_000).collect::<String>());
    }
    ctx.push_object(obj)
}

fn import_group_obj(
    r: &mut LebReader<'_>,
    parent_group: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let count = r.read_count()?;
    ensure!(count <= guard::MAX_OBJECTS, "分组内对象过多");
    let gid = parent_group
        .map(str::to_owned)
        .unwrap_or_else(|| ctx.next_obj_id("grp"));
    ctx.depth += 1;
    for _ in 0..count {
        let clen = r.read_u32()? as usize;
        ensure!(clen > 0 && clen <= MAX_CHUNK_BYTES, "分组子对象块长度超限");
        let chunk = r.read_bytes(clen)?;
        let res = import_object_chunk(chunk, Some(&gid), ctx);
        if res.is_err() {
            ctx.depth -= 1;
            return res;
        }
    }
    ctx.depth -= 1;
    let _flags = r.read_u32()?;
    if ctx.doc_ver >= 12 {
        let _lock = r.read_u16()?;
    }
    Ok(())
}

fn import_frame_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    let frame_kind = r.read_u32()?;
    let _u3c = r.read_u32()?;
    let text = r.read_cstring()?;
    let _u44 = r.read_u16()?;
    let _f48 = r.read_f64()?;
    let _f110 = r.read_f64()?;
    let _r1 = r.read_rect4()?;
    let _r2 = r.read_rect4()?;
    let _ = (r.read_f64()?, r.read_f64()?, r.read_f64()?);
    if ctx.doc_ver >= 9 {
        let _ = r.read_f64()?;
        let _ = r.read_u16()?;
    }
    let b70 = r
        .read_bytes(if ctx.doc_ver > 6 { 0xA0 } else { 0x70 })?
        .to_vec();
    let _f3390 = r.read_f64()?;
    let u17c = r.read_u32()?;
    r.skip(0x20)?;
    if ctx.doc_ver >= 9 {
        let _ = r.read_u32()?;
    }
    let subdib = if frame_kind == 1 && u17c == 0 && !text.is_empty() {
        Some(parse_sub_dib(r)?)
    } else {
        None
    };
    let bc = parse_frame_barcode(r, ctx.doc_ver)?;
    r.skip(4)?;

    ctx.warnings.insert("数据绑定已转为静态内容".into());

    if frame_kind >= 2 {
        return emit_barcode_object(&geom, &bc, &text, group_id, ctx);
    }

    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    if frame_kind == 1 {
        if let Some(sd) = subdib
            && let Ok(bmp) = dib_to_bmp(&sd.dib)
            && let Ok(encoded) = encode_embedded_image(&bmp, None, &mut ctx.warnings)
        {
            let id = ctx.next_obj_id("fimg");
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
                "fit": "contain",
                "mirror_x": false,
                "mirror_y": false,
                "crop": {"x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0}
            });
            if let Some(gid) = group_id {
                obj["group_id"] = json!(gid);
            }
            return ctx.push_object(obj);
        }
        ctx.warnings.insert("部分图片缺失，未能导入".into());
        return Ok(());
    }

    let mut font_family = "Microsoft YaHei".to_string();
    if b70.len() >= 0x6C {
        let face = decode_utf16le_z(&b70[0x2C..0x6C]);
        if !face.trim().is_empty() {
            check_font_fallback(&face, &mut ctx.warnings);
            font_family = face;
        }
    }
    let id = ctx.next_obj_id("ftxt");
    let mut obj = json!({
        "id": id,
        "type": "text",
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(normalize_angle(geom.angle_deg)),
        "locked": geom.locked,
        "hidden": false,
        "text": text.chars().take(10_000).collect::<String>(),
        "font_family": font_family,
        "font_size_mm": round_mm((height_mm * 0.65).clamp(1.0, 200.0)),
        "bold": false,
        "italic": false,
        "underline": false,
        "align": "center",
        "valign": "middle",
        "vertical": false,
        "text_box_mode": "fixed_frame",
        "fix_frame_size": true,
        "letter_spacing_mm": 0,
        "line_height": 1.2,
        "color": "#000000"
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }
    ctx.push_object(obj)
}

fn import_multinum_obj(
    r: &mut LebReader<'_>,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let geom = parse_rect_geom(r, ctx.doc_ver)?;
    r.skip(8)?;
    let s40 = r.read_cstring()?;
    let s44 = r.read_cstring()?;
    let s48 = r.read_cstring()?;
    let _u50 = r.read_u32()?;
    let b54 = r.read_bytes(0x54)?.to_vec();
    r.skip(12)?;
    let _scc = r.read_cstring()?;

    let mut segments: Vec<Value> = Vec::new();
    let mut initial_display = String::new();

    if ctx.doc_ver < 9 {
        for _ in 0..4 {
            parse_num_link_block(r)?;
        }
        let start = s40
            .trim()
            .parse::<i64>()
            .unwrap_or(1)
            .clamp(-999_999_999, 999_999_999);
        let step = s44
            .trim()
            .parse::<i64>()
            .unwrap_or(1)
            .clamp(-999_999, 999_999);
        initial_display = if !s48.is_empty() {
            s48.replace('#', &start.to_string())
        } else {
            start.to_string()
        };
        segments.push(json!({
            "kind": "numeric", "radix": 10, "start": start, "start_text": start.to_string(),
            "step": step, "repeat": 1, "digits": 1, "zero_fill": false,
            "thousand_sep": false, "limit": "", "format": ""
        }));
    } else if r.rem() >= 15 {
        r.skip(3)?;
        let _prefix = r.read_cstring()?;
        let _max_count = r.read_u32()?;
        let seg_count = (r.read_u32()? as usize).min(16);
        for _ in 0..seg_count {
            if r.rem() < 4 {
                break;
            }
            match r.read_u32()? {
                0 if r.rem() >= 60 => {
                    let _ = r.read_u32()?;
                    let start_f = r.read_f64()?;
                    let _end_f = r.read_f64()?;
                    let _ = r.read_u32()?;
                    let _ = r.read_f64()?;
                    let step_f = r.read_f64()?;
                    let _ = r.read_u32()?;
                    let repeat = r.read_u32()?.clamp(1, 10_000);
                    let digits = r.read_u32()?.clamp(0, 16);
                    let zero_fill = r.read_u32()? != 0;
                    let _ = r.read_u32()?;
                    let start = (start_f.round() as i64).clamp(-999_999_999, 999_999_999);
                    let step = (step_f.round() as i64).clamp(-999_999, 999_999);
                    if zero_fill && digits > 0 {
                        initial_display.push_str(&format!("{start:0w$}", w = digits as usize));
                    } else {
                        initial_display.push_str(&start.to_string());
                    }
                    if segments.len() < 4 {
                        segments.push(json!({
                            "kind": "numeric", "radix": 10, "start": start,
                            "start_text": start.to_string(), "step": step, "repeat": repeat,
                            "digits": digits, "zero_fill": zero_fill, "thousand_sep": false,
                            "limit": "", "format": ""
                        }));
                    }
                }
                2 if r.rem() >= 5 => {
                    let _ = r.read_u32()?;
                    let txt = r.read_cstring()?;
                    initial_display.push_str(&txt);
                    if segments.len() < 4 {
                        segments.push(json!({
                            "kind": "string",
                            "text": txt.chars().take(255).collect::<String>()
                        }));
                    }
                }
                _ => break,
            }
        }
    }

    if initial_display.is_empty() {
        initial_display = if !s48.is_empty() { s48 } else { "1".into() };
    }

    let mut font_family = "Microsoft YaHei".to_string();
    let face = decode_utf16le_z(&b54[0x04..0x44]);
    if !face.trim().is_empty() {
        check_font_fallback(&face, &mut ctx.warnings);
        font_family = face;
    }
    let tenth_pt = u16::from_le_bytes([b54[0x44], b54[0x45]]);
    let bold = u16::from_le_bytes([b54[0x46], b54[0x47]]) != 0;
    let italic = u32::from_le_bytes([b54[0x48], b54[0x49], b54[0x4A], b54[0x4B]]) != 0;
    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    let font_size_mm = if tenth_pt > 0 {
        ctx.scale_len((f64::from(tenth_pt) / 10.0) * 25.4 / 72.0)
            .min(height_mm * 0.95)
            .clamp(0.5, 200.0)
    } else {
        (height_mm * 0.7).clamp(1.0, 200.0)
    };

    let text_content = if !segments.is_empty() {
        let candidate_seq = json!({
            "enabled": true, "field": "打印序号", "mode": "segments", "radix": 10,
            "start": 1, "start_text": "1", "step": 1, "digits": 3, "zero_fill": true,
            "thousand_sep": false, "limit": "", "format": "", "prefix": "", "suffix": "",
            "repeat": 1, "segments": segments, "continue_offset": 0,
            "reset_after_print": true, "reset_per_record": false
        });
        ctx.sequence_count += 1;
        if ctx.sequence.is_none() || ctx.sequence.as_ref() == Some(&candidate_seq) {
            ctx.sequence = Some(candidate_seq);
            "{{打印序号}}".to_string()
        } else {
            ctx.warnings.insert("多余连号已转为静态文字".into());
            initial_display
        }
    } else {
        initial_display
    };

    let id = ctx.next_obj_id("seq");
    let mut obj = json!({
        "id": id,
        "type": "text",
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(normalize_angle(geom.angle_deg)),
        "locked": geom.locked,
        "hidden": false,
        "text": text_content.chars().take(10_000).collect::<String>(),
        "font_family": font_family,
        "font_size_mm": round_mm(font_size_mm),
        "bold": bold,
        "italic": italic,
        "underline": false,
        "align": "center",
        "valign": "middle",
        "vertical": false,
        "letter_spacing_mm": 0,
        "line_height": 1.2,
        "color": "#000000"
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }
    ctx.push_object(obj)
}
