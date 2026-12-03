//! Epson equipment-layout plist XML importer (Version 2.3 / LayoutKind 1).
//! Rejects external DTDs, custom entities, and processing instructions,
//! and converts the percentage-based frame tree into an editable platform document.
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, XmlVersion, events::Event};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

const APPLE_DTD: &str = "plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\"";
const MAX_OBJECTS: usize = 200;

#[derive(Default)]
struct Node {
    name: String,
    text: String,
    children: Vec<Node>,
}

/// Parses a verified Epson equipment-layout plist and converts page 1 into an editable document.
/// No DTD, URL, filesystem path, script, or external entity is ever resolved.
pub fn import_xml(bytes: &[u8]) -> Result<Value> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= 2 * 1024 * 1024,
        "布局文件须在 2 MB 以内"
    );
    let text = std::str::from_utf8(bytes).context("布局文件编码无效")?;
    let root = parse_plist(text)?;
    let object = root.as_object().context("布局文件格式无效")?;
    ensure!(
        root.get("Version").and_then(Value::as_str) == Some("2.3")
            && root.get("LayoutKind").and_then(Value::as_i64) == Some(1),
        "暂不支持此版本的爱普生布局文件"
    );
    let layout = root
        .get("LWLayoutTemplate")
        .and_then(Value::as_object)
        .context("布局文件缺少必要内容")?;
    let pages = root
        .get("LWPages")
        .and_then(Value::as_array)
        .context("布局文件缺少必要内容")?;
    ensure!(!pages.is_empty() && pages.len() <= 100, "布局须为 1–100 张");

    let mut warnings = BTreeSet::new();
    let mut unknown = BTreeSet::new();
    for key in object.keys() {
        if !["Version", "LayoutKind", "LWPages", "LWLayoutTemplate"].contains(&key.as_str()) {
            unknown.insert(key.clone());
        }
    }

    let mut bindings = Vec::new();
    let mut page0_contents: BTreeMap<String, String> = BTreeMap::new();
    for (page_index, page) in pages.iter().enumerate() {
        let items = page
            .get("LWContentArray")
            .and_then(Value::as_array)
            .context("布局内容无效")?;
        ensure!(items.len() <= 500, "单张内容超过 500 项");
        let mut ids = BTreeSet::new();
        for item in items {
            let id = item
                .get("LWContentID")
                .and_then(Value::as_str)
                .context("布局内容编号无效")?;
            let content = item
                .get("LWContent")
                .and_then(Value::as_str)
                .context("布局内容无效")?;
            ensure!(
                !id.is_empty() && id.len() <= 256 && ids.insert(id),
                "布局内容编号无效"
            );
            if page_index == 0 {
                page0_contents.insert(id.to_owned(), content.to_owned());
            }
            bindings.push(json!({"page": page_index + 1, "LWContentID": id, "LWContent": content}));
            if let Some(item_obj) = item.as_object() {
                for key in item_obj.keys() {
                    if !["LWContentID", "LWContent"].contains(&key.as_str()) {
                        unknown.insert(key.clone());
                    }
                }
            }
        }
    }

    inspect_frame(&Value::Object(layout.clone()), &mut unknown, 0)?;

    let height_mm = layout
        .get("LWTapeMinimumWidth")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .or_else(|| v.as_f64())
        })
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(24.0)
        .clamp(1.0, 1000.0);
    let width_mm = layout
        .get("LWLengthMM")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(60.0)
        .clamp(1.0, 1000.0);
    let auto_len = layout
        .get("LWTapeLengthAuto")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let raw_margin: f64 = match layout.get("LWMargins").and_then(Value::as_str) {
        Some("LWMarginsMinimum") => 1.5,
        Some("LWMarginsStandard") => 3.0,
        _ => 2.0,
    };
    let margin = raw_margin.min((width_mm.min(height_mm) * 0.25).max(0.0));

    let mut ctx = LayoutBuildCtx {
        contents: &page0_contents,
        objects: Vec::new(),
        warnings: &mut warnings,
        next_id: 0,
    };
    build_frame(
        layout,
        margin,
        margin,
        (width_mm - margin * 2.0).max(1.0),
        (height_mm - margin * 2.0).max(1.0),
        &mut ctx,
        0,
    )?;

    let objects = ctx.objects;

    if auto_len {
        warnings.insert("已按默认尺寸导入，请核对".into());
    }
    if pages.len() > 1 {
        warnings.insert("文件含多张，仅导入首张".into());
    }
    if !unknown.is_empty() {
        warnings.insert("部分布局属性未识别，已忽略".into());
    }

    let m = round_mm(margin);
    let document = json!({
        "schema_version": 1, "width_mm": round_mm(width_mm), "height_mm": round_mm(height_mm),
        "dpi": 360, "type_id": "", "orientation": "landscape",
        "length_mode": if auto_len { "auto" } else { "fixed" },
        "margins_mm": {"top": m, "right": m, "bottom": m, "left": m},
        "margin_uniform": true, "objects": objects, "image_settings": {},
        "mirror_output": false, "table_groups": []
    });
    crate::editor_store::validate_resource(crate::editor_store::ResourceKind::Template, &document)?;

    let warning_list: Vec<String> = warnings.into_iter().collect();
    Ok(json!({
        "format": "epson_layout_xml", "editable": true, "supported": true,
        "document": document, "identification": "observed_plist_profile",
        "warnings": warning_list,
        "metadata": {
            "Version": root["Version"], "LayoutKind": root["LayoutKind"],
            "LWLayoutTemplate": root["LWLayoutTemplate"], "LWPages": pages,
            "content_bindings": bindings
        }
    }))
}

