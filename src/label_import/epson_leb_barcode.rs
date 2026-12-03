//! Epson `.leb` / `.lea` barcode payload parser and platform symbology mapper.
use super::{
    epson_leb::{LebContext, LebReader},
    epson_leb_objects::{RectGeom, parse_num_link_block, parse_rect_geom},
    guard::{normalize_angle, round_mm},
};
use anyhow::Result;
use serde_json::json;

pub(crate) struct RawEpsonBarcode {
    pub(crate) sym_id: u32,
    pub(crate) data: String,
    pub(crate) bar_height_cm_str: String,
    pub(crate) narrow_bar_mm_str: String,
    pub(crate) include_text_raw: u32,
    pub(crate) check_digit_raw: u32,
    pub(crate) wide_ratio_str: String,
    pub(crate) qr_model_raw: u32,
    pub(crate) qr_ec_raw: u32,
}

fn skip_barcode_tail(r: &mut LebReader<'_>, doc_ver: u32, sym_id: u32) -> Result<(u32, u32)> {
    let _ = r.read_u32()?; // u60
    let _ = r.read_u32()?; // ua4
    let _ = r.read_f64()?; // fa8
    r.skip(if doc_ver >= 6 { 0x40 } else { 0x20 })?;
    let _ = r.read_u32()?; // ub0
    if sym_id == 3 {
        r.skip(0x204)?;
    }
    let qr_model_raw = r.read_u32()?;
    let _ = r.read_u32()?;
    let qr_ec_raw = r.read_u32()?;
    let _ = r.read_u32()?;
    if doc_ver >= 3 {
        r.skip(8)?;
    }
    if doc_ver >= 4 {
        r.skip(0x118)?;
        let _ = r.read_u32()?;
        let _ = r.read_cstring()?;
        let _ = r.read_cstring()?;
        let _ = r.read_cstring()?;
        r.skip(0x1530)?;
        r.skip(7 * 4)?;
        r.skip(0x185c)?;
        r.skip(3 * 4)?;
    }
    Ok((qr_model_raw, qr_ec_raw))
}

/// Parses a standalone `CLw707BarcodeParts` object stream.
pub(crate) fn parse_standalone_barcode(
    r: &mut LebReader<'_>,
    doc_ver: u32,
) -> Result<(RectGeom, RawEpsonBarcode)> {
    let geom = parse_rect_geom(r, doc_ver)?;
    r.skip(8)?;
    let sym_id = r.read_u32()?;
    let _u54 = r.read_u32()?;
    let include_text_raw = r.read_u32()?;
    let data = r.read_cstring()?;
    let bar_height_cm_str = r.read_cstring()?;
    let narrow_bar_mm_str = r.read_cstring()?;
    let check_digit_raw = r.read_u32()?;
    let wide_ratio_str = r.read_cstring()?;
    let (qr_model_raw, qr_ec_raw) = skip_barcode_tail(r, doc_ver, sym_id)?;
    if doc_ver >= 13 {
        r.skip(8)?;
    }
    if doc_ver >= 8 {
        parse_num_link_block(r)?;
    }
    Ok((
        geom,
        RawEpsonBarcode {
            sym_id,
            data,
            bar_height_cm_str,
            narrow_bar_mm_str,
            include_text_raw,
            check_digit_raw,
            wide_ratio_str,
            qr_model_raw,
            qr_ec_raw,
        },
    ))
}

/// Parses the embedded barcode payload inside `CLw707FrameParts`.
pub(crate) fn parse_frame_barcode(r: &mut LebReader<'_>, doc_ver: u32) -> Result<RawEpsonBarcode> {
    r.skip(8)?;
    let sym_id = r.read_u32()?;
    let data = r.read_cstring()?;
    let bar_height_cm_str = r.read_cstring()?;
    let narrow_bar_mm_str = r.read_cstring()?;
    let _u54 = r.read_u32()?;
    let include_text_raw = r.read_u32()?;
    let check_digit_raw = r.read_u32()?;
    let wide_ratio_str = r.read_cstring()?;
    let (qr_model_raw, qr_ec_raw) = skip_barcode_tail(r, doc_ver, sym_id)?;
    if doc_ver >= 8 {
        let _ = r.read_u32()?;
    }
    if doc_ver >= 13 {
        r.skip(8)?;
    }
    Ok(RawEpsonBarcode {
        sym_id,
        data,
        bar_height_cm_str,
        narrow_bar_mm_str,
        include_text_raw,
        check_digit_raw,
        wide_ratio_str,
        qr_model_raw,
        qr_ec_raw,
    })
}

