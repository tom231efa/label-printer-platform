//! Epson Label Editor binary project (`.leb` / `.lea`) importer.
use super::{
    epson_leb_objects::import_object_chunk,
    guard::{self, normalize_mono_color, round_mm},
};
use crate::print_profiles::{
    FoldLine, FoldLineStyle, LabelShape, LabelShapeKind, LaminateZone, ShapeAxis, ShapeRect,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) const MAX_FONTS: usize = 4_096;
pub(crate) const MAX_CSTRING_CHARS: usize = 32_768;
pub(crate) const MAX_PAGES: usize = 100;
pub(crate) const MAX_CHUNK_BYTES: usize = 20 * 1024 * 1024;
pub(crate) const MAX_DIB_BYTES: usize = 20 * 1024 * 1024;
pub(crate) const MAX_POINTS: usize = 4_096;
pub(crate) const MAX_TABLE_DIM: usize = 64;

const VERSION_HEADERS: &[(&str, u32)] = &[
    ("Label Editor A for Windows", 6),
    ("Label Editor B for Windows", 7),
    ("Label Editor C for Windows", 8),
    ("Label Editor D for Windows", 9),
];

const EXTRA_SECTION_MARKER: &str = "{BBE3A881-AC59-4fc1-9BBD-ED446847F1DD}\0";
const EXTRA_SECTION_BYTES: usize = 606;

/// Bounded little-endian reader for Epson binary archive streams.
pub(crate) struct LebReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> LebReader<'a> {
    pub(crate) fn new(buf: &'a [u8], pos: usize) -> Result<Self> {
        ensure!(pos <= buf.len(), "二进制流起始偏移超出文件范围");
        Ok(Self { buf, pos })
    }

    pub(crate) fn rem(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub(crate) fn peek(&self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        self.buf.get(self.pos..end)
    }

    pub(crate) fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).context("二进制流长度溢出")?;
        ensure!(end <= self.buf.len(), "二进制流提前结束");
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub(crate) fn skip(&mut self, n: usize) -> Result<()> {
        let _ = self.read_bytes(n)?;
        Ok(())
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    pub(crate) fn read_u16(&mut self) -> Result<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub(crate) fn read_u32(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(crate) fn read_f64(&mut self) -> Result<f64> {
        let b = self.read_bytes(8)?;
        let v = f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        ensure!(v.is_finite(), "包含无效浮点数");
        Ok(v)
    }

    pub(crate) fn read_point(&mut self) -> Result<(f64, f64)> {
        Ok((self.read_f64()?, self.read_f64()?))
    }

    pub(crate) fn read_rect4(&mut self) -> Result<[f64; 4]> {
        Ok([
            self.read_f64()?,
            self.read_f64()?,
            self.read_f64()?,
            self.read_f64()?,
        ])
    }

    pub(crate) fn read_count(&mut self) -> Result<usize> {
        let n = self.read_u16()?;
        if n == 0xFFFF {
            Ok(self.read_u32()? as usize)
        } else {
            Ok(usize::from(n))
        }
    }

    pub(crate) fn read_cstring(&mut self) -> Result<String> {
        let is_utf16 = self.peek(3) == Some(&[0xFF, 0xFE, 0xFF]);
        if is_utf16 {
            self.skip(3)?;
        }
        let mut len = usize::from(self.read_u8()?);
        if len == 0xFF {
            let ext = self.read_u16()?;
            if ext == 0xFFFF {
                len = self.read_u32()? as usize;
            } else {
                len = usize::from(ext);
            }
        }
        ensure!(len <= MAX_CSTRING_CHARS, "字符串长度超限");
        if is_utf16 {
            let byte_len = len.checked_mul(2).context("文本过长")?;
            let raw = self.read_bytes(byte_len)?;
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            Ok(String::from_utf16_lossy(&units))
        } else {
            let raw = self.read_bytes(len)?;
            Ok(String::from_utf8_lossy(raw).into_owned())
        }
    }
}

pub(crate) struct LebContext {
    pub(crate) doc_ver: u32,
    pub(crate) raw_canvas_w_mm: f64,
    pub(crate) raw_canvas_h_mm: f64,
    pub(crate) scale: f64,
    pub(crate) objects: Vec<Value>,
    pub(crate) warnings: BTreeSet<String>,
    pub(crate) sequence: Option<Value>,
    pub(crate) sequence_count: usize,
    pub(crate) next_id: usize,
    pub(crate) depth: usize,
}

impl LebContext {
    pub(crate) fn next_obj_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("leb-{prefix}-{}", self.next_id)
    }

    /// Converts 0.01 mm center-origin coordinates to top-left canvas millimetres.
    pub(crate) fn to_mm(&self, raw_x: f64, raw_y: f64) -> (f64, f64) {
        let x = (raw_x / 100.0 + self.raw_canvas_w_mm * 0.5) * self.scale;
        let y = (raw_y / 100.0 + self.raw_canvas_h_mm * 0.5) * self.scale;
        (x, y)
    }

    pub(crate) fn scale_len(&self, mm: f64) -> f64 {
        mm * self.scale
    }

    pub(crate) fn push_object(&mut self, obj: Value) -> Result<()> {
        ensure!(
            self.objects.len() < guard::MAX_OBJECTS,
            "单个标签最多 200 个对象"
        );
        self.objects.push(obj);
        Ok(())
    }
}

