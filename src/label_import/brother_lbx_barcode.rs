//! Brother LBX barcode object converter supporting all platform symbologies.
use super::brother_lbx_objects::{LbxContext, base_object, opt_pt_mm, parse_bool_flag};
use super::guard::{XmlNode, normalize_angle, round_mm};
use anyhow::Result;
use serde_json::json;

fn map_brother_symbology(n: &XmlNode, protocol: &str) -> Option<(&'static str, bool)> {
    match protocol {
        "CODE39" => Some(("CODE_39", false)),
        "ITF25" => Some(("ITF", false)),
        "UPCA" => Some(("UPC_A", false)),
        "UPCE" => Some(("UPC_E", false)),
        "EAN13" | "JAN13" => Some(("EAN_13", false)),
        "EAN8" | "JAN8" => Some(("EAN_8", false)),
        "CODABAR" | "NW7" => Some(("CODABAR", false)),
        "CODE128" => Some(("CODE_128", false)),
        "EAN128" | "GS1128" | "GS1-128" => Some(("GS1_128", false)),
        "CODE93" => Some(("CODE_93", false)),
        "TELEPEN" => Some(("TELEPEN", false)),
        "QRCODE" => {
            let model = n
                .object_field("barcode:qrcodeStyle")
                .and_then(|q| q.attr("model"))
                .unwrap_or("2");
            match model {
                "1" => Some(("QR_CODE_MODEL_1", true)),
                "MICRO" => Some(("MICRO_QR_CODE", true)),
                _ => Some(("QR_CODE", true)),
            }
        }
        "MICROQRCODE" => Some(("MICRO_QR_CODE", true)),
        "RMQRCODE" | "RMQR" => Some(("RMQR_CODE", true)),
        "MICROPDF417" => Some(("MICRO_PDF_417", true)),
        "PDF417" => {
            let model = n
                .object_field("barcode:pdf417Style")
                .and_then(|p| p.attr("model"))
                .unwrap_or("standard");
            if model == "micro" {
                Some(("MICRO_PDF_417", true))
            } else {
                Some(("PDF_417", true))
            }
        }
        "DATAMATRIX" => Some(("DATA_MATRIX", true)),
        "MAXICODE" => Some(("MAXICODE", true)),
        "AZTECCODE" => Some(("AZTEC", true)),
        "RSS" => {
            let model = n
                .object_field("barcode:rssStyle")
                .and_then(|r| r.attr("model"))
                .unwrap_or("RSS14Standard");
            let sym = match model {
                "RSS14Truncated" => "GS1_DATABAR_TRUNCATED",
                "RSS14Stacked" => "GS1_DATABAR_STACKED",
                "RSS14StackedOmini" | "RSS14StackedOmni" => "GS1_DATABAR_STACKED_OMNIDIRECTIONAL",
                "RSSLimited" => "GS1_DATABAR_LIMITED",
                "RSSExpanded" => "GS1_DATABAR_EXPANDED",
                "RSSExpandedStacked" => "GS1_DATABAR_EXPANDED_STACKED",
                _ => "GS1_DATABAR_OMNIDIRECTIONAL",
            };
            Some((sym, false))
        }
        _ => None,
    }
}