struct LayoutBuildCtx<'a> {
    contents: &'a BTreeMap<String, String>,
    objects: Vec<Value>,
    warnings: &'a mut BTreeSet<String>,
    next_id: usize,
}

impl LayoutBuildCtx<'_> {
    fn next_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("lw-{prefix}-{}", self.next_id)
    }
    fn push(&mut self, obj: Value) -> Result<()> {
        ensure!(self.objects.len() < MAX_OBJECTS, "单个标签最多 200 个对象");
        self.objects.push(obj);
        Ok(())
    }
}

fn round_mm(v: f64) -> f64 {
    let r = (v * 10_000.0).round() / 10_000.0;
    if r == 0.0 { 0.0 } else { r }
}

fn line_thickness_mm(frame: &Map<String, Value>) -> f64 {
    match frame.get("LWLineThickness").and_then(Value::as_str) {
        Some("LWLineThicknessThin") => 0.25,
        Some("LWLineThicknessBold") => 0.7,
        _ => 0.4,
    }
}

fn line_style_id(frame: &Map<String, Value>) -> &'static str {
    match frame.get("LWLineStyle").and_then(Value::as_str) {
        Some("LWLineStyleDash" | "LWLineStyleDashed") => "dash",
        Some("LWLineStyleDot" | "LWLineStyleDotted") => "dot",
        Some("LWLineStyleDashDot") => "dash_dot",
        Some("LWLineStyleDouble") => "double",
        _ => "solid",
    }
}

