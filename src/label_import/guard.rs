//! Bounded archive, XML, image, font, and raster helpers shared by official label importers.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits, Rgba, RgbaImage,
};
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io::{Cursor, Read},
};

pub(crate) const MAX_SOURCE_BYTES: usize = 20 * 1024 * 1024;
pub(crate) const MAX_ZIP_ENTRIES: usize = 500;
pub(crate) const MAX_ZIP_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_ZIP_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
pub(crate) const MAX_XML_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_XML_NODES: usize = 20_000;
pub(crate) const MAX_XML_DEPTH: usize = 64;
pub(crate) const MAX_XML_TEXT_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const MAX_OBJECTS: usize = 200;
pub(crate) const MAX_NESTING_DEPTH: usize = 32;

const MAX_RASTER_EDGE: u32 = 2_000;

/// Fonts shipped or directly mapped in the platform editor ribbon.
const PLATFORM_FONTS: &[&str] = &[
    "microsoft yahei",
    "微软雅黑",
    "simsun",
    "宋体",
    "simhei",
    "黑体",
    "arial",
    "consolas",
];

#[derive(Default, Debug)]
pub(crate) struct ZipContents {
    entries: BTreeMap<String, Vec<u8>>,
    lower_index: BTreeMap<String, String>,
}

impl ZipContents {
    pub(crate) fn get(&self, name: &str) -> Option<&[u8]> {
        if let Some(bytes) = self.entries.get(name) {
            return Some(bytes.as_slice());
        }
        let normalized = name.replace('\\', "/");
        let trimmed = normalized.trim_start_matches("./");
        if let Some(bytes) = self.entries.get(trimmed) {
            return Some(bytes.as_slice());
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(real) = self.lower_index.get(&lower) {
            return self.entries.get(real).map(Vec::as_slice);
        }
        let base = lower.rsplit('/').next().unwrap_or(&lower);
        self.lower_index
            .iter()
            .find(|(k, _)| k.rsplit('/').next() == Some(base))
            .and_then(|(_, real)| self.entries.get(real).map(Vec::as_slice))
    }
}

/// Validates and extracts a bounded ZIP archive against bombs, path traversal, and encryption.
pub(crate) fn extract_zip_archive(payload: &[u8]) -> Result<ZipContents> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(payload)).context("标签文件损坏、已加密或格式不支持")?;
    ensure!(zip.len() <= MAX_ZIP_ENTRIES, "标签文件包内容过多");
    let mut total = 0u64;
    let mut seen = HashSet::new();
    let mut contents = ZipContents::default();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .context("无法读取标签文件，不支持加密文件")?;
        ensure!(!entry.encrypted(), "不支持加密的标签文件");
        let enclosed = entry
            .enclosed_name()
            .context("标签文件包结构异常")?
            .to_string_lossy()
            .replace('\\', "/");
        ensure!(seen.insert(enclosed.clone()), "标签文件包存在重复内容");
        let declared_total = total
            .checked_add(entry.size())
            .context("标签文件包解压后超过 32 MB")?;
        ensure!(
            declared_total <= MAX_ZIP_TOTAL_BYTES,
            "标签文件包解压后超过 32 MB"
        );
        ensure!(
            entry.size() <= MAX_ZIP_ENTRY_BYTES,
            "标签文件包单项超过 16 MB"
        );
        if entry.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        (&mut entry)
            .take(MAX_ZIP_ENTRY_BYTES + 1)
            .read_to_end(&mut data)
            .context("标签文件包损坏，无法解压")?;
        ensure!(
            data.len() as u64 <= MAX_ZIP_ENTRY_BYTES,
            "标签文件包单项超过 16 MB"
        );
        ensure!(data.len() as u64 == entry.size(), "标签文件包内容损坏");
        total = total
            .checked_add(data.len() as u64)
            .context("标签文件包解压后超过 32 MB")?;
        ensure!(total <= MAX_ZIP_TOTAL_BYTES, "标签文件包解压后超过 32 MB");
        let lower = enclosed.to_ascii_lowercase();
        contents.lower_index.insert(lower, enclosed.clone());
        contents.entries.insert(enclosed, data);
    }
    Ok(contents)
}

#[derive(Default, Debug)]
pub(crate) struct XmlNode {
    pub(crate) name: String,
    pub(crate) attrs: BTreeMap<String, String>,
    pub(crate) children: Vec<XmlNode>,
    pub(crate) text: String,
}