fn has_observed_marker(payload: &[u8]) -> bool {
    if !payload.starts_with(b"BM") {
        return false;
    }
    VERSION_HEADERS.iter().any(|(marker, _)| {
        let needle: Vec<u8> = marker.encode_utf16().flat_map(u16::to_le_bytes).collect();
        payload.windows(needle.len()).any(|w| w == needle)
    })
}

fn uneditable_response(ext: &str, observed: bool) -> Value {
    let is_lea = ext == "lea";
    let format = if is_lea { "epson_lea" } else { "epson_leb" };
    let warning = if is_lea {
        "暂不支持 LEA 文件或文件已损坏"
    } else {
        "暂不支持 LEB 文件或文件已损坏"
    };
    json!({
        "format": format,
        "identification": if observed { "observed_binary_signature" } else { "extension_only" },
        "editable": false,
        "supported": false,
        "document": null,
        "warnings": [warning]
    })
}

/// Imports an Epson `.leb` or `.lea` binary project into an editable platform document.
/// Corrupt or truncated project files never fall back to treating the BMP thumbnail as a bitmap.
pub(crate) fn import_leb_or_lea(ext: &str, payload: &[u8]) -> Result<Value> {
    let observed = has_observed_marker(payload);
    if !payload.starts_with(b"BM") || payload.len() < 14 {
        return Ok(uneditable_response(ext, observed));
    }
    let bmp_size = u32::from_le_bytes([payload[2], payload[3], payload[4], payload[5]]) as usize;
    if bmp_size < 14 || bmp_size >= payload.len() {
        return Ok(uneditable_response(ext, observed));
    }
    match parse_project_stream(ext, payload, bmp_size) {
        Ok(value) => Ok(value),
        Err(err) => {
            if err.to_string().contains("200 个对象") {
                return Err(err);
            }
            Ok(uneditable_response(ext, observed))
        }
    }
}

struct TapeSetup {
    tape_name: String,
    tape_type: String,
    size_x_001mm: f64,
    size_y_001mm: f64,
    strip_count: u32,
    auto_len: bool,
    landscape: bool,
    bg_colorref: u32,
    tape_kind_id: u16,
    v1_hi: u16,
}

