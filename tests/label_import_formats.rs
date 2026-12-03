//! Synthetic minimal-fixture tests for Brother label formats (`.lbx` ZIP, standalone `.xml`, `.lbl` OLE2):
//! paper setup, text styles, numbering, datetime, curved text, 1D/DataBar/2D barcodes, images,
//! shapes, tables, cable templates, groups, links, locks, and degradation warnings.
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use label_printer_platform::{
    editor_store::{ResourceKind, validate_resource},
    label_import,
};
use serde_json::Value;
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn make_bmp(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |_, _| Rgb(rgb));
    let mut cur = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, ImageFormat::Bmp)
        .unwrap();
    cur.into_inner()
}

fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cur = Cursor::new(Vec::new());
    {
        let mut zw = ZipWriter::new(&mut cur);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, data) in files {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
    }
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

#[test]
fn brother_lbx_imports_rich_objects_barcodes_shapes_images_tables_and_degradations() {
    let img_bmp = make_bmp(12, 8, [200, 10, 10]); // Chromatic BMP triggers monochrome warning.
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<pt:document xmlns:pt="http://schemas.brother.info/ptouch/2007/lbx/main"
  xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style"
  xmlns:text="http://schemas.brother.info/ptouch/2007/lbx/text"
  xmlns:draw="http://schemas.brother.info/ptouch/2007/lbx/draw"
  xmlns:image="http://schemas.brother.info/ptouch/2007/lbx/image"
  xmlns:barcode="http://schemas.brother.info/ptouch/2007/lbx/barcode"
  xmlns:table="http://schemas.brother.info/ptouch/2007/lbx/table"
  xmlns:cable="http://schemas.brother.info/ptouch/2007/lbx/cable">
  <pt:body>
    <style:sheet name="Sheet1">
      <style:paper format="258" backgroundTheme="0" width="68.03pt" height="283.46pt"
        marginLeft="5.67pt" marginTop="5.67pt" marginRight="5.67pt" marginBottom="5.67pt"
        orientation="landscape" autoLength="true" monochromeDisplay="0" printColorDisplay="0"
        printColorsID="0" paperColor="#FFFFFF" paperInk="#000000" split="1" />
      <style:cutLine regularCut="0pt" freeCut="" />
      <style:backGround x="0pt" y="0pt" width="226.77pt" height="68.03pt" brushStyle="NULL" brushId="0" userPattern="NONE" color="#FFFFFF" printColorNumber="1" backGroundColor="#FFFFFF" />
      <pt:objects>
        <text:text>
          <pt:objectStyle x="10pt" y="6pt" width="80pt" height="18pt" backColor="#FFFFFF" backPrintColorNumber="0" ropMode="COPYPEN" angle="0" anchor="TOPLEFT" flip="NONE">
            <pt:expanded objectName="Title1" ID="1" lock="2" templateMergeTarget="LABELLIST" templateMergeType="NONE" templateMergeID="0" linkStatus="LINK_PARENT" linkID="101" />
          </pt:objectStyle>
          <text:ptFontInfo>
            <text:logFont name="CustomVendorFont" width="0" italic="255" weight="700" charSet="0" pitchAndFamily="34" />
            <text:fontExt effect="SHADOW" underline="2" strikeout="2" size="12pt" orgSize="12pt" textColor="#FF0000" textPrintColorNumber="1" />
          </text:ptFontInfo>
          <text:textControl control="AUTOFIT" clipFrame="false" aspectNormal="true" shrink="true" autoLF="false" avoidImage="false" />
          <text:textAlign horizontalAlignment="CENTER" verticalAlignment="CENTER" inLineAlignment="BASELINE" />
          <text:textStyle vertical="false" nullBlock="false" charSpace="0" lineSpace="0" orgPoint="12pt" combinedChars="false" />
          <pt:numbering><pt:numArea bgn="3" end="5" /></pt:numbering>
          <pt:data>SN-001</pt:data>
          <text:stringItem charLen="3">
            <text:ptFontInfo>
              <text:logFont name="Arial" width="0" italic="0" weight="400" charSet="0" pitchAndFamily="34" />
              <text:fontExt effect="NOEFFECT" underline="0" strikeout="0" size="10pt" orgSize="10pt" textColor="#000000" textPrintColorNumber="1" />
            </text:ptFontInfo>
          </text:stringItem>
          <text:stringItem charLen="3">
            <text:ptFontInfo>
              <text:logFont name="Consolas" width="0" italic="0" weight="700" charSet="0" pitchAndFamily="34" />
              <text:fontExt effect="NOEFFECT" underline="0" strikeout="0" size="10pt" orgSize="10pt" textColor="#000000" textPrintColorNumber="1" />
            </text:ptFontInfo>
          </text:stringItem>
        </text:text>
        <text:datetime>
          <pt:objectStyle x="10pt" y="28pt" width="70pt" height="12pt" angle="0" flip="NONE" />
          <text:ptFontInfo>
            <text:logFont name="Arial" width="0" italic="false" weight="400" charSet="0" pitchAndFamily="34" />
            <text:fontExt effect="NOEFFECT" underline="0" strikeout="0" size="9pt" orgSize="9pt" textColor="#000000" />
          </text:ptFontInfo>
          <text:dateTimeStyle mode="DATE" format="0" atPrint="true" />
          <pt:data>2026/05/01 09:30</pt:data>
        </text:datetime>
        <text:arrangetext>
          <pt:objectStyle x="90pt" y="6pt" width="40pt" height="20pt" angle="0" flip="NONE" />
          <text:ptFontInfo>
            <text:logFont name="Arial" width="0" italic="false" weight="400" charSet="0" pitchAndFamily="34" />
            <text:fontExt effect="NOEFFECT" underline="0" strikeout="0" size="8pt" orgSize="8pt" textColor="#000000" />
          </text:ptFontInfo>
          <text:arrangeTextStyle type="ARCH_UP" />
          <pt:data>ARC</pt:data>
        </text:arrangetext>
        <barcode:barcode>
          <pt:objectStyle x="10pt" y="42pt" width="60pt" height="20pt" angle="15" flip="NONE">
            <pt:expanded objectName="BC1" ID="2" lock="0" linkStatus="LINK_CHILD" linkID="101" />
          </pt:objectStyle>
          <barcode:barcodeStyle protocol="CODE39" barWidth="0.9pt" humanReadable="true" checkDigit="true" barRatio="1:2.5" />
          <pt:data>ABC123</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="80pt" y="42pt" width="22pt" height="22pt" angle="0" flip="NONE" />
          <barcode:barcodeStyle protocol="QRCODE" />
          <barcode:qrcodeStyle model="2" eccLevel="25%" version="4" cellSize="1.1pt" mbcs="65001" />
          <pt:data>https://example.invalid</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="108pt" y="42pt" width="40pt" height="16pt" angle="0" flip="NONE" />
          <barcode:barcodeStyle protocol="POSTNET" />
          <pt:data>12345</pt:data>
        </barcode:barcode>
        <image:image>
          <pt:objectStyle x="155pt" y="8pt" width="28pt" height="20pt" angle="0" flip="HORIZONTAL" />
          <image:imageStyle originalName="logo.bmp" fileName="Object0.bmp">
            <image:transparent flag="true" color="#FFFFFF" />
            <image:trimming flag="true" shape="RECTANGLE" trimOrgX="1pt" trimOrgY="1pt" trimOrgWidth="8pt" trimOrgHeight="6pt" />
            <image:orgPos width="10pt" height="8pt" />
          </image:imageStyle>
        </image:image>
        <draw:rect>
          <pt:objectStyle x="135pt" y="34pt" width="30pt" height="16pt" angle="0" flip="NONE">
            <pt:pen kind="INSIDEFRAME" style="DASH" widthX="1.0pt" widthY="1.0pt" color="#000000" />
            <pt:brush style="HATCH" id="3" color="#000000" />
          </pt:objectStyle>
          <draw:rectStyle shape="ROUNDRECTANGLE" roundnessX="3pt" roundnessY="2pt" />
        </draw:rect>
        <draw:rect>
          <pt:objectStyle x="170pt" y="34pt" width="16pt" height="16pt" angle="0" flip="NONE">
            <pt:pen kind="INSIDEFRAME" style="SOLID" widthX="0.8pt" widthY="0.8pt" color="#000000" />
          </pt:objectStyle>
          <draw:rectStyle shape="ELLIPSE" />
        </draw:rect>
        <draw:poly>
          <pt:objectStyle x="190pt" y="10pt" width="25pt" height="10pt" angle="0" flip="NONE">
            <pt:pen kind="INSIDEFRAME" style="SOLID" widthX="1pt" widthY="1pt" color="#000000" />
          </pt:objectStyle>
          <draw:polyStyle shape="LINE" arrowBegin="ARROW1" arrowEnd="ARROW3">
            <draw:polyLinePoints points="190pt,10pt 215pt,20pt" />
          </draw:polyStyle>
        </draw:poly>
        <draw:poly>
          <pt:objectStyle x="190pt" y="25pt" width="20pt" height="20pt" angle="0" flip="NONE">
            <pt:pen kind="INSIDEFRAME" style="SOLID" widthX="1pt" widthY="1pt" color="#000000" />
          </pt:objectStyle>
          <draw:polyStyle shape="POLYGON">
            <draw:polyLinePoints points="190pt,45pt 200pt,25pt 210pt,45pt" />
          </draw:polyStyle>
        </draw:poly>
        <draw:frame>
          <pt:objectStyle x="4pt" y="4pt" width="218pt" height="60pt" angle="0" flip="NONE" />
          <draw:frameStyle category="SIMPLE" />
        </draw:frame>
        <draw:symbol>
          <pt:objectStyle x="130pt" y="8pt" width="12pt" height="12pt" angle="0" flip="NONE" />
          <draw:symbolStyle font="Brother Symbol" charCode="65" />
        </draw:symbol>
        <pt:group>
          <pt:objectStyle x="2pt" y="2pt" width="20pt" height="10pt" angle="0" flip="NONE" />
          <pt:objects>
            <text:text>
              <pt:objectStyle x="2pt" y="2pt" width="20pt" height="10pt" angle="0" flip="NONE" />
              <text:ptFontInfo><text:logFont name="Arial" weight="400" /><text:fontExt size="7pt" textColor="#000000" /></text:ptFontInfo>
              <pt:data>GRP</pt:data>
            </text:text>
          </pt:objects>
        </pt:group>
      </pt:objects>
    </style:sheet>
    <style:sheet name="Sheet2">
      <style:paper width="68.03pt" height="100pt" orientation="landscape" />
      <pt:objects />
    </style:sheet>
  </pt:body>
</pt:document>"##;

    let archive = make_zip(&[("label.xml", xml.as_bytes()), ("Object0.bmp", &img_bmp)]);
    let res = label_import::identify("fixture.lbx", &archive).unwrap();
    assert_eq!(res["format"], "brother_lbx_subset");
    let doc = assert_valid_doc(&res);
    assert_eq!(doc["orientation"], "landscape");
    assert_eq!(doc["length_mode"], "auto");
    assert!(doc["width_mm"].as_f64().unwrap() > 75.0);
    assert_eq!(doc["sequence"]["enabled"], true);

    let objs = doc["objects"].as_array().unwrap();
    assert!(objs.iter().any(|o| o["type"] == "text"
        && o["bold"] == true
        && o["italic"] == true
        && o["double_underline"] == true
        && o["double_strike"] == true
        && o["locked"] == true
        && o["link_id"].is_string()));
    assert!(
        objs.iter()
            .any(|o| o["type"] == "datetime" && o["dt_update_mode"] == "at_print")
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text_path"] == "arc")
    );
    assert!(objs.iter().any(|o| o["type"] == "barcode"
        && o["symbology"] == "CODE_39"
        && o["check_digit"] == true
        && o["wide_ratio"] == 2.5
        && o["rotation"] == 0.0));
    assert!(objs.iter().any(|o| o["type"] == "barcode"
        && o["symbology"] == "QR_CODE"
        && o["qr_ec_level"] == "Q"
        && o["qr_version"] == 4
        && o["charset"] == "UTF-8"));
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "12345")
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "image" && o["mirror_x"] == true)
    );
    assert!(
        objs.iter()
            .any(|o| o["type"] == "rect" && o["radius_mm"].as_f64().unwrap() > 0.5)
    );
    assert!(objs.iter().any(|o| o["type"] == "ellipse"));
    assert!(objs.iter().any(|o| o["type"] == "line"
        && o["line_start_cap"] == "arrow_filled"
        && o["line_end_cap"] == "arrow_open"));
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "GRP" && o["group_id"].is_string())
    );

    assert!(has_warning(&res, "仅导入首张"));
    assert!(has_warning(&res, "彩色内容"));
    assert!(has_warning(&res, "默认字体替代"));
    assert!(has_warning(&res, "条码已按直角方向对齐"));
    assert!(has_warning(&res, "部分条码制式暂不支持"));
    assert!(has_warning(&res, "自定义多边形已转为图片"));
    assert!(has_warning(&res, "装饰边框已简化"));

    // Standalone LBX XML also imports cleanly.
    let xml_res = label_import::identify("standalone.xml", xml.as_bytes()).unwrap();
    assert_eq!(xml_res["format"], "brother_lbx_subset");
    let _ = assert_valid_doc(&xml_res);
}