fn emit_border_and_bg(
    frame: &Map<String, Value>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    reverse: bool,
    ctx: &mut LayoutBuildCtx<'_>,
) -> Result<()> {
    let border = frame
        .get("LWBorderType")
        .and_then(Value::as_str)
        .unwrap_or("LWBorderTypeNone");
    let stroke_mm = line_thickness_mm(frame);
    let ls = line_style_id(frame);

    if reverse {
        let has_sq = border == "LWBorderTypeSquare";
        let id = ctx.next_id("bg");
        let obj = json!({
            "id": id, "type": "rect", "x_mm": round_mm(x), "y_mm": round_mm(y),
            "width_mm": round_mm(w.max(0.2)), "height_mm": round_mm(h.max(0.2)),
            "rotation": 0.0, "locked": false, "hidden": false,
            "stroke": if has_sq { "#000000" } else { "transparent" },
            "stroke_mm": stroke_mm, "line_style": ls,
            "fill": "#000000", "fill_pattern": "solid", "radius_mm": 0.0
        });
        ctx.push(obj)?;
        if has_sq {
            return Ok(());
        }
    }

    match border {
        "LWBorderTypeSquare" => {
            let id = ctx.next_id("box");
            let obj = json!({
                "id": id, "type": "rect", "x_mm": round_mm(x), "y_mm": round_mm(y),
                "width_mm": round_mm(w.max(0.2)), "height_mm": round_mm(h.max(0.2)),
                "rotation": 0.0, "locked": false, "hidden": false,
                "stroke": "#000000", "stroke_mm": stroke_mm, "line_style": ls,
                "fill": "none", "fill_pattern": "none", "radius_mm": 0.0
            });
            ctx.push(obj)?;
        }
        "LWBorderTypeBottom" | "LWBorderTypeTop" => {
            let ly = if border == "LWBorderTypeBottom" {
                y + h
            } else {
                y
            };
            let lh = stroke_mm.max(0.6);
            let id = ctx.next_id("rule");
            let obj = json!({
                "id": id, "type": "line", "x_mm": round_mm(x), "y_mm": round_mm(ly - lh * 0.5),
                "width_mm": round_mm(w.max(0.2)), "height_mm": round_mm(lh),
                "rotation": 0.0, "locked": false, "hidden": false,
                "stroke": "#000000", "fill": "none", "fill_pattern": "none",
                "stroke_mm": stroke_mm, "line_style": ls,
                "line_start_cap": "none", "line_end_cap": "none",
                "cap_angle": 30.0, "cap_length_mm": 2.0
            });
            ctx.push(obj)?;
        }
        _ => {}
    }
    Ok(())
}

fn map_plist_barcode_type(raw: &str) -> Option<&'static str> {
    match raw {
        "LWBarcodeTypeCODE128" => Some("CODE_128"),
        "LWBarcodeTypeCODE39" => Some("CODE_39"),
        "LWBarcodeTypeEAN13" | "LWBarcodeTypeJAN13" => Some("EAN_13"),
        "LWBarcodeTypeEAN8" | "LWBarcodeTypeJAN8" => Some("EAN_8"),
        "LWBarcodeTypeUPCA" => Some("UPC_A"),
        "LWBarcodeTypeUPCE" => Some("UPC_E"),
        "LWBarcodeTypeITF" => Some("ITF"),
        "LWBarcodeTypeNW7" | "LWBarcodeTypeCODABAR" => Some("CODABAR"),
        "LWBarcodeTypeGS1128" | "LWBarcodeTypeEAN128" => Some("GS1_128"),
        _ => None,
    }
}