fn parse_tape_setup(r: &mut LebReader<'_>, doc_ver: u32) -> Result<TapeSetup> {
    let tape_ver = if doc_ver < 2 {
        0
    } else if doc_ver < 5 {
        1
    } else if doc_ver < 7 {
        2
    } else {
        3
    };

    let _ = r.read_u16()?;
    let tape_name = r.read_cstring()?;
    let _ = r.read_u32()?;
    let tape_type = r.read_cstring()?;
    let _tape_width_mm = r.read_f64()?;
    let strip_count = r.read_u32()?;
    let size_x_001mm = r.read_f64()?;
    let size_y_001mm = r.read_f64()?;
    let auto_len = r.read_u32()? != 0;
    let landscape = r.read_u32()? != 0;

    let _ = r.read_point()?;
    let _ = r.read_u32()?;
    let _ = r.read_u32()?;
    let _ = r.read_u32()?;
    let _ = r.read_f64()?;
    let _ = r.read_u32()?;
    let bg_colorref = r.read_u32()?;

    r.skip(4 * 4)?;
    let _ = r.read_cstring()?;
    let _ = r.read_cstring()?;
    r.skip(2 + 3 * 4)?;

    let v1_word = if tape_ver >= 1 { r.read_u32()? } else { 0 };
    let tape_kind_id = (v1_word & 0xFFFF) as u16;
    let v1_hi = ((v1_word >> 16) & 0xFFFF) as u16;
    if tape_ver >= 2 {
        r.skip(7 * 4)?;
        let _ = r.read_rect4()?;
        let _ = r.read_point()?;
        let _ = r.read_f64()?;
        r.skip(2 * 4)?;
        let _ = r.read_cstring()?;
        let _ = r.read_u32()?;
        let _ = (r.read_f64()?, r.read_f64()?, r.read_f64()?);
    }
    if tape_ver >= 3 {
        r.skip(2 + 4 + 0x79 * 16 + 4)?;
        let _ = r.read_f64()?;
    }

    Ok(TapeSetup {
        tape_name,
        tape_type,
        size_x_001mm,
        size_y_001mm,
        strip_count,
        auto_len,
        landscape,
        bg_colorref,
        tape_kind_id,
        v1_hi,
    })
}

fn choose_canvas_fit(raw_w: f64, raw_h: f64) -> (f64, f64, u32, f64, bool) {
    let fits_budget = |w: f64, h: f64, dpi: u32| -> bool {
        if !(1.0..=1000.0).contains(&w) || !(1.0..=1000.0).contains(&h) {
            return false;
        }
        let pxw = (w * f64::from(dpi) / 25.4).ceil();
        let pxh = (h * f64::from(dpi) / 25.4).ceil();
        pxw <= 20_000.0 && pxh <= 20_000.0 && pxw * pxh <= 16_000_000.0
    };

    for dpi in [360u32, 300, 203] {
        if fits_budget(raw_w, raw_h, dpi) {
            return (raw_w, raw_h, dpi, 1.0, false);
        }
    }

    let dpi = 203u32;
    let dim_scale = (1000.0 / raw_w).min(1000.0 / raw_h).min(1.0);
    let px_per_mm = f64::from(dpi) / 25.4;
    let area_scale = (15_500_000.0 / (raw_w * raw_h * px_per_mm * px_per_mm))
        .sqrt()
        .min(1.0);
    let scale = dim_scale.min(area_scale);
    let w = (raw_w * scale).clamp(1.0, 1000.0);
    let h = (raw_h * scale).clamp(1.0, 1000.0);
    (w, h, dpi, scale, true)
}