fn map_epson_symbology(sym_id: u32, qr_model_raw: u32) -> Option<(&'static str, bool)> {
    match sym_id {
        0 => Some(("EAN_8", false)),
        1 => Some(("EAN_13", false)),
        2 => Some(("CODE_39", false)),
        3 => Some(("CODE_128", false)),
        4 => Some(("UPC_A", false)),
        5 => Some(("UPC_E", false)),
        6 => Some(("CODABAR", false)),
        7 => Some(("ITF", false)),
        9 => Some(("GS1_128", false)),
        100 => {
            if qr_model_raw == 0 {
                Some(("QR_CODE_MODEL_1", true))
            } else {
                Some(("QR_CODE", true))
            }
        }
        101 => Some(("MICRO_QR_CODE", true)),
        102 => Some(("RMQR_CODE", true)),
        201 => Some(("GS1_DATABAR_OMNIDIRECTIONAL", false)),
        202 => Some(("GS1_DATABAR_TRUNCATED", false)),
        203 => Some(("GS1_DATABAR_STACKED", false)),
        204 => Some(("GS1_DATABAR_STACKED_OMNIDIRECTIONAL", false)),
        205 => Some(("GS1_DATABAR_LIMITED", false)),
        206 => Some(("GS1_DATABAR_EXPANDED", false)),
        207 => Some(("GS1_DATABAR_EXPANDED_STACKED", false)),
        300 => Some(("MAXICODE", true)),
        400 => Some(("PDF_417", true)),
        500 => Some(("DATA_MATRIX", true)),
        _ => None,
    }
}

fn snap_wide_ratio(raw: &str) -> Option<f64> {
    let v = raw.trim().parse::<f64>().ok()?;
    if !v.is_finite() {
        return None;
    }
    if (v - 2.0).abs() < 0.25 {
        Some(2.0)
    } else if (v - 2.5).abs() < 0.25 {
        Some(2.5)
    } else if (v - 3.0).abs() < 0.25 {
        Some(3.0)
    } else {
        None
    }
}

pub(crate) fn emit_barcode_object(
    geom: &RectGeom,
    bc: &RawEpsonBarcode,
    fallback_data: &str,
    group_id: Option<&str>,
    ctx: &mut LebContext,
) -> Result<()> {
    let data = if !bc.data.is_empty() {
        bc.data.as_str()
    } else {
        fallback_data
    };
    let (x_mm, y_mm, width_mm, height_mm) = geom.box_mm(ctx);
    let rot = normalize_angle(geom.angle_deg);

    let Some((symbology, is_2d)) = map_epson_symbology(bc.sym_id, bc.qr_model_raw) else {
        let mut obj = json!({
            "id": ctx.next_obj_id("bc-text"),
            "type": "text",
            "x_mm": round_mm(x_mm),
            "y_mm": round_mm(y_mm),
            "width_mm": round_mm(width_mm),
            "height_mm": round_mm(height_mm),
            "rotation": round_mm(rot),
            "locked": geom.locked,
            "hidden": false,
            "text": data.chars().take(10_000).collect::<String>(),
            "font_family": "Consolas",
            "font_size_mm": round_mm((height_mm * 0.6).clamp(1.0, 200.0)),
            "bold": false,
            "italic": false,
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
        ctx.warnings.insert("部分条码制式暂不支持，已转文字".into());
        return ctx.push_object(obj);
    };

    let snapped = normalize_angle((rot / 90.0).round() * 90.0);
    if (rot - snapped).abs() > 0.01 {
        ctx.warnings.insert("条码已按直角方向对齐".into());
    }

    let min_narrow = if symbology == "MAXICODE" { 0.5 } else { 0.1 };
    let narrow_raw = bc
        .narrow_bar_mm_str
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| ctx.scale_len(v))
        .unwrap_or(0.35);

    let mut obj = json!({
        "id": ctx.next_obj_id("bc"),
        "type": "barcode",
        "x_mm": round_mm(x_mm),
        "y_mm": round_mm(y_mm),
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "rotation": round_mm(snapped),
        "locked": geom.locked,
        "hidden": false,
        "symbology": symbology,
        "text": data.chars().take(10_000).collect::<String>(),
        "size_mode": "mm",
        "scale": 3,
        "bar_height": 60,
        "narrow_bar_mm": round_mm(narrow_raw.clamp(min_narrow, 25.0))
    });
    if let Some(gid) = group_id {
        obj["group_id"] = json!(gid);
    }

    if is_2d {
        obj["include_text"] = json!(false);
    } else {
        let bar_h_mm = bc
            .bar_height_cm_str
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|cm| ctx.scale_len(cm * 10.0))
            .unwrap_or(height_mm);
        obj["bar_height_mm"] = json!(round_mm(bar_h_mm.clamp(1.0, 1000.0)));
        obj["include_text"] = json!(bc.include_text_raw != 0);
    }

    if matches!(symbology, "CODE_39" | "ITF" | "CODABAR") {
        obj["check_digit"] = json!(bc.check_digit_raw != 0);
        if let Some(r) = snap_wide_ratio(&bc.wide_ratio_str) {
            obj["wide_ratio"] = json!(r);
        }
    } else if symbology.starts_with("GS1_DATABAR_") {
        obj["check_digit"] = json!(true);
    }

    if matches!(
        symbology,
        "QR_CODE" | "QR_CODE_MODEL_1" | "MICRO_QR_CODE" | "RMQR_CODE"
    ) {
        let ec = match bc.qr_ec_raw {
            1 => Some("L"),
            2 => Some("M"),
            3 => Some("Q"),
            4 => Some("H"),
            _ => None,
        };
        if let Some(level) = ec {
            let valid = match symbology {
                "RMQR_CODE" => matches!(level, "M" | "H"),
                "MICRO_QR_CODE" => matches!(level, "L" | "M" | "Q"),
                _ => true,
            };
            if valid {
                obj["qr_ec_level"] = json!(level);
            }
        }
    }

    ctx.push_object(obj)
}