fn build_frame(
    frame: &Map<String, Value>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    ctx: &mut LayoutBuildCtx<'_>,
    depth: usize,
) -> Result<()> {
    ensure!(depth <= 24, "布局文件嵌套过深");
    let content_type = frame
        .get("LWContentType")
        .and_then(Value::as_str)
        .unwrap_or("LWContentTypeFrame");
    let reverse = frame.get("LWBackgroundPattern").and_then(Value::as_str)
        == Some("LWBackgroundPatternReverse");

    emit_border_and_bg(frame, x, y, w, h, reverse, ctx)?;

    match content_type {
        "LWContentTypeFrame" => {
            let Some(children) = frame.get("LWFrames").and_then(Value::as_array) else {
                return Ok(());
            };
            if children.is_empty() {
                return Ok(());
            }
            let horizontal = frame.get("LWLayoutDirection").and_then(Value::as_str)
                == Some("LWLayoutDirectionHorizontal");
            let size_key = if horizontal {
                "LWContentWidth"
            } else {
                "LWContentHeight"
            };
            let weights: Vec<f64> = children
                .iter()
                .map(|c| {
                    c.get(size_key)
                        .and_then(Value::as_f64)
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .unwrap_or(100.0 / children.len() as f64)
                })
                .collect();
            let total_w: f64 = weights.iter().sum::<f64>().max(1.0);
            let mut cursor = if horizontal { x } else { y };
            for (child, weight) in children.iter().zip(weights) {
                let Some(child_map) = child.as_object() else {
                    continue;
                };
                let frac = weight / total_w;
                if horizontal {
                    let cw = (w * frac).max(0.2);
                    build_frame(child_map, cursor, y, cw, h, ctx, depth + 1)?;
                    cursor += cw;
                } else {
                    let ch = (h * frac).max(0.2);
                    build_frame(child_map, x, cursor, w, ch, ctx, depth + 1)?;
                    cursor += ch;
                }
            }
        }
        "LWContentTypeString" => {
            let cid = frame
                .get("LWContentID")
                .and_then(Value::as_str)
                .unwrap_or("");
            let text = ctx.contents.get(cid).cloned().unwrap_or_default();
            let pad = (w.min(h) * 0.08).min(0.8);
            let (tw, th) = ((w - pad * 2.0).max(0.2), (h - pad * 2.0).max(0.2));
            let align = match frame.get("LWTextAlignment").and_then(Value::as_str) {
                Some("LWTextAlignmentCenter") => "center",
                Some("LWTextAlignmentRight") => "right",
                _ => "left",
            };
            let bold = frame
                .get("LWFontBold")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let factor = match frame.get("LWFontSize").and_then(Value::as_str) {
                Some("LWFontSizeSmall") => 0.45,
                Some("LWFontSizeStandard" | "LWFontSizeMedium") => 0.6,
                _ => 0.72,
            };
            let id = ctx.next_id("txt");
            let obj = json!({
                "id": id, "type": "text", "x_mm": round_mm(x + pad), "y_mm": round_mm(y + pad),
                "width_mm": round_mm(tw), "height_mm": round_mm(th), "rotation": 0.0,
                "locked": false, "hidden": false,
                "text": text.chars().take(10_000).collect::<String>(),
                "font_family": "Microsoft YaHei",
                "font_size_mm": round_mm((th * factor).clamp(1.0, 200.0)),
                "bold": bold, "italic": false, "underline": false,
                "align": align, "valign": "middle", "vertical": false,
                "text_box_mode": "fixed_frame", "fix_frame_size": true,
                "letter_spacing_mm": 0, "line_height": 1.2,
                "color": if reverse { "#ffffff" } else { "#000000" }
            });
            ctx.push(obj)?;
        }
        "LWContentTypeBarcode" => {
            let cid = frame
                .get("LWContentID")
                .and_then(Value::as_str)
                .unwrap_or("");
            let data = ctx.contents.get(cid).cloned().unwrap_or_default();
            let raw_type = frame
                .get("LWBarcodeType")
                .and_then(Value::as_str)
                .unwrap_or("LWBarcodeTypeCODE128");
            let pad = (w.min(h) * 0.06).min(0.6);
            let (bw, bh) = ((w - pad * 2.0).max(0.2), (h - pad * 2.0).max(0.2));
            let Some(symbology) = map_plist_barcode_type(raw_type) else {
                ctx.warnings.insert("部分条码制式暂不支持，已转文字".into());
                let id = ctx.next_id("bc-txt");
                let obj = json!({
                    "id": id, "type": "text", "x_mm": round_mm(x + pad), "y_mm": round_mm(y + pad),
                    "width_mm": round_mm(bw), "height_mm": round_mm(bh), "rotation": 0.0,
                    "locked": false, "hidden": false, "text": data,
                    "font_family": "Consolas", "font_size_mm": round_mm((bh * 0.5).clamp(1.0, 200.0)),
                    "align": "center", "valign": "middle", "color": "#000000"
                });
                return ctx.push(obj);
            };
            let narrow_mm = match frame.get("LWBarcodeWidth").and_then(Value::as_str) {
                Some("LWBarcodeWidthNarrow") => 0.25,
                Some("LWBarcodeWidthWide") => 0.5,
                _ => 0.35,
            };
            let id = ctx.next_id("bc");
            let mut obj = json!({
                "id": id, "type": "barcode", "x_mm": round_mm(x + pad), "y_mm": round_mm(y + pad),
                "width_mm": round_mm(bw), "height_mm": round_mm(bh), "rotation": 0.0,
                "locked": false, "hidden": false, "symbology": symbology, "text": data,
                "size_mode": "mm", "scale": 3, "bar_height": 60, "narrow_bar_mm": narrow_mm,
                "bar_height_mm": round_mm(bh.clamp(1.0, 1000.0)),
                "include_text": frame.get("LWBarcodeShowText").and_then(Value::as_bool).unwrap_or(false)
            });
            if matches!(symbology, "CODE_39" | "ITF" | "CODABAR") {
                obj["check_digit"] = json!(
                    frame
                        .get("LWBarcodeCheckDigit")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                );
                obj["wide_ratio"] =
                    json!(match frame.get("LWBarcodeRatio").and_then(Value::as_str) {
                        Some("LWBarcodeRatioNarrow") => 2.0,
                        Some("LWBarcodeRatioWide") => 3.0,
                        _ => 2.5,
                    });
            }
            ctx.push(obj)?;
        }
        "LWContentTypeQRCode" => {
            let cid = frame
                .get("LWContentID")
                .and_then(Value::as_str)
                .unwrap_or("");
            let data = ctx.contents.get(cid).cloned().unwrap_or_default();
            let side = w.min(h);
            let pad = (side * 0.08).min(0.8);
            let qs = (side - pad * 2.0).max(0.2);
            let charset = match frame.get("LWQREncodeType").and_then(Value::as_str) {
                Some("LWQREncodeTypeShiftJIS") => "Shift_JIS",
                _ => "UTF-8",
            };
            let id = ctx.next_id("qr");
            let obj = json!({
                "id": id, "type": "barcode",
                "x_mm": round_mm(x + (w - qs) * 0.5), "y_mm": round_mm(y + (h - qs) * 0.5),
                "width_mm": round_mm(qs), "height_mm": round_mm(qs), "rotation": 0.0,
                "locked": false, "hidden": false, "symbology": "QR_CODE", "text": data,
                "size_mode": "mm", "scale": 3, "bar_height": 60,
                "narrow_bar_mm": round_mm((qs / 37.0).clamp(0.15, 2.0)),
                "include_text": false, "charset": charset
            });
            ctx.push(obj)?;
        }
        _ => {
            ctx.warnings.insert("部分布局属性未识别，已忽略".into());
        }
    }
    Ok(())
}