#[test]
fn brother_lbx_maps_all_2d_and_databar_symbologies_plus_table_and_cable() {
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<pt:document xmlns:pt="http://schemas.brother.info/ptouch/2007/lbx/main"
  xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style"
  xmlns:text="http://schemas.brother.info/ptouch/2007/lbx/text"
  xmlns:barcode="http://schemas.brother.info/ptouch/2007/lbx/barcode"
  xmlns:table="http://schemas.brother.info/ptouch/2007/lbx/table"
  xmlns:cable="http://schemas.brother.info/ptouch/2007/lbx/cable">
  <pt:body>
    <style:sheet name="S">
      <style:paper width="68.03pt" height="240pt" orientation="landscape" autoLength="false" />
      <pt:objects>
        <barcode:barcode>
          <pt:objectStyle x="4pt" y="4pt" width="20pt" height="20pt" angle="0" />
          <barcode:barcodeStyle protocol="QRCODE" /><barcode:qrcodeStyle model="1" eccLevel="15%" version="3" />
          <pt:data>M1</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="28pt" y="4pt" width="20pt" height="20pt" angle="0" />
          <barcode:barcodeStyle protocol="MICROQRCODE" /><barcode:qrcodeStyle eccLevel="15%" version="2" />
          <pt:data>M2</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="52pt" y="4pt" width="30pt" height="14pt" angle="0" />
          <barcode:barcodeStyle protocol="RMQRCODE" />
          <pt:data>RMQR</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="86pt" y="4pt" width="28pt" height="14pt" angle="0" />
          <barcode:barcodeStyle protocol="PDF417" /><barcode:pdf417Style model="micro" column="2" row="8" />
          <pt:data>MPDF</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="118pt" y="4pt" width="22pt" height="22pt" angle="0" />
          <barcode:barcodeStyle protocol="MAXICODE" /><barcode:maxicodeStyle model="4" />
          <pt:data>MAXI</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="144pt" y="4pt" width="22pt" height="22pt" angle="0" />
          <barcode:barcodeStyle protocol="DATAMATRIX" /><barcode:datamatrixStyle model="rectangular" />
          <pt:data>DM</pt:data>
        </barcode:barcode>
        <barcode:barcode>
          <pt:objectStyle x="170pt" y="4pt" width="40pt" height="18pt" angle="0" />
          <barcode:barcodeStyle protocol="RSS" /><barcode:rssStyle model="RSSExpandedStacked" autoAdd01="true" segments="4" />
          <pt:data>0112345678901231</pt:data>
        </barcode:barcode>
        <cable:cable>
          <pt:objectStyle x="4pt" y="34pt" width="80pt" height="24pt" angle="0" />
          <table:cells>
            <table:cell addressX="1" addressY="1" spanX="1" spanY="1">
              <text:text>
                <pt:objectStyle x="4pt" y="34pt" width="80pt" height="24pt" angle="0" />
                <text:ptFontInfo><text:logFont name="Arial" weight="400" /><text:fontExt size="8pt" textColor="#000000" /></text:ptFontInfo>
                <pt:data>CABLE-A1</pt:data>
              </text:text>
            </table:cell>
          </table:cells>
        </cable:cable>
      </pt:objects>
    </style:sheet>
  </pt:body>
</pt:document>"##;

    let res = label_import::identify("barcodes.xml", xml.as_bytes()).unwrap();
    let doc = assert_valid_doc(&res);
    let objs = doc["objects"].as_array().unwrap();
    for expected in [
        "QR_CODE_MODEL_1",
        "MICRO_QR_CODE",
        "RMQR_CODE",
        "MICRO_PDF_417",
        "MAXICODE",
        "DATA_MATRIX",
        "GS1_DATABAR_EXPANDED_STACKED",
    ] {
        assert!(
            objs.iter()
                .any(|o| o["type"] == "barcode" && o["symbology"] == expected),
            "missing symbology {expected}"
        );
    }
    assert!(
        objs.iter()
            .any(|o| o["type"] == "text" && o["text"] == "CABLE-A1")
    );
    assert!(has_warning(&res, "线缆自动排版"));
}

