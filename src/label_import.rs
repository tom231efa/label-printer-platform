//! Official label file identification and import into platform editor documents.
mod brother_lbl;
mod brother_lbx;
mod brother_lbx_barcode;
mod brother_lbx_objects;
mod brother_lbx_shapes;
mod epson_leb;
mod epson_leb_barcode;
mod epson_leb_objects;
mod epson_leb_shapes;
mod guard;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

fn json_schema_version(doc: &Value) -> Option<i64> {
    let v = doc.get("schema_version")?;
    if let Some(i) = v.as_i64() {
        return Some(i);
    }
    let f = v.as_f64()?;
    if f.is_finite() && f.fract() == 0.0 && f >= i64::MIN as f64 && f <= i64::MAX as f64 {
        Some(f as i64)
    } else {
        None
    }
}

fn validate_platform_json(document: &Value) -> Result<(i64, &'static str)> {
    match json_schema_version(document) {
        Some(1) => {
            crate::editor_store::validate_resource(
                crate::editor_store::ResourceKind::Template,
                document,
            )?;
            Ok((1, "mono"))
        }
        Some(2) => {
            crate::editor_store_color::validate_color_document(document)?;
            Ok((2, "color"))
        }
        Some(3) => {
            crate::editor_store_unified::validate_unified_document(document)?;
            Ok((3, "unified"))
        }
        _ => anyhow::bail!("不支持的文档版本"),
    }
}

pub fn identify(filename: &str, payload: &[u8]) -> Result<Value> {
    ensure!(
        filename.len() <= 500 && !payload.is_empty() && payload.len() <= guard::MAX_SOURCE_BYTES,
        "文件名无效或文件超过 20 MB"
    );
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "xml" {
        let xml = std::str::from_utf8(payload).context("布局文件编码无效")?;
        if xml.contains("http://schemas.brother.info/ptouch/2007/lbx/main") {
            return brother_lbx::import_xml(xml, None);
        }
        return crate::epson_layout::import_xml(payload);
    }

    // LEB / LEA project files begin with a BMP thumbnail followed by native binary objects.
    // Never fall back to treating a project thumbnail prefix as a printable standalone image.
    if ext == "leb" || ext == "lea" {
        return epson_leb::import_leb_or_lea(&ext, payload);
    }

    if ext == "lbl" || brother_lbl::is_brother_lbl_ole2(payload) {
        return brother_lbl::identify_lbl(payload);
    }

    if ext == "dt3" {
        return Ok(json!({
            "format": "epson_dt3",
            "identification": "extension_only",
            "editable": false,
            "supported": false,
            "document": null,
            "warnings": ["暂不支持 DT3 文件"]
        }));
    }

    let json_payload = payload.strip_prefix(b"\xef\xbb\xbf").unwrap_or(payload);
    if ext == "json" || json_payload.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        let document: Value = serde_json::from_slice(json_payload).context("模板文件格式无效")?;
        ensure!(document.is_object(), "模板文件格式无效");
        let (schema_version, editor_kind) = validate_platform_json(&document)?;
        return Ok(json!({
            "format": "platform_json",
            "schema_version": schema_version,
            "editor_kind": editor_kind,
            "editable": true,
            "supported": true,
            "document": document,
            "warnings": []
        }));
    }

    if payload.starts_with(b"PK\x03\x04") {
        let archive = guard::extract_zip_archive(payload)?;
        if let Some(xml_bytes) = archive.get("label.xml") {
            ensure!(xml_bytes.len() <= guard::MAX_XML_BYTES, "LBX 内容超过 4 MB");
            let xml = std::str::from_utf8(xml_bytes).context("LBX 文件编码无效")?;
            return brother_lbx::import_xml(xml, Some(&archive));
        }
        return Ok(json!({
            "format": "zip",
            "editable": false,
            "supported": false,
            "document": null,
            "warnings": ["未找到有效的 LBX 标签内容"]
        }));
    }

    if image::guess_format(payload).is_ok() {
        return guard::probe_standalone_image(payload);
    }

    if payload.starts_with(b"%PDF-") {
        return Ok(json!({
            "format": "pdf",
            "editable": false,
            "supported": false,
            "document": null,
            "warnings": ["PDF 仅支持直接打印"]
        }));
    }

    let label = match ext.as_str() {
        "leb" => "Epson Label Editor .leb",
        "lea" => "Epson Label Editor .lea",
        "dt3" => "Epson Data Transfer Tool .dt3",
        "lbx" => "Brother .lbx",
        "lbl" => "Brother .lbl",
        _ => "未知文件",
    };
    Ok(json!({
        "format": label,
        "identification": "extension_only",
        "editable": false,
        "supported": false,
        "document": null,
        "warnings": ["暂不支持此格式，请导出为图片"]
    }))
}