pub(crate) fn import_barcode(
    n: &XmlNode,
    group_id: Option<&str>,
    ctx: &mut LbxContext<'_>,
) -> Result<()> {
    let bstyle = n.object_field("barcode:barcodeStyle");
    let protocol = bstyle.and_then(|b| b.attr("protocol")).unwrap_or("CODE128");
    let data = n
        .object_field("pt:data")
        .map(|d| d.text.clone())
        .unwrap_or_default();

    let Some((symbology, is_2d)) = map_brother_symbology(n, protocol) else {
        // Degrade unsupported postal/composite symbologies to plain text preserving payload.
        let (mut obj, _) = base_object(n, "text", group_id, ctx)?;
        obj["text"] = json!(data.chars().take(10_000).collect::<String>());
        obj["font_family"] = json!("Consolas");
        obj["font_size_mm"] = json!(3.0);
        obj["bold"] = json!(false);
        obj["italic"] = json!(false);
        obj["underline"] = json!(false);
        obj["align"] = json!("center");
        obj["valign"] = json!("middle");
        obj["vertical"] = json!(false);
        obj["letter_spacing_mm"] = json!(0);
        obj["line_height"] = json!(1.2);
        obj["color"] = json!("#000000");
        ctx.warnings.insert("部分条码制式暂不支持，已转文字".into());
        return ctx.push_object(obj);
    };

    let (mut obj, _) = base_object(n, "barcode", group_id, ctx)?;
    let rot = obj["rotation"].as_f64().unwrap_or(0.0);
    let snapped = normalize_angle((rot / 90.0).round() * 90.0);
    if (rot - snapped).abs() > 0.01 {
        obj["rotation"] = json!(snapped);
        ctx.warnings.insert("条码已按直角方向对齐".into());
    }

    obj["symbology"] = json!(symbology);
    obj["text"] = json!(data);
    obj["size_mode"] = json!("mm");
    obj["scale"] = json!(3);
    obj["bar_height"] = json!(60);

    let min_narrow = if symbology == "MAXICODE" { 0.5 } else { 0.1 };
    let narrow_raw = match symbology {
        "QR_CODE" | "QR_CODE_MODEL_1" | "MICRO_QR_CODE" => n
            .object_field("barcode:qrcodeStyle")
            .and_then(|q| opt_pt_mm(q, "cellSize").ok().flatten()),
        "DATA_MATRIX" => n
            .object_field("barcode:datamatrixStyle")
            .and_then(|d| opt_pt_mm(d, "cellSize").ok().flatten()),
        "PDF_417" | "MICRO_PDF_417" => n
            .object_field("barcode:pdf417Style")
            .and_then(|p| opt_pt_mm(p, "width").ok().flatten()),
        _ => None,
    }
    .or_else(|| bstyle.and_then(|b| opt_pt_mm(b, "barWidth").ok().flatten()))
    .unwrap_or(0.35);
    obj["narrow_bar_mm"] = json!(round_mm(narrow_raw.clamp(min_narrow, 25.0)));

    if is_2d {
        obj["include_text"] = json!(false);
    } else {
        let h_mm = obj["height_mm"].as_f64().unwrap_or(10.0).clamp(1.0, 1000.0);
        obj["bar_height_mm"] = json!(round_mm(h_mm));
        obj["include_text"] = json!(parse_bool_flag(
            bstyle.and_then(|b| b.attr("humanReadable"))
        ));
    }

    if let Some(bs) = bstyle {
        if matches!(symbology, "CODE_39" | "ITF" | "CODABAR") {
            obj["check_digit"] = json!(parse_bool_flag(bs.attr("checkDigit")));
            if let Some(ratio) = bs.attr("barRatio") {
                let mapped = match ratio {
                    "1:2" => Some(2.0),
                    "1:2.5" => Some(2.5),
                    "1:3" => Some(3.0),
                    _ => None,
                };
                if let Some(r) = mapped {
                    obj["wide_ratio"] = json!(r);
                }
            }
        }
        if symbology == "CODABAR"
            && let Some(guard) = bs.attr("startstopCode")
            && guard.len() == 1
            && matches!(
                guard.to_ascii_uppercase().as_str(),
                "A" | "B" | "C" | "D" | "T" | "N" | "*" | "E"
            )
        {
            let up = guard.to_ascii_uppercase();
            obj["nw7_start_code"] = json!(up);
            obj["nw7_stop_code"] = json!(up);
        }
    }

    match symbology {
        "QR_CODE" | "QR_CODE_MODEL_1" | "MICRO_QR_CODE" => {
            if let Some(qs) = n.object_field("barcode:qrcodeStyle") {
                let ec = match qs.attr("eccLevel").unwrap_or("") {
                    "7%" => Some("L"),
                    "15%" => Some("M"),
                    "25%" => Some("Q"),
                    "30%" => Some("H"),
                    _ => None,
                };
                let max_ver = match symbology {
                    "MICRO_QR_CODE" => 4,
                    "QR_CODE_MODEL_1" => 14,
                    _ => 40,
                };
                let ver = qs
                    .attr("version")
                    .and_then(|v| v.parse::<i64>().ok())
                    .filter(|v| (1..=max_ver).contains(v));
                if let Some(v) = ver {
                    obj["qr_version"] = json!(v);
                }
                if let Some(level) = ec {
                    let valid_micro = symbology != "MICRO_QR_CODE"
                        || (level != "H"
                            && ver != Some(1)
                            && !(level == "Q" && ver.is_some_and(|v| v < 4)));
                    if valid_micro {
                        obj["qr_ec_level"] = json!(level);
                    }
                }
                if symbology == "QR_CODE"
                    && let Some(cs) = match qs.attr("mbcs").unwrap_or("") {
                        "932" => Some("Shift_JIS"),
                        "936" => Some("GBK"),
                        "65001" => Some("UTF-8"),
                        _ => None,
                    }
                {
                    obj["charset"] = json!(cs);
                }
            }
        }
        "DATA_MATRIX" => {
            if let Some(ds) = n.object_field("barcode:datamatrixStyle") {
                obj["dm_shape"] = json!(match ds.attr("model").unwrap_or("") {
                    "square" => "square",
                    "rectangular" => "rectangle",
                    _ => "auto",
                });
            }
        }
        "PDF_417" | "MICRO_PDF_417" => {
            if let Some(ps) = n.object_field("barcode:pdf417Style") {
                let max_c = if symbology == "MICRO_PDF_417" { 4 } else { 30 };
                let (min_r, max_r) = if symbology == "MICRO_PDF_417" {
                    (4, 44)
                } else {
                    (3, 90)
                };
                let cols = ps
                    .attr("column")
                    .and_then(|v| v.parse::<i64>().ok())
                    .filter(|c| (1..=max_c).contains(c));
                let rows = ps
                    .attr("row")
                    .and_then(|v| v.parse::<i64>().ok())
                    .filter(|r| (min_r..=max_r).contains(r));
                let product_ok = match (cols, rows) {
                    (Some(c), Some(r)) if symbology == "PDF_417" => c * r <= 928,
                    _ => true,
                };
                if product_ok {
                    if let Some(c) = cols {
                        obj["pdf417_cols"] = json!(c);
                    }
                    if let Some(r) = rows {
                        obj["pdf417_rows"] = json!(r);
                    }
                }
                if symbology == "PDF_417" {
                    if let Some(ec) = ps
                        .attr("eccLevel")
                        .and_then(|v| v.parse::<i64>().ok())
                        .filter(|e| (0..=8).contains(e))
                    {
                        obj["pdf417_ec_level"] = json!(ec);
                    }
                    obj["pdf417_compact"] = json!(ps.attr("model") == Some("truncate"));
                }
            }
        }
        "MAXICODE" => {
            if let Some(ms) = n.object_field("barcode:maxicodeStyle")
                && let Some(m) = ms
                    .attr("model")
                    .and_then(|v| v.parse::<i64>().ok())
                    .filter(|m| (2..=5).contains(m))
            {
                obj["maxicode_mode"] = json!(m);
            }
        }
        s if s.starts_with("GS1_DATABAR_") => {
            if let Some(rs) = n.object_field("barcode:rssStyle") {
                obj["prepend_ai01"] = json!(parse_bool_flag(rs.attr("autoAdd01")));
                if s == "GS1_DATABAR_EXPANDED_STACKED"
                    && let Some(seg) = rs
                        .attr("segments")
                        .and_then(|v| v.parse::<i64>().ok())
                        .filter(|v| (2..=20).contains(v) && v % 2 == 0)
                {
                    obj["stacked_segments"] = json!(seg);
                }
            }
            obj["check_digit"] = json!(true);
        }
        _ => {}
    }

    ctx.push_object(obj)
}