#[test]
fn brother_lbl_ole2_is_explicitly_identified_as_legacy_unsupported() {
    let mut cur = Cursor::new(Vec::new());
    {
        let mut comp = cfb::CompoundFile::create(&mut cur).unwrap();
        let mut s = comp.create_stream("Contents").unwrap();
        s.write_all(b"TP \x04legacy-body").unwrap();
        comp.flush().unwrap();
    }
    let bytes = cur.into_inner();
    let res = label_import::identify("old_label.lbl", &bytes).unwrap();
    assert_eq!(res["format"], "brother_lbl");
    assert_eq!(res["identification"], "observed_ole2_signature");
    assert_eq!(res["editable"], false);
    assert_eq!(res["supported"], false);
    assert!(res["document"].is_null());
    assert!(has_warning(&res, "LBL"));
}

#[test]
fn brother_lbx_null_pen_table_maps_to_borderless_regional_borders() {
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<pt:document xmlns:pt="http://schemas.brother.info/ptouch/2007/lbx/main"
  xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style"
  xmlns:text="http://schemas.brother.info/ptouch/2007/lbx/text"
  xmlns:table="http://schemas.brother.info/ptouch/2007/lbx/table">
  <pt:body>
    <style:sheet name="S">
      <style:paper width="68.03pt" height="170pt" orientation="landscape" autoLength="false" />
      <pt:objects>
        <table:table>
          <pt:objectStyle x="4pt" y="4pt" width="120pt" height="40pt" angle="0">
            <pt:pen style="NULL" />
          </pt:objectStyle>
          <table:gridPosition x="0pt 60pt 120pt" y="0pt 20pt 40pt" />
          <table:cells>
            <table:cell addressX="1" addressY="1" spanX="1" spanY="1">
              <text:text>
                <pt:objectStyle x="4pt" y="4pt" width="60pt" height="20pt" angle="0" />
                <text:ptFontInfo><text:logFont name="Arial" weight="400" /><text:fontExt size="8pt" textColor="#000000" /></text:ptFontInfo>
                <pt:data>A1</pt:data>
              </text:text>
            </table:cell>
          </table:cells>
        </table:table>
      </pt:objects>
    </style:sheet>
  </pt:body>
</pt:document>"##;
    let res = label_import::identify("borderless.xml", xml.as_bytes()).unwrap();
    let doc = assert_valid_doc(&res);
    let tg = &doc["table_groups"][0];
    assert_eq!(tg["borders"]["outer"]["style"], "none");
    assert_eq!(tg["borders"]["inner_h"]["style"], "none");
    assert_eq!(tg["borders"]["inner_v"]["style"], "none");
}