const OBJECT_BOUNDARY_TAGS: &[&str] = &[
    "text:text",
    "text:datetime",
    "text:arrangetext",
    "draw:poly",
    "draw:rect",
    "draw:frame",
    "draw:symbol",
    "barcode:barcode",
    "image:image",
    "image:clipart",
    "image:picture",
    "pt:group",
    "table:table",
    "cable:cable",
];

impl XmlNode {
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }

    pub(crate) fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }

    pub(crate) fn find(&self, name: &str) -> Option<&XmlNode> {
        if self.name == name {
            Some(self)
        } else {
            self.children.iter().find_map(|n| n.find(name))
        }
    }

    /// Searches descendants for a property element without crossing into nested object elements.
    pub(crate) fn object_field(&self, name: &str) -> Option<&XmlNode> {
        self.children
            .iter()
            .filter(|child| !OBJECT_BOUNDARY_TAGS.contains(&child.name.as_str()))
            .find_map(|child| {
                if child.name == name {
                    Some(child)
                } else {
                    child.object_field(name)
                }
            })
    }

    pub(crate) fn collect<'a>(&'a self, name: &str, out: &mut Vec<&'a XmlNode>) {
        if self.name == name {
            out.push(self);
        }
        for c in &self.children {
            c.collect(name, out);
        }
    }
}

fn build_node(start: &BytesStart<'_>, version: XmlVersion) -> Result<XmlNode> {
    let mut n = XmlNode {
        name: start.name().as_ref().to_owned(),
        ..Default::default()
    };
    for a in start.attributes() {
        let a = a?;
        n.attrs.insert(
            a.key.as_ref().to_owned(),
            a.normalized_value(version)?.into_owned(),
        );
    }
    Ok(n)
}