fn inspect_frame(value: &Value, unknown: &mut BTreeSet<String>, depth: usize) -> Result<()> {
    ensure!(depth <= 24, "布局文件嵌套过深");
    let frame = value.as_object().context("布局文件结构无效")?;
    const KEYS: &[&str] = &[
        "LWTapeMinimumWidth",
        "LWTapeLengthAuto",
        "LWLengthMM",
        "LWMargins",
        "LWContentType",
        "LWLayoutDirection",
        "LWFrameSizeMode",
        "LWBorderType",
        "LWLineStyle",
        "LWLineThickness",
        "LWFrames",
        "LWContentHeight",
        "LWContentWidth",
        "LWContentID",
        "LWFontSize",
        "LWTextAlignment",
        "LWLineBreakMode",
        "LWFontBold",
        "LWBackgroundPattern",
        "LWBarcodeType",
        "LWBarcodeCheckDigit",
        "LWBarcodeShowText",
        "LWBarcodeWidth",
        "LWBarcodeRatio",
        "LWQREncodeType",
    ];
    for key in frame.keys() {
        if !KEYS.contains(&key.as_str()) {
            unknown.insert(key.clone());
        }
    }
    if let Some(children) = frame.get("LWFrames") {
        let children = children.as_array().context("布局文件结构无效")?;
        ensure!(children.len() <= 500, "布局子框数量超过 500");
        for child in children {
            inspect_frame(child, unknown, depth + 1)?;
        }
    }
    Ok(())
}