pub(crate) fn colorref_to_hex(colorref: u32) -> String {
    let r = colorref & 0xFF;
    let g = (colorref >> 8) & 0xFF;
    let b = (colorref >> 16) & 0xFF;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn parse_project_stream(ext: &str, payload: &[u8], bmp_size: usize) -> Result<Value> {
    let mut r = LebReader::new(payload, bmp_size)?;
    let hdr_bytes = r.read_bytes(0x80)?;
    let hdr_units: Vec<u16> = hdr_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let hdr_str = String::from_utf16_lossy(&hdr_units);
    let header_title = hdr_str.split('\0').next().unwrap_or("");
    let Some(&(_, doc_ver)) = VERSION_HEADERS
        .iter()
        .find(|(name, _)| *name == header_title)
    else {
        bail!("不支持的文件头版本");
    };

    let _sub_ver = r.read_u32()?;
    let n_fonts = r.read_u32()? as usize;
    ensure!(n_fonts <= MAX_FONTS, "字体表项数超限");
    for _ in 0..n_fonts {
        let _ = r.read_cstring()?;
    }

    let tape = parse_tape_setup(&mut r, doc_ver)?;

    let extra_marker: Vec<u8> = EXTRA_SECTION_MARKER
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    if r.peek(extra_marker.len()) == Some(extra_marker.as_slice()) {
        r.skip(EXTRA_SECTION_BYTES)?;
    }

    let page_count = r.read_u32()? as usize;
    ensure!((1..=MAX_PAGES).contains(&page_count), "张数超出范围");

    let strips = f64::from(tape.strip_count.clamp(1, 16));
    let sx = (tape.size_x_001mm / 100.0).abs();
    let sy = (tape.size_y_001mm / 100.0).abs();
    ensure!(sx >= 1.0 && sy >= 1.0, "画布尺寸无效");

    let (raw_w, raw_h) = if tape.landscape {
        (sx, sy * strips)
    } else {
        (sx * strips, sy)
    };
    let (width_mm, height_mm, dpi, scale, scaled) = choose_canvas_fit(raw_w, raw_h);

    let mut ctx = LebContext {
        doc_ver,
        raw_canvas_w_mm: raw_w,
        raw_canvas_h_mm: raw_h,
        scale,
        objects: Vec::new(),
        warnings: BTreeSet::new(),
        sequence: None,
        sequence_count: 0,
        next_id: 0,
        depth: 0,
    };

    if tape.strip_count > 1 {
        ctx.warnings.insert("未保留多带拼接设置".into());
    }
    if scaled {
        ctx.warnings.insert("画布过大，已等比缩放".into());
    }
    if page_count > 1 {
        ctx.warnings.insert("文件含多张，仅导入首张".into());
    }

    let bg_hex = colorref_to_hex(tape.bg_colorref);
    let _ = normalize_mono_color(&bg_hex, &mut ctx.warnings);

    // Import page 0 objects; validate remaining pages are not corrupt only as needed.
    let obj_count = r.read_count()?;
    ensure!(obj_count <= guard::MAX_OBJECTS, "单个标签最多 200 个对象");
    for _ in 0..obj_count {
        let chunk_len = r.read_u32()? as usize;
        ensure!(
            chunk_len > 0 && chunk_len <= MAX_CHUNK_BYTES,
            "对象块长度超限"
        );
        let chunk = r.read_bytes(chunk_len)?;
        import_object_chunk(chunk, None, &mut ctx)?;
    }

    let orientation = if tape.landscape {
        "landscape"
    } else {
        "portrait"
    };
    let length_mode = if tape.auto_len { "auto" } else { "fixed" };
    let default_margin = (width_mm.min(height_mm) * 0.05).clamp(0.0, 2.0);
    let m = round_mm(default_margin);

    let mut document = json!({
        "schema_version": 1,
        "width_mm": round_mm(width_mm),
        "height_mm": round_mm(height_mm),
        "dpi": dpi,
        "type_id": "",
        "orientation": orientation,
        "length_mode": length_mode,
        "margins_mm": {"top": m, "right": m, "bottom": m, "left": m},
        "margin_uniform": true,
        "objects": ctx.objects,
        "image_settings": {},
        "mirror_output": false,
        "table_groups": []
    });
    if let Some(seq) = ctx.sequence {
        document["sequence"] = seq;
    }
    if let Some(shape) = infer_tape_label_shape(&tape, scale) {
        document["label_shape"] = serde_json::to_value(shape)?;
    }

    crate::editor_store::validate_resource(crate::editor_store::ResourceKind::Template, &document)?;

    let format = if ext == "lea" {
        "epson_lea"
    } else {
        "epson_leb"
    };
    let warnings: Vec<String> = ctx.warnings.into_iter().collect();
    Ok(json!({
        "format": format,
        "identification": "observed_binary_signature",
        "editable": true,
        "supported": true,
        "document": document,
        "warnings": warnings
    }))
}

fn self_lam_shape(cross_start_mm: f64, scale: f64) -> LabelShape {
    LabelShape {
        laminate_zone: Some(LaminateZone {
            region: ShapeRect {
                cross_start_mm: Some(round_mm((cross_start_mm * scale).clamp(0.0, 1000.0))),
                ..ShapeRect::default()
            },
            outside_printable: false,
        }),
        ..LabelShape::new(LabelShapeKind::SelfLaminating)
    }
}

fn folder_shape() -> LabelShape {
    LabelShape {
        folds: vec![FoldLine {
            position_axis: ShapeAxis::Cross,
            position_mm: None,
            position_ratio: Some(0.5),
            style: Some(FoldLineStyle::Fold),
            invert_back_panel: Some(true),
        }],
        ..LabelShape::new(LabelShapeKind::Folder)
    }
}

fn infer_tape_shape_from_name(tape_name: &str, tape_type: &str) -> Option<LabelShape> {
    let combined = format!("{tape_name} {tape_type}");
    let lower = combined.to_ascii_lowercase();
    if lower.contains("pre-cut")
        || lower.contains("precut")
        || combined.contains("预裁")
        || combined.contains("预切")
    {
        return Some(LabelShape::new(LabelShapeKind::Rectangular));
    }
    if lower.contains("self-lam") || lower.contains("cable tape") || combined.contains("覆膜") {
        return Some(LabelShape::new(LabelShapeKind::SelfLaminating));
    }
    if lower.contains("index") || combined.contains("索引") {
        return Some(folder_shape());
    }
    if lower.contains("tube") || combined.contains("热缩") || combined.contains("套管") {
        return Some(LabelShape::new(LabelShapeKind::Tube));
    }
    if lower.contains("oval") || combined.contains("椭圆") {
        return Some(LabelShape::new(LabelShapeKind::Oval));
    }
    if lower.contains("circle") || lower.contains("round") || combined.contains("圆") {
        return Some(LabelShape::new(LabelShapeKind::Round));
    }
    if lower.contains("die-cut") || lower.contains("diecut") || combined.contains("模切") {
        return Some(LabelShape::new(LabelShapeKind::Rectangular));
    }
    None
}

/// Maps binary `TapeSetup` kind codes (and tape-name fallback) to a canonical [`LabelShape`].
fn infer_tape_label_shape(tape: &TapeSetup, scale: f64) -> Option<LabelShape> {
    match tape.tape_kind_id {
        // Continuous self-laminating cable tapes (24 mm -> 7 mm, 36 mm -> 12 mm opaque strip).
        1 => Some(self_lam_shape(7.0, scale)),
        2 => Some(self_lam_shape(12.0, scale)),
        // Index / folder tapes (24 mm, 18 mm, 36 mm).
        3 | 4 | 9 => Some(folder_shape()),
        // Continuous and die-cut heat-shrink tubes.
        5..=8 | 10..=13 | 75 | 76 => Some(LabelShape::new(LabelShapeKind::Tube)),
        // Die-cut oval, circle, and rectangular labels.
        20 => Some(LabelShape::new(LabelShapeKind::Oval)),
        21 => Some(LabelShape::new(LabelShapeKind::Round)),
        22 | 40..=44 => Some(LabelShape::new(LabelShapeKind::Rectangular)),
        // Die-cut self-laminating cable labels (#1 -> 5.3 mm, #2/#3/#4 -> 11.7 mm opaque zone).
        71 => Some(self_lam_shape(5.3, scale)),
        72..=74 => Some(self_lam_shape(11.7, scale)),
        // Regular continuous tapes, except 100 mm pre-cut rectangular (`v1_hi == 160`) or named special media.
        0 => {
            if tape.v1_hi == 160 {
                Some(LabelShape::new(LabelShapeKind::Rectangular))
            } else {
                infer_tape_shape_from_name(&tape.tape_name, &tape.tape_type)
                    .or_else(|| Some(LabelShape::new(LabelShapeKind::Continuous)))
            }
        }
        _ => infer_tape_shape_from_name(&tape.tape_name, &tape.tape_type),
    }
}