/// Parses bounded UTF-8 XML while rejecting DTDs, processing instructions, and custom entities.
pub(crate) fn parse_xml_tree(xml: &str) -> Result<XmlNode> {
    ensure!(xml.len() <= MAX_XML_BYTES, "标签 XML 超过 4 MB");
    let mut reader = Reader::from_str(xml.trim_start_matches('\u{feff}'));
    let mut stack = vec![XmlNode::default()];
    let mut count = 0usize;
    let mut total_text = 0usize;
    let mut version = XmlVersion::Implicit1_0;
    loop {
        match reader.read_event().context("标签文件格式损坏")? {
            Event::Decl(decl) => {
                version = decl.xml_version()?;
            }
            Event::Start(e) => {
                count += 1;
                ensure!(
                    count <= MAX_XML_NODES && stack.len() < MAX_XML_DEPTH,
                    "标签文件结构超限"
                );
                stack.push(build_node(&e, version)?);
            }
            Event::Empty(e) => {
                count += 1;
                ensure!(count <= MAX_XML_NODES, "标签文件结构超限");
                stack
                    .last_mut()
                    .context("标签文件格式损坏")?
                    .children
                    .push(build_node(&e, version)?);
            }
            Event::End(e) => {
                ensure!(stack.len() > 1, "标签文件格式损坏");
                let n = stack.pop().context("标签文件格式损坏")?;
                ensure!(e.name().as_ref() == n.name, "标签文件格式损坏");
                stack
                    .last_mut()
                    .context("标签文件格式损坏")?
                    .children
                    .push(n);
            }
            Event::Text(t) => {
                let s = t.xml_content(version);
                total_text = total_text
                    .checked_add(s.len())
                    .context("标签文本内容超限")?;
                ensure!(total_text <= MAX_XML_TEXT_BYTES, "标签文本内容超限");
                stack
                    .last_mut()
                    .context("标签文件格式损坏")?
                    .text
                    .push_str(&s);
            }
            Event::CData(t) => {
                let s = t.xml_content(version);
                total_text = total_text
                    .checked_add(s.len())
                    .context("标签文本内容超限")?;
                ensure!(total_text <= MAX_XML_TEXT_BYTES, "标签文本内容超限");
                stack
                    .last_mut()
                    .context("标签文件格式损坏")?
                    .text
                    .push_str(&s);
            }
            Event::GeneralRef(r) => {
                let value: String = if let Some(c) = r.resolve_char_ref()? {
                    c.to_string()
                } else {
                    quick_xml::escape::resolve_predefined_entity(r.as_ref())
                        .context("标签文件含不支持的内容")?
                        .to_owned()
                };
                total_text = total_text
                    .checked_add(value.len())
                    .context("标签文本内容超限")?;
                ensure!(total_text <= MAX_XML_TEXT_BYTES, "标签文本内容超限");
                stack
                    .last_mut()
                    .context("标签文件格式损坏")?
                    .text
                    .push_str(&value);
            }
            Event::DocType(_) | Event::PI(_) => bail!("标签文件含不支持的内容"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(
        stack.len() == 1 && stack[0].children.len() == 1,
        "标签文件格式损坏"
    );
    Ok(stack.pop().context("标签文件格式损坏")?.children.remove(0))
}

pub(crate) struct EncodedImage {
    pub(crate) data_url: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

fn decode_bounded_image(payload: &[u8], warnings: &mut BTreeSet<String>) -> Result<DynamicImage> {
    ensure!(
        !payload.is_empty() && payload.len() <= crate::imaging::MAX_SOURCE_BYTES,
        "内嵌图片超过 20 MB"
    );
    let format = image::guess_format(payload).context("无法识别内嵌图片格式")?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::Bmp
                | ImageFormat::Tiff
                | ImageFormat::WebP
        ),
        "不支持的内嵌图片格式"
    );
    let mut limits = Limits::default();
    limits.max_image_width = Some(crate::imaging::MAX_EDGE);
    limits.max_image_height = Some(crate::imaging::MAX_EDGE);
    limits.max_alloc = Some(crate::imaging::DECODE_BUDGET);
    let mut decoder: Box<dyn ImageDecoder + '_> = match format {
        ImageFormat::Png => {
            let dec = crate::imaging::open_png_decoder(payload, limits.clone())?;
            ensure!(
                !dec.is_apng()
                    .map_err(|err| crate::imaging::map_image_error(err, "PNG 图像无法读取"))?,
                "不支持动态 PNG 图片"
            );
            Box::new(dec)
        }
        ImageFormat::WebP => {
            let dec = image::codecs::webp::WebPDecoder::new(Cursor::new(payload))
                .map_err(|err| crate::imaging::map_image_error(err, "内嵌图片无法读取"))?;
            ensure!(!dec.has_animation(), "不支持动态 WebP 图片");
            Box::new(dec)
        }
        _ => {
            if format == ImageFormat::Gif {
                warnings.insert("动态图仅保留首帧".into());
            } else if format == ImageFormat::Tiff {
                warnings.insert("多帧图仅保留首帧".into());
            }
            let mut reader = ImageReader::with_format(Cursor::new(payload), format);
            reader.limits(limits.clone());
            Box::new(
                reader
                    .into_decoder()
                    .map_err(|err| crate::imaging::map_image_error(err, "内嵌图片无法读取"))?,
            )
        }
    };
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0
            && h > 0
            && w <= crate::imaging::MAX_EDGE
            && h <= crate::imaging::MAX_EDGE
            && u64::from(w) * u64::from(h) <= crate::imaging::MAX_PIXELS,
        "内嵌图片尺寸过大"
    );
    let decoded_bytes = decoder.total_bytes();
    ensure!(
        decoded_bytes <= crate::imaging::DECODE_BUDGET,
        "内嵌图片解码内存超限"
    );
    limits
        .reserve(decoded_bytes)
        .map_err(|err| crate::imaging::map_image_error(err, "内嵌图片解码内存超限"))?;
    decoder
        .set_limits(limits)
        .map_err(|err| crate::imaging::map_image_error(err, "内嵌图片解码内存超限"))?;
    let orientation = decoder.orientation().context("内嵌图片方向无效")?;
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|err| crate::imaging::map_image_error(err, "内嵌图片解码失败"))?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Validates and re-encodes an embedded image into a PNG data URL suitable for the monochrome editor.
pub(crate) fn encode_embedded_image(
    payload: &[u8],
    transparent_rgb: Option<[u8; 3]>,
    warnings: &mut BTreeSet<String>,
) -> Result<EncodedImage> {
    let img = decode_bounded_image(payload, warnings)?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let mut chromatic = false;
    let mut has_alpha = transparent_rgb.is_some();
    for px in rgba.pixels() {
        let [r, g, b, a] = px.0;
        if a < 250 {
            has_alpha = true;
        }
        if a > 16 {
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            if max_c - min_c > 18 {
                chromatic = true;
            }
        }
    }
    if chromatic {
        warnings.insert("彩色内容将按黑白打印".into());
    }
    let mut png = Vec::new();
    if has_alpha {
        let mut out = RgbaImage::new(width, height);
        for (x, y, px) in rgba.enumerate_pixels() {
            let [r, g, b, a] = px.0;
            let key_hit = transparent_rgb.is_some_and(|[tr, tg, tb]| {
                r.abs_diff(tr) <= 4 && g.abs_diff(tg) <= 4 && b.abs_diff(tb) <= 4
            });
            let luma = ((u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000)
                / 10_000) as u8;
            let out_a = if key_hit { 0 } else { a };
            out.put_pixel(x, y, Rgba([luma, luma, luma, out_a]));
        }
        image::codecs::png::PngEncoder::new_with_quality(
            &mut png,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Sub,
        )
        .write_image(out.as_raw(), width, height, image::ExtendedColorType::Rgba8)?;
    } else {
        let mut raw = Vec::with_capacity((width as usize) * (height as usize));
        for px in rgba.pixels() {
            let [r, g, b, _] = px.0;
            let luma = ((u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000)
                / 10_000) as u8;
            raw.push(luma);
        }
        image::codecs::png::PngEncoder::new_with_quality(
            &mut png,
            image::codecs::png::CompressionType::Fast,
            image::codecs::png::FilterType::Sub,
        )
        .write_image(&raw, width, height, image::ExtendedColorType::L8)?;
    }
    Ok(EncodedImage {
        data_url: format!("data:image/png;base64,{}", STANDARD.encode(png)),
        width,
        height,
    })
}