fn parse_plist(text: &str) -> Result<Value> {
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}'));
    reader.config_mut().expand_empty_elements = true;
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut dtd_seen = false;
    let mut version = XmlVersion::default();
    let mut nodes = 0usize;
    loop {
        match reader.read_event().context("布局文件格式损坏")? {
            Event::Decl(declaration) => {
                ensure!(stack.is_empty() && root.is_none(), "布局文件格式损坏");
                version = declaration.xml_version()?;
            }
            Event::DocType(dtd) => {
                ensure!(
                    !dtd_seen && stack.is_empty() && root.is_none(),
                    "布局文件格式损坏"
                );
                let normalized = dtd
                    .as_ref()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                ensure!(normalized == APPLE_DTD, "布局文件含不支持的内容结构");
                dtd_seen = true; // Recognized text only: never fetch or evaluate it.
            }
            Event::Start(element) => {
                nodes += 1;
                ensure!(nodes <= 5000 && stack.len() < 32, "布局文件结构超限");
                let name = element.name().as_ref().to_owned();
                ensure!(
                    [
                        "plist", "dict", "array", "key", "string", "integer", "true", "false"
                    ]
                    .contains(&name.as_str()),
                    "布局文件含不支持的内容"
                );
                for attribute in element.attributes() {
                    let attribute = attribute?;
                    ensure!(
                        name == "plist"
                            && attribute.key.as_ref() == "version"
                            && attribute.normalized_value(version)? == "1.0",
                        "布局文件含不支持的属性"
                    );
                }
                stack.push(Node {
                    name,
                    ..Node::default()
                });
            }
            Event::Text(content) => append_text(&mut stack, &content.xml_content(version))?,
            Event::CData(content) => append_text(&mut stack, &content.xml_content(version))?,
            Event::GeneralRef(reference) => {
                let value = if let Some(character) = reference.resolve_char_ref()? {
                    character.to_string()
                } else {
                    quick_xml::escape::resolve_predefined_entity(reference.as_ref())
                        .context("布局文件含不支持的内容")?
                        .to_owned()
                };
                append_text(&mut stack, &value)?;
            }
            Event::End(element) => {
                let node = stack.pop().context("布局文件格式损坏")?;
                ensure!(element.name().as_ref() == node.name, "布局文件格式损坏");
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    ensure!(root.is_none(), "布局文件格式损坏");
                    root = Some(node);
                }
            }
            Event::Comment(_) => {}
            Event::Eof => break,
            _ => bail!("布局文件含不支持的内容"),
        }
    }
    ensure!(stack.is_empty(), "布局文件格式损坏");
    let root = root.context("布局文件格式损坏")?;
    ensure!(
        root.name == "plist" && root.children.len() == 1 && root.text.trim().is_empty(),
        "布局文件格式无效"
    );
    node_value(root.children.into_iter().next().context("布局文件为空")?)
}

fn append_text(stack: &mut [Node], text: &str) -> Result<()> {
    if let Some(node) = stack.last_mut() {
        ensure!(
            node.text.len().saturating_add(text.len()) <= 32_768,
            "布局单项内容超过 32 KB"
        );
        node.text.push_str(text);
    } else {
        ensure!(text.trim().is_empty(), "布局文件格式损坏");
    }
    Ok(())
}

