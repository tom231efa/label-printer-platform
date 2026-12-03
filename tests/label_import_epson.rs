//! Synthetic minimal-fixture tests for Epson label formats (`.leb`, `.lea`, `.xml` plist, `.dt3`):
//! covers all 11 binary object classes, multi-strip scaling, portrait/landscape, versions B/C/D,
//! equipment-management plist frames, and explicit `.dt3` boundary.
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use label_printer_platform::{
    editor_store::{ResourceKind, validate_resource},
    label_import,
};
use serde_json::Value;
use std::io::Cursor;

fn make_bmp(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |_, _| Rgb(rgb));
    let mut cur = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, ImageFormat::Bmp)
        .unwrap();
    cur.into_inner()
}

fn assert_valid_doc(result: &Value) -> &Value {
    assert_eq!(result["editable"], true, "expected editable: {result}");
    assert_eq!(result["supported"], true, "expected supported: {result}");
    let doc = &result["document"];
    validate_resource(ResourceKind::Template, doc).expect("document must pass template validation");
    doc
}

fn has_warning(result: &Value, needle: &str) -> bool {
    result["warnings"].as_array().is_some_and(|arr| {
        arr.iter()
            .any(|w| w.as_str().is_some_and(|s| s.contains(needle)))
    })
}

struct LebWriter(Vec<u8>);