/// Validates a standalone image payload using the same pixel/format/animation bounds.
pub(crate) fn probe_standalone_image(payload: &[u8]) -> Result<Value> {
    let format = image::guess_format(payload).context("无法识别图片格式")?;
    ensure!(
        matches!(
            format,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::Bmp
                | ImageFormat::Tiff
                | ImageFormat::WebP
        ),
        "仅支持 PNG、JPEG、GIF、BMP、TIFF、WebP"
    );
    let mut limits = Limits::default();
    limits.max_alloc = Some(crate::imaging::DECODE_BUDGET);
    limits.max_image_width = Some(crate::imaging::MAX_EDGE);
    limits.max_image_height = Some(crate::imaging::MAX_EDGE);
    let (w, h) = match format {
        ImageFormat::Png => {
            let dec = crate::imaging::open_png_decoder(payload, limits)?;
            ensure!(
                !dec.is_apng()
                    .map_err(|err| crate::imaging::map_image_error(err, "PNG 图像无法读取"))?,
                "不支持动态 PNG，请改用静态图"
            );
            dec.dimensions()
        }
        ImageFormat::WebP => {
            let dec = image::codecs::webp::WebPDecoder::new(Cursor::new(payload))
                .map_err(|err| crate::imaging::map_image_error(err, "图片无法读取"))?;
            ensure!(!dec.has_animation(), "不支持动态 WebP，请改用静态图");
            dec.dimensions()
        }
        _ => {
            let mut reader = ImageReader::with_format(Cursor::new(payload), format);
            reader.limits(limits);
            reader.into_dimensions()?
        }
    };
    ensure!(
        w > 0
            && h > 0
            && w <= crate::imaging::MAX_EDGE
            && h <= crate::imaging::MAX_EDGE
            && u64::from(w) * u64::from(h) <= crate::imaging::MAX_PIXELS,
        "图片尺寸过大"
    );
    Ok(json!({
        "format": format!("{format:?}").to_lowercase(),
        "editable": false,
        "supported": true,
        "width_px": w,
        "height_px": h,
        "document": null,
        "warnings": []
    }))
}

/// Parses `#RRGGBB` into RGB bytes if well-formed.
pub(crate) fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let s = hex.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Normalizes a hex color for the monochrome editor and emits a warning when color is chromatic.
pub(crate) fn normalize_mono_color(hex: &str, warnings: &mut BTreeSet<String>) -> &'static str {
    let Some([r, g, b]) = parse_hex_rgb(hex) else {
        return "#000000";
    };
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    if max_c - min_c > 16 {
        warnings.insert("彩色内容将按黑白打印".into());
        return "#000000";
    }
    if r >= 220 && g >= 220 && b >= 220 {
        "#ffffff"
    } else {
        "#000000"
    }
}