fn node_value(node: Node) -> Result<Value> {
    match node.name.as_str() {
        "dict" => {
            ensure!(
                node.text.trim().is_empty() && node.children.len().is_multiple_of(2),
                "布局文件格式损坏"
            );
            let mut result = Map::new();
            let mut children = node.children.into_iter();
            while let Some(key) = children.next() {
                ensure!(
                    key.name == "key"
                        && key.children.is_empty()
                        && !key.text.is_empty()
                        && key.text.len() <= 256,
                    "布局文件格式损坏"
                );
                let value = node_value(children.next().context("布局文件格式损坏")?)?;
                ensure!(
                    result.insert(key.text, value).is_none(),
                    "布局文件存在重复项"
                );
            }
            Ok(Value::Object(result))
        }
        "array" => {
            ensure!(node.text.trim().is_empty(), "布局文件格式损坏");
            Ok(Value::Array(
                node.children
                    .into_iter()
                    .map(node_value)
                    .collect::<Result<Vec<_>>>()?,
            ))
        }
        "string" | "integer" | "true" | "false" => {
            ensure!(node.children.is_empty(), "布局文件格式损坏");
            match node.name.as_str() {
                "string" => Ok(Value::String(node.text)),
                "integer" => Ok(Value::from(
                    node.text
                        .trim()
                        .parse::<i64>()
                        .context("布局文件数值无效")?,
                )),
                _ => {
                    ensure!(node.text.trim().is_empty(), "布局文件格式损坏");
                    Ok(Value::Bool(node.name == "true"))
                }
            }
        }
        _ => bail!("布局文件含不支持的内容"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(content: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><!DOCTYPE {APPLE_DTD}><plist version="1.0"><dict><key>Version</key><string>2.3</string><key>LayoutKind</key><integer>1</integer><key>LWPages</key><array><dict><key>LWContentArray</key><array><dict><key>LWContentID</key><string>DYNAMIC-CTID-0</string><key>LWContent</key><string>{content}</string></dict></array></dict></array><key>LWLayoutTemplate</key><dict><key>LWTapeMinimumWidth</key><string>24</string><key>LWTapeLengthAuto</key><true/><key>LWLengthMM</key><integer>65</integer><key>LWFrameSizeMode</key><string>LWFrameSizeModePercent</string><key>LWContentType</key><string>LWContentTypeFrame</string><key>LWFrames</key><array><dict><key>LWContentType</key><string>LWContentTypeString</string><key>LWContentID</key><string>DYNAMIC-CTID-0</string><key>LWContentHeight</key><integer>100</integer></dict></array></dict></dict></plist>"#
        )
    }
    #[test]
    fn recognized_profile_converts_to_editable_document_and_keeps_bindings() {
        let result = import_xml(sample("资产&amp;编号&#x31;").as_bytes()).unwrap();
        assert_eq!(result["format"], "epson_layout_xml");
        assert_eq!(result["editable"], true);
        assert_eq!(result["supported"], true);
        assert_eq!(result["document"]["width_mm"], 65.0);
        assert_eq!(result["document"]["height_mm"], 24.0);
        assert_eq!(result["document"]["objects"][0]["type"], "text");
        assert_eq!(result["document"]["objects"][0]["text"], "资产&编号1");
        assert_eq!(
            result["metadata"]["content_bindings"][0]["LWContent"],
            "资产&编号1"
        );
        assert_eq!(result["metadata"]["LWLayoutTemplate"]["LWLengthMM"], 65);
    }
    #[test]
    fn custom_dtd_entities_and_processing_instructions_are_rejected() {
        for xml in [
            sample("&external;"),
            sample("test").replace(
                APPLE_DTD,
                "plist [<!ENTITY external SYSTEM 'file:///etc/passwd'>]",
            ),
            sample("test").replace(APPLE_DTD, "plist SYSTEM 'https://example.invalid/evil.dtd'"),
            sample("test").replace("<plist version", "<?execute x?><plist version"),
        ] {
            assert!(import_xml(xml.as_bytes()).is_err());
        }
    }
    #[test]
    fn unknown_version_duplicate_keys_and_nested_scalars_are_rejected() {
        let xml = sample("test");
        for xml in [
            xml.replace("<string>2.3</string>", "<string>9.0</string>"),
            xml.replace(
                "<key>LayoutKind</key>",
                "<key>Version</key><string>2.3</string><key>LayoutKind</key>",
            ),
            sample("<dict/>"),
        ] {
            assert!(import_xml(xml.as_bytes()).is_err());
        }
    }
}