impl LebWriter {
    fn new() -> Self {
        Self(Vec::new())
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn zeros(&mut self, n: usize) {
        self.0.resize(self.0.len() + n, 0);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    fn cstr_u16(&mut self, s: &str) {
        let units: Vec<u16> = s.encode_utf16().collect();
        self.bytes(&[0xFF, 0xFE, 0xFF]);
        assert!(units.len() < 0xFF);
        self.u8(units.len() as u8);
        for u in units {
            self.u16(u);
        }
    }
    fn cgx_rect(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, angle: f64, flip: u16) {
        self.u32(2);
        self.f64(x0);
        self.f64(y0);
        self.f64(x1);
        self.f64(y1);
        self.u32(0);
        self.f64(angle);
        self.u16(flip);
    }
    fn pen(&mut self, style: u32, width_001mm: f64, colorref: u32) {
        self.u32(style);
        self.f64(width_001mm);
        self.u32(colorref);
    }
    fn arrow(&mut self, start: u32, end: u32, angle: u32, len_001mm: f64) {
        self.u32(start);
        self.u32(end);
        self.u32(angle);
        self.u32(0);
        self.f64(len_001mm);
    }
    fn brush(&mut self, mode: u32, pat: u32, fg: u32, bg: u32) {
        self.u32(mode);
        self.u32(pat);
        self.u32(fg);
        self.u32(bg);
        self.zeros(100);
    }
    fn subdib(&mut self, dib: &[u8]) {
        self.u32(800);
        self.u32(800);
        self.u32(dib.len() as u32);
        self.bytes(dib);
    }
    fn num_link_block(&mut self) {
        self.u32(0);
        self.cstr_u16("");
        self.u32(0);
        self.cstr_u16("");
        self.cstr_u16("");
        self.u32(0);
        self.u32(0);
        self.cstr_u16("");
        self.cstr_u16("");
        self.u32(0);
        self.cstr_u16("");
        self.u32(0);
        self.u32(0);
    }
}

fn wrap_chunk(class_name: &str, body: &[u8]) -> Vec<u8> {
    let mut w = LebWriter::new();
    w.u16(0xFFFF);
    w.u16(1);
    w.u16(class_name.len() as u16);
    w.bytes(class_name.as_bytes());
    w.bytes(body);
    w.0
}

struct LebSpec<'a> {
    version_title: &'a str,
    doc_ver: u32,
    size_x: f64,
    size_y: f64,
    strip_count: u32,
    landscape: bool,
    page_count: u32,
}

fn build_leb_file(spec: &LebSpec<'_>, chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = make_bmp(8, 8, [255, 255, 255]);
    let mut w = LebWriter::new();

    let mut hdr = vec![0u8; 0x80];
    let title_bytes: Vec<u8> = spec
        .version_title
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    hdr[..title_bytes.len()].copy_from_slice(&title_bytes);
    w.bytes(&hdr);
    w.u32(1);
    w.u32(1);
    w.cstr_u16("Arial");

    w.u16(0);
    w.cstr_u16("24mm");
    w.u32(0);
    w.cstr_u16("Standard");
    w.f64(24.0);
    w.u32(spec.strip_count);
    w.f64(spec.size_x);
    w.f64(spec.size_y);
    w.u32(0);
    w.u32(u32::from(spec.landscape));
    w.f64(spec.size_x);
    w.f64(spec.size_y);
    w.u32(0);
    w.u32(0);
    w.u32(spec.strip_count);
    w.f64(0.0);
    w.u32(0);
    w.u32(0x00FF_FFFF);
    w.zeros(16);
    w.cstr_u16("");
    w.cstr_u16("");
    w.zeros(2 + 12);
    if spec.doc_ver >= 2 {
        w.zeros(4);
    }
    if spec.doc_ver >= 5 {
        w.zeros(7 * 4 + 32 + 16 + 8 + 8);
        w.cstr_u16("");
        w.zeros(4 + 24);
    }
    if spec.doc_ver >= 7 {
        w.zeros(2 + 4 + 0x79 * 16 + 4 + 8);
    }

    w.u32(spec.page_count);
    w.u16(chunks.len() as u16);
    for ch in chunks {
        w.u32(ch.len() as u32);
        w.bytes(ch);
    }
    for _ in 1..spec.page_count {
        w.u16(0);
    }
    out.extend_from_slice(&w.0);
    out
}

fn chunk_text_or_date(
    doc_ver: u32,
    text: &str,
    font: &str,
    vertical: bool,
    date_tail: Option<[u32; 7]>,
) -> Vec<u8> {
    let mut w = LebWriter::new();
    w.cgx_rect(-2000.0, -500.0, 2000.0, 500.0, 0.0, 0);
    w.u32(0);
    w.f64(0.0);
    w.u32(0);
    w.f64(0.0);
    w.u32(u32::from(!vertical));
    w.u32(1);
    w.u32(1);
    w.u32(0);
    w.zeros(0x68);
    if doc_ver >= 9 {
        w.zeros(8);
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let n_chars = units.len();
    w.u16(n_chars as u16);
    w.u16(1);
    w.u16(1);
    let stride = if doc_ver >= 9 { 38 } else { 21 };
    let mut blob = vec![0u8; 0xA8 + 0x30 + n_chars * stride];
    for (i, u) in units.iter().enumerate() {
        blob[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
    }
    let st_off = n_chars * 3;
    let font_bytes: Vec<u8> = font.encode_utf16().flat_map(u16::to_le_bytes).collect();
    blob[st_off..st_off + font_bytes.len().min(0x3E)]
        .copy_from_slice(&font_bytes[..font_bytes.len().min(0x3E)]);
    blob[st_off + 0x44..st_off + 0x46].copy_from_slice(&120u16.to_le_bytes());
    blob[st_off + 0x52..st_off + 0x54].copy_from_slice(&0x0Fu16.to_le_bytes());
    blob[st_off + 0x60..st_off + 0x64].copy_from_slice(&3u32.to_le_bytes());
    blob[st_off + 0x68..st_off + 0x6C].copy_from_slice(&0x0000_0000u32.to_le_bytes());
    blob[st_off + 0x6C..st_off + 0x70].copy_from_slice(&0x00FF_FFFFu32.to_le_bytes());
    w.bytes(&blob);
    if doc_ver >= 7 {
        w.zeros(8 + 32 + 32 + 12);
    }
    if let Some(dt) = date_tail {
        for v in dt {
            w.u32(v);
        }
        wrap_chunk("CLw707DateParts", &w.0)
    } else {
        wrap_chunk("CLw707TextParts", &w.0)
    }
}

fn chunk_barcode(sym_id: u32, data: &str, qr_model: u32, qr_ec: u32) -> Vec<u8> {
    let mut w = LebWriter::new();
    w.cgx_rect(-1500.0, -400.0, 1500.0, 400.0, 0.0, 0);
    w.zeros(8);
    w.u32(sym_id);
    w.u32(0);
    w.u32(1);
    w.cstr_u16(data);
    w.cstr_u16("0.80");
    w.cstr_u16("0.30");
    w.u32(1);
    w.cstr_u16("2.5");
    w.u32(0);
    w.u32(0);
    w.f64(10.0);
    w.zeros(0x40);
    w.u32(0);
    if sym_id == 3 {
        w.zeros(0x204);
    }
    w.u32(qr_model);
    w.u32(0);
    w.u32(qr_ec);
    w.u32(0);
    w.zeros(8 + 0x118 + 4);
    w.cstr_u16("");
    w.cstr_u16("");
    w.cstr_u16("");
    w.zeros(0x1530 + 7 * 4 + 0x185c + 3 * 4);
    w.num_link_block();
    wrap_chunk("CLw707BarcodeParts", &w.0)
}

#[test]
fn epson_leb_and_lea_import_all_11_object_classes_and_skip_unknown_chunks() {
    let bmp = make_bmp(8, 8, [0, 0, 0]);
    let dib = &bmp[14..];

    let c_text = chunk_text_or_date(9, "Hello", "Arial", false, None);
    let c_date = chunk_text_or_date(
        9,
        "2026/05/01",
        "Arial",
        true,
        Some([1, 126, 5, 1, 9, 30, 1]),
    );

    let mut wl = LebWriter::new();
    wl.cgx_rect(-1000.0, 0.0, 1000.0, 200.0, 0.0, 0);
    wl.pen(2, 40.0, 0);
    wl.arrow(1, 3, 45, 250.0);
    let c_line = wrap_chunk("CLw707LineParts", &wl.0);

    let make_fig = |kind: u32, brush_mode: u32| {
        let mut wf = LebWriter::new();
        wf.cgx_rect(-500.0, -500.0, 500.0, 500.0, 0.0, 0);
        wf.pen(1, 30.0, 0);
        wf.arrow(0, 0, 30, 200.0);
        wf.brush(brush_mode, 2, 0, 0x00FF_FFFF);
        wf.f64(0.0);
        wf.f64(0.0);
        wf.f64(1000.0);
        wf.f64(0.0);
        wf.f64(0.0);
        wf.f64(1000.0);
        wf.u32(6);
        wf.u32(0);
        wf.f64(38.0);
        wf.u32(kind);
        wrap_chunk("CLw707FigParts", &wf.0)
    };

    let mut wi = LebWriter::new();
    wi.cgx_rect(-600.0, -400.0, 600.0, 400.0, 0.0, 1);
    wi.zeros(0x38);
    wi.u32(2);
    wi.u32(0);
    wi.subdib(dib);
    wi.zeros(12);
    let c_img = wrap_chunk("CLw707ImageParts", &wi.0);

    let mut ws = LebWriter::new();
    ws.cgx_rect(-2000.0, -800.0, 2000.0, 800.0, 0.0, 0);
    ws.zeros(0x38);
    ws.subdib(dib);
    ws.subdib(dib);
    ws.subdib(dib);
    ws.u8(0);
    let c_soto = wrap_chunk("CLw707SotowakuParts", &ws.0);

    let mut wh = LebWriter::new();
    wh.zeros(8 + 0x10 + 0x68 + 0xA8 + 12 + 24);
    let mut hdr = vec![0u8; 0x58];
    hdr[4..8].copy_from_slice(&2u32.to_le_bytes());
    hdr[8..12].copy_from_slice(&2u32.to_le_bytes());
    hdr[0x10..0x14].copy_from_slice(&1u32.to_le_bytes());
    hdr[0x18..0x20].copy_from_slice(&40.0f64.to_le_bytes());
    wh.bytes(&hdr);
    let mut rdef = vec![0u8; 0x58];
    rdef[0..8].copy_from_slice(&(-1000.0f64).to_le_bytes());
    rdef[16..24].copy_from_slice(&1000.0f64.to_le_bytes());
    rdef[0x40..0x44].copy_from_slice(&1u32.to_le_bytes());
    rdef[0x48..0x50].copy_from_slice(&25.0f64.to_le_bytes());
    wh.bytes(&rdef);
    let mut cdef = vec![0u8; 0x58];
    cdef[8..16].copy_from_slice(&(-500.0f64).to_le_bytes());
    cdef[24..32].copy_from_slice(&500.0f64.to_le_bytes());
    cdef[0x40..0x44].copy_from_slice(&1u32.to_le_bytes());
    cdef[0x48..0x50].copy_from_slice(&25.0f64.to_le_bytes());
    wh.bytes(&cdef);
    wh.cgx_rect(-1000.0, -500.0, 1000.0, 500.0, 0.0, 0);
    let c_hyou = wrap_chunk("CLw707HyouParts", &wh.0);

    let mut wfr = LebWriter::new();
    wfr.cgx_rect(-1200.0, -200.0, 1200.0, 200.0, 0.0, 0);
    wfr.u32(0);
    wfr.u32(0);
    wfr.cstr_u16("FRAME-DATA");
    wfr.u16(0);
    wfr.f64(0.0);
    wfr.f64(0.0);
    wfr.zeros(32 + 32 + 24 + 8 + 2 + 0xA0 + 8 + 4 + 0x20 + 4);
    wfr.zeros(8);
    wfr.u32(0);
    wfr.cstr_u16("");
    wfr.cstr_u16("");
    wfr.cstr_u16("");
    wfr.zeros(12);
    wfr.cstr_u16("");
    wfr.zeros(4 + 4 + 8 + 0x40 + 4 + 16 + 8 + 0x118 + 4);
    wfr.cstr_u16("");
    wfr.cstr_u16("");
    wfr.cstr_u16("");
    wfr.zeros(0x1530 + 7 * 4 + 0x185c + 3 * 4 + 4 + 4);
    let c_frame = wrap_chunk("CLw707FrameParts", &wfr.0);

    let inner = chunk_text_or_date(9, "IN-GROUP", "Arial", false, None);
    let mut wgr = LebWriter::new();
    wgr.u16(1);
    wgr.u32(inner.len() as u32);
    wgr.bytes(&inner);
    wgr.u32(0);
    let c_group = wrap_chunk("CLw707GroupParts", &wgr.0);

    let mut wmn = LebWriter::new();
    wmn.cgx_rect(-800.0, -200.0, 800.0, 200.0, 0.0, 0);
    wmn.zeros(8);
    wmn.cstr_u16("");
    wmn.cstr_u16("");
    wmn.cstr_u16("");
    wmn.u32(0);
    let mut b54 = vec![0u8; 0x54];
    let f_u16: Vec<u8> = "Arial".encode_utf16().flat_map(u16::to_le_bytes).collect();
    b54[4..4 + f_u16.len()].copy_from_slice(&f_u16);
    b54[0x44..0x46].copy_from_slice(&100u16.to_le_bytes());
    wmn.bytes(&b54);
    wmn.zeros(12);
    wmn.cstr_u16("");
    wmn.zeros(3);
    wmn.cstr_u16("");
    wmn.u32(1000);
    wmn.u32(2);
    wmn.u32(2);
    wmn.u32(1000);
    wmn.cstr_u16("A-");
    wmn.u32(0);
    wmn.u32(1000);
    wmn.f64(1.0);
    wmn.f64(99.0);
    wmn.u32(0);
    wmn.f64(0.0);
    wmn.f64(1.0);
    wmn.u32(0);
    wmn.u32(1);
    wmn.u32(2);
    wmn.u32(1);
    wmn.u32(0);
    let c_seq = wrap_chunk("CLw707MultiNumberingParts", &wmn.0);

    let chunks = [
        ("text", c_text),
        ("date", c_date),
        ("line", c_line),
        ("rect", make_fig(1, 2)),
        ("poly", make_fig(2, 4)),
        ("ellipse", make_fig(3, 0)),
        ("arc", make_fig(4, 1)),
        ("img", c_img),
        ("soto", c_soto),
        ("hyou", c_hyou),
        ("bc128", chunk_barcode(3, "CODE128", 1, 2)),
        ("qr1", chunk_barcode(100, "QR1", 0, 4)),
        ("rmqr", chunk_barcode(102, "RMQR", 1, 2)),
        ("postnet", chunk_barcode(8, "90210", 1, 2)),
        ("frame", c_frame),
        ("group", c_group),
        ("seq", c_seq),
        ("unknown", wrap_chunk("CLw999FutureParts", &[1, 2, 3, 4])),
    ];
    let spec = LebSpec {
        version_title: "Label Editor D for Windows",
        doc_ver: 9,
        size_x: 8000.0,
        size_y: 2400.0,
        strip_count: 2,
        landscape: true,
        page_count: 2,
    };
    for (label, ch) in &chunks {
        let one = build_leb_file(&spec, std::slice::from_ref(ch));
        let r = label_import::identify("one.leb", &one).unwrap();
        assert_eq!(r["editable"], true, "single chunk {label} failed: {r}");
    }
    let all_chunks: Vec<Vec<u8>> = chunks.into_iter().map(|(_, c)| c).collect();
    let leb = build_leb_file(&spec, &all_chunks);

    let res = label_import::identify("all_objects.leb", &leb).unwrap();
    assert_eq!(res["format"], "epson_leb");
    let doc = assert_valid_doc(&res);
    assert_eq!(doc["width_mm"], 80.0);
    assert_eq!(doc["height_mm"], 48.0);
    assert_eq!(doc["sequence"]["mode"], "segments");
    assert_eq!(doc["sequence"]["segments"][0]["text"], "A-");
    assert_eq!(doc["sequence"]["segments"][1]["digits"], 2);

    let objs = doc["objects"].as_array().unwrap();
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "Hello" && o["bold"] == true)
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "datetime" && o["vertical"] == true)
    );
    assert!(objs.iter().any(|o| o["type"] == "line"
        && o["line_start_cap"] == "arrow_filled"
        && o["line_end_cap"] == "circle"));
    assert!(
        objs.iter()
            .any(|o| o["type"] == "rect" && o["fill_pattern"] == "diag_right")
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "polygon" && o["sides"] == 6)
    );
    assert!(objs.iter().any(|o| o["type"] == "ellipse"));
    assert!(
        objs.iter()
            .any(|o| o["type"] == "arc" && o["arc_kind"] == "pie")
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "image" && o["mirror_x"] == true)
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "barcode" && o["symbology"] == "CODE_128")
    );
    assert!(objs.iter().any(|o| o["type"] == "barcode"
        && o["symbology"] == "QR_CODE_MODEL_1"
        && o["qr_ec_level"] == "H"));
    assert!(objs.iter().any(|o| o["type"] == "barcode"
        && o["symbology"] == "RMQR_CODE"
        && o["qr_ec_level"] == "M"));
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "90210")
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "FRAME-DATA")
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "IN-GROUP" && o["group_id"].is_string())
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "{{打印序号}}")
    );

    assert!(has_warning(&res, "多带拼接"));
    assert!(has_warning(&res, "仅导入首张"));
    assert!(has_warning(&res, "渐变填充已转为纯色"));
    assert!(has_warning(&res, "装饰外框已转为图片"));
    assert!(has_warning(&res, "数据绑定已转为静态内容"));
    assert!(has_warning(&res, "部分条码制式暂不支持"));
    assert!(has_warning(&res, "已忽略不支持的对象"));

    // Verify .lea (version C / doc_ver = 8, portrait orientation).
    let lea_v8 = build_leb_file(
        &LebSpec {
            version_title: "Label Editor C for Windows",
            doc_ver: 8,
            size_x: 2400.0,
            size_y: 6000.0,
            strip_count: 1,
            landscape: false,
            page_count: 1,
        },
        &[chunk_text_or_date(8, "LEA-V8", "Arial", false, None)],
    );
    let lea_res = label_import::identify("template.lea", &lea_v8).unwrap();
    assert_eq!(lea_res["format"], "epson_lea");
    let lea_doc = assert_valid_doc(&lea_res);
    assert_eq!(lea_doc["orientation"], "portrait");
    assert_eq!(lea_doc["width_mm"], 24.0);
    assert_eq!(lea_doc["height_mm"], 60.0);
    assert_eq!(lea_doc["objects"][0]["text"], "LEA-V8");
}