/// Checks whether `font_family` is in the platform standard font set; records a single notice if not.
pub(crate) fn check_font_fallback(font_family: &str, warnings: &mut BTreeSet<String>) {
    let trimmed = font_family.trim();
    if trimmed.is_empty() {
        return;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !PLATFORM_FONTS.iter().any(|f| *f == lower) {
        warnings.insert("部分字体已按默认字体替代".into());
    }
}

/// Rasterizes an arbitrary polygon or polyline (mm coordinates) to a tight RGBA PNG data URL.
pub(crate) fn rasterize_polygon_to_png(
    points_mm: &[(f64, f64)],
    closed: bool,
    stroke_mm: f64,
    has_stroke: bool,
    stroke_white: bool,
    fill: Option<bool>, // Some(true) = white fill, Some(false) = black fill
) -> Result<(f64, f64, f64, f64, String)> {
    ensure!(points_mm.len() >= 2, "多边形顶点不足");
    let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
    let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &(x, y) in points_mm {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let pad = if has_stroke { stroke_mm.max(0.2) } else { 0.2 };
    let bx = min_x - pad;
    let by = min_y - pad;
    let bw = (max_x - min_x + pad * 2.0).max(0.5);
    let bh = (max_y - min_y + pad * 2.0).max(0.5);

    let max_dim_mm = bw.max(bh);
    let dpi = (360.0_f64).min((f64::from(MAX_RASTER_EDGE) * 25.4) / max_dim_mm);
    let scale = dpi / 25.4;
    let px_w = ((bw * scale).ceil() as u32).clamp(2, MAX_RASTER_EDGE);
    let px_h = ((bh * scale).ceil() as u32).clamp(2, MAX_RASTER_EDGE);

    let mut img = RgbaImage::from_pixel(px_w, px_h, Rgba([0, 0, 0, 0]));
    let pts: Vec<(f64, f64)> = points_mm
        .iter()
        .map(|&(x, y)| ((x - bx) * scale, (y - by) * scale))
        .collect();

    if closed
        && pts.len() >= 3
        && let Some(is_white) = fill
    {
        let color = if is_white {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 255])
        };
        let mut xs = Vec::new();
        for py in 0..px_h {
            let fy = f64::from(py) + 0.5;
            xs.clear();
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                if (y0 <= fy && y1 > fy) || (y1 <= fy && y0 > fy) {
                    let t = (fy - y0) / (y1 - y0);
                    xs.push(x0 + t * (x1 - x0));
                }
            }
            xs.sort_by(f64::total_cmp);
            for &[x0, x1] in xs.as_chunks::<2>().0 {
                let s = (x0.floor().max(0.0) as u32).min(px_w.saturating_sub(1));
                let e = (x1.ceil().max(0.0) as u32).min(px_w.saturating_sub(1));
                for px in s..=e {
                    img.put_pixel(px, py, color);
                }
            }
        }
    }

    if has_stroke {
        let color = if stroke_white {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 255])
        };
        let radius = ((stroke_mm * scale) / 2.0).max(0.5);
        let seg_count = if closed { pts.len() } else { pts.len() - 1 };
        for i in 0..seg_count {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % pts.len()];
            draw_thick_segment(&mut img, x0, y0, x1, y1, radius, color);
        }
    }

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        img.as_raw(),
        px_w,
        px_h,
        image::ExtendedColorType::Rgba8,
    )?;
    let url = format!("data:image/png;base64,{}", STANDARD.encode(png));
    Ok((bx, by, bw, bh, url))
}

fn draw_thick_segment(
    img: &mut RgbaImage,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    radius: f64,
    color: Rgba<u8>,
) {
    let (w, h) = img.dimensions();
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    let r_sq = radius * radius;
    let min_x = (x0.min(x1) - radius).floor().max(0.0) as u32;
    let max_x = ((x0.max(x1) + radius).ceil() as u32).min(w.saturating_sub(1));
    let min_y = (y0.min(y1) - radius).floor().max(0.0) as u32;
    let max_y = ((y0.max(y1) + radius).ceil() as u32).min(h.saturating_sub(1));
    for py in min_y..=max_y {
        let fy = f64::from(py) + 0.5;
        for px in min_x..=max_x {
            let fx = f64::from(px) + 0.5;
            let t = if len_sq > 1e-9 {
                (((fx - x0) * dx + (fy - y0) * dy) / len_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cx = x0 + t * dx;
            let cy = y0 + t * dy;
            let dist_sq = (fx - cx) * (fx - cx) + (fy - cy) * (fy - cy);
            if dist_sq <= r_sq {
                img.put_pixel(px, py, color);
            }
        }
    }
}

/// Validates calendar components before emitting a `dt_fixed_value` string.
pub(crate) fn format_valid_local_datetime(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<String> {
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if !(1..=max_day).contains(&day) {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}"
    ))
}

/// Normalizes a rotation angle into `[0, 360)` without `-0.0`.
pub(crate) fn normalize_angle(angle: f64) -> f64 {
    let mut a = angle % 360.0;
    if a < 0.0 {
        a += 360.0;
    }
    if a.abs() < 1e-6 || (a - 360.0).abs() < 1e-6 {
        0.0
    } else {
        a
    }
}

/// Rounds a coordinate/size in millimetres to 4 decimal places for clean deterministic JSON.
pub(crate) fn round_mm(v: f64) -> f64 {
    let r = (v * 10_000.0).round() / 10_000.0;
    if r == 0.0 { 0.0 } else { r }
}