#[test]
fn epson_plist_xml_and_dt3_import_and_boundaries() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Version</key><string>2.3</string>
  <key>LayoutKind</key><integer>1</integer>
  <key>LWPages</key><array>
    <dict><key>LWContentArray</key><array>
      <dict><key>LWContentID</key><string>T0</string><key>LWContent</key><string>HEADER</string></dict>
      <dict><key>LWContentID</key><string>B0</string><key>LWContent</key><string>ABC-123</string></dict>
      <dict><key>LWContentID</key><string>Q0</string><key>LWContent</key><string>QR-DATA</string></dict>
    </array></dict>
    <dict><key>LWContentArray</key><array>
      <dict><key>LWContentID</key><string>T0</string><key>LWContent</key><string>PAGE2</string></dict>
    </array></dict>
  </array>
  <key>LWLayoutTemplate</key><dict>
    <key>LWTapeMinimumWidth</key><string>24</string>
    <key>LWTapeLengthAuto</key><true/>
    <key>LWLengthMM</key><integer>80</integer>
    <key>LWMargins</key><string>LWMarginsMinimum</string>
    <key>LWContentType</key><string>LWContentTypeFrame</string>
    <key>LWLayoutDirection</key><string>LWLayoutDirectionHorizontal</string>
    <key>LWBorderType</key><string>LWBorderTypeSquare</string>
    <key>LWLineThickness</key><string>LWLineThicknessBold</string>
    <key>LWFrames</key><array>
      <dict>
        <key>LWContentType</key><string>LWContentTypeFrame</string>
        <key>LWContentWidth</key><integer>70</integer>
        <key>LWLayoutDirection</key><string>LWLayoutDirectionVertical</string>
        <key>LWBorderType</key><string>LWBorderTypeNone</string>
        <key>LWFrames</key><array>
          <dict>
            <key>LWContentType</key><string>LWContentTypeString</string>
            <key>LWContentID</key><string>T0</string>
            <key>LWContentHeight</key><integer>45</integer>
            <key>LWBackgroundPattern</key><string>LWBackgroundPatternReverse</string>
            <key>LWTextAlignment</key><string>LWTextAlignmentCenter</string>
            <key>LWFontBold</key><true/>
            <key>LWBorderType</key><string>LWBorderTypeBottom</string>
          </dict>
          <dict>
            <key>LWContentType</key><string>LWContentTypeBarcode</string>
            <key>LWContentID</key><string>B0</string>
            <key>LWContentHeight</key><integer>55</integer>
            <key>LWBarcodeType</key><string>LWBarcodeTypeCODE128</string>
            <key>LWBarcodeShowText</key><true/>
            <key>LWBarcodeWidth</key><string>LWBarcodeWidthStandard</string>
            <key>LWBorderType</key><string>LWBorderTypeNone</string>
          </dict>
        </array>
      </dict>
      <dict>
        <key>LWContentType</key><string>LWContentTypeQRCode</string>
        <key>LWContentID</key><string>Q0</string>
        <key>LWContentWidth</key><integer>30</integer>
        <key>LWQREncodeType</key><string>LWQREncodeTypeUTF8</string>
        <key>LWBorderType</key><string>LWBorderTypeSquare</string>
      </dict>
    </array>
  </dict>
</dict></plist>"#;

    let res = label_import::identify("equipment.xml", xml.as_bytes()).unwrap();
    assert_eq!(res["format"], "epson_layout_xml");
    let doc = assert_valid_doc(&res);
    assert_eq!(doc["width_mm"], 80.0);
    assert_eq!(doc["height_mm"], 24.0);
    let objs = doc["objects"].as_array().unwrap();
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "HEADER" && o["color"] == "#ffffff")
    );
    assert!(objs.iter().any(|o| o["type"] == "line"));
    assert!(objs.iter().any(|o| o["type"] == "barcode"
        && o["symbology"] == "CODE_128"
        && o["include_text"] == true));
    assert!(
        objs.iter().any(|o| o["type"] == "barcode"
            && o["symbology"] == "QR_CODE"
            && o["text"] == "QR-DATA")
    );
    assert!(has_warning(&res, "默认尺寸导入"));
    assert!(has_warning(&res, "仅导入首张"));

    let dt3 = label_import::identify("legacy.dt3", b"DT3-SAMPLE").unwrap();
    assert_eq!(dt3["format"], "epson_dt3");
    assert_eq!(dt3["editable"], false);
    assert_eq!(dt3["supported"], false);
    assert!(has_warning(&dt3, "DT3"));
}
