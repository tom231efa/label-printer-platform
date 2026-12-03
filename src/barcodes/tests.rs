use super::*;
use rxing::{
    BinaryBitmap, Luma8LuminanceSource, Reader, common::HybridBinarizer, oned::Code39Reader,
};

fn base_input(symbology: &str, text: &str) -> BarcodeInput {
    BarcodeInput {
        symbology: symbology.into(),
        text: text.into(),
        scale: Some(3),
        height: Some(80),
        ..Default::default()
    }
}

#[test]
fn qr_chinese_and_code128_roundtrip() {
    for (sym, text) in [("QR_CODE", "设备编号-001"), ("CODE_128", "ASSET-00001")] {
        let (png, w, h) = generate(&base_input(sym, text)).unwrap();
        let luma = image::load_from_memory(&png).unwrap().to_luma8();
        assert!(luma.as_raw().iter().all(|v| matches!(v, 0 | 255)));
        let read = rxing::helpers::detect_in_luma(luma.into_raw(), w, h, None).unwrap();
        assert_eq!(read.getText(), text);
        let via_platform = decode(&png).unwrap();
        assert!(
            via_platform["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["text"] == text)
        );
    }
}

#[test]
fn checksum_and_unknown_types_are_not_silently_corrected() {
    for (sym, text) in [
        ("EAN_13", "123"),
        ("EAN_13", "1234567890120"),
        ("UNKNOWN", "abc"),
        ("GS1_DATABAR", "09506000134376"),
    ] {
        assert!(generate(&base_input(sym, text)).is_err(), "{sym}:{text}");
    }
}

#[test]
fn locally_shadowed_qr_preserves_detail_for_hybrid_binarization() {
    let text = "阴影下仍可识别-设备00042";
    let (clean, width, height) = generate(&BarcodeInput {
        symbology: "QR_CODE".into(),
        text: text.into(),
        scale: Some(6),
        height: Some(80),
        ..Default::default()
    })
    .unwrap();
    let clean = image::load_from_memory(&clean).unwrap().to_luma8();
    let shadowed = GrayImage::from_fn(width, height, |x, y| {
        let illumination = 60 + 150 * x / (width - 1);
        Luma([if clean[(x, y)][0] == 0 {
            (illumination * 35 / 100) as u8
        } else {
            illumination as u8
        }])
    });
    let mut source = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(shadowed)
        .write_to(&mut source, ImageFormat::Png)
        .unwrap();
    let source = source.into_inner();
    let result = decode(&source).unwrap();
    assert!(
        result["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["text"] == text),
        "{result}"
    );
    let globally_binary = crate::imaging::convert(
        &source,
        &crate::imaging::ImageSettings {
            algorithm: "otsu".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let lost = image::load_from_memory(&globally_binary.png)
        .unwrap()
        .into_luma8();
    let old_results =
        rxing::helpers::detect_multiple_in_luma(lost.into_raw(), width, height).unwrap_or_default();
    assert!(
        old_results.iter().all(|r| r.getText() != text),
        "fixture must expose information lost by global thresholding"
    );
}

#[test]
fn barcode_image_pixel_limit_is_enforced_during_shared_decode() {
    let mut source = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(GrayImage::from_pixel(2001, 2000, Luma([255])))
        .write_to(&mut source, ImageFormat::Png)
        .unwrap();
    let error = decode(source.get_ref()).unwrap_err();
    assert!(error.to_string().contains("图片尺寸过大"));
}

#[test]
fn gs1_128_start_and_variable_field_separator_roundtrip() {
    let example = "01095060001343761722122510ABCDEF<GS>211234";
    let (png, _, _) = generate(&base_input("GS1_128", example)).unwrap();
    let decoded = decode(&png).unwrap();
    let item = decoded["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["symbology"] == "GS1_128")
        .expect("FNC1 must identify GS1-128");
    assert_eq!(item["symbology_identifier"], "]C1");
    assert_eq!(item["gs1"], true);
    assert_eq!(item["text"], example.replace("<GS>", "\u{1d}"));
    assert_eq!(item["display_text"], example);
    assert_eq!(
        gs1_content(&example.replace("<GS>", "\u{1d}")).unwrap(),
        gs1_content(example).unwrap()
    );
}

#[test]
fn gs1_does_not_guess_hri_or_ai_semantics() {
    for text in [
        "(01)09506000134376",
        "10LOT<GS>",
        "<GS>10LOT",
        "10LOT<GS><GS>21ID",
        "10\u{f1}LOT",
        "ABCDEFGHIJ",
    ] {
        assert!(gs1_content(text).is_err(), "{text:?}");
    }
    assert!(gs1_content(&format!("10{}", "A".repeat(47))).is_err());
    let (png, _, _) = generate(&base_input("CODE_128", "]C1LITERAL")).unwrap();
    let decoded = decode(&png).unwrap();
    assert_eq!(decoded["results"][0]["symbology"], "CODE_128");
    assert_eq!(decoded["results"][0]["gs1"], false);
}

#[test]
fn qr_ec_version_and_charset_gb2312_gbk_roundtrip() {
    let chinese = "设备编号-测试01";
    for charset in ["UTF-8", "GB2312", "GBK", "GB18030"] {
        let out = generate_detailed(&BarcodeInput {
            symbology: "QR_CODE".into(),
            text: chinese.into(),
            scale: Some(3),
            qr_ec_level: Some("H".into()),
            qr_version: Some(4),
            charset: Some(charset.into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(out.width, (33 + 4 * 2) * 3);
        let decoded = decode(&out.png).unwrap();
        assert!(
            decoded["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["symbology"] == "QR_CODE" && r["text"] == chinese),
            "charset {charset} failed: {decoded}"
        );
    }
    assert!(
        generate(&BarcodeInput {
            symbology: "QR_CODE".into(),
            text: chinese.into(),
            charset: Some("ISO-8859-1".into()),
            ..Default::default()
        })
        .is_err()
    );
    assert!(
        generate(&BarcodeInput {
            symbology: "QR_CODE".into(),
            text: "A".repeat(40),
            qr_ec_level: Some("H".into()),
            qr_version: Some(1),
            ..Default::default()
        })
        .is_err()
    );
}

#[test]
fn data_matrix_square_and_rectangle_roundtrip() {
    let text = "ABC123456";
    let sq = generate_detailed(&BarcodeInput {
        symbology: "DATA_MATRIX".into(),
        text: text.into(),
        scale: Some(3),
        dm_shape: Some("square".into()),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(sq.width, sq.height);
    let rect = generate_detailed(&BarcodeInput {
        symbology: "DATA_MATRIX".into(),
        text: text.into(),
        scale: Some(3),
        dm_shape: Some("rectangle".into()),
        ..Default::default()
    })
    .unwrap();
    assert!(
        rect.width > rect.height,
        "expected rectangle: {}x{}",
        rect.width,
        rect.height
    );
    for png in [sq.png, rect.png] {
        let decoded = decode(&png).unwrap();
        assert!(
            decoded["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["symbology"] == "DATA_MATRIX" && r["text"] == text),
            "{decoded}"
        );
    }
}

#[test]
fn pdf417_cols_rows_ec_and_truncated_roundtrip() {
    let text = "LABEL-PDF417-TEST-2026";
    let standard = generate_detailed(&BarcodeInput {
        symbology: "PDF_417".into(),
        text: text.into(),
        scale: Some(2),
        pdf417_cols: Some(4),
        pdf417_rows: Some(12),
        pdf417_ec_level: Some(3),
        pdf417_compact: Some(false),
        ..Default::default()
    })
    .unwrap();
    let compact = generate_detailed(&BarcodeInput {
        symbology: "PDF_417".into(),
        text: text.into(),
        scale: Some(2),
        pdf417_cols: Some(4),
        pdf417_rows: Some(12),
        pdf417_ec_level: Some(3),
        pdf417_compact: Some(true),
        ..Default::default()
    })
    .unwrap();
    assert!(
        compact.width < standard.width,
        "truncated PDF417 must be narrower than standard: {} vs {}",
        compact.width,
        standard.width
    );
    for (label, png) in [("standard", standard.png), ("truncated", compact.png)] {
        let decoded = decode(&png).unwrap();
        assert!(
            decoded["results"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["symbology"] == "PDF_417" && r["text"] == text),
            "PDF417 {label} decode failed: {decoded}"
        );
    }
}

#[test]
fn oned_check_digit_wide_ratio_and_nw7_guards_roundtrip() {
    let c39 = generate_detailed(&BarcodeInput {
        symbology: "CODE_39".into(),
        text: "CODE39".into(),
        scale: Some(2),
        height: Some(60),
        check_digit: Some(true),
        wide_ratio: Some(3.0),
        include_text: true,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(c39.hri_text.as_deref(), Some("*CODE39W*"));
    let luma = image::load_from_memory(&c39.png).unwrap().to_luma8();
    let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(
        Luma8LuminanceSource::new(luma.into_raw(), c39.width, c39.height).unwrap(),
    ));
    let verified = Code39Reader::with_use_check_digit(true)
        .decode(&mut bitmap)
        .expect("Mod-43 check digit must verify");
    assert_eq!(verified.getText(), "CODE39");

    let itf = generate_detailed(&BarcodeInput {
        symbology: "ITF".into(),
        text: "0012345678901".into(),
        scale: Some(2),
        height: Some(60),
        check_digit: Some(true),
        wide_ratio: Some(2.5),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(itf.hri_text.as_deref(), Some("00123456789012"));
    let decoded_itf = decode(&itf.png).unwrap();
    assert!(
        decoded_itf["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["symbology"] == "ITF" && r["text"] == "00123456789012"),
        "{decoded_itf}"
    );
    assert!(
        generate(&BarcodeInput {
            symbology: "ITF".into(),
            text: "00123456789012".into(),
            scale: Some(3),
            wide_ratio: Some(2.5),
            ..Default::default()
        })
        .is_err()
    );

    let nw7 = generate_detailed(&BarcodeInput {
        symbology: "CODABAR".into(),
        text: "123456".into(),
        scale: Some(2),
        height: Some(60),
        check_digit: Some(true),
        wide_ratio: Some(3.0),
        nw7_start_code: Some("T".into()),
        nw7_stop_code: Some("*".into()),
        include_text: true,
        ..Default::default()
    })
    .unwrap();
    assert!(nw7.hri_text.as_deref().unwrap().starts_with('T'));
    assert!(nw7.hri_text.as_deref().unwrap().ends_with('*'));
    let decoded_nw7 = decode(&nw7.png).unwrap();
    assert!(
        decoded_nw7["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["symbology"] == "CODABAR"
                && r["text"].as_str().unwrap().starts_with("123456")),
        "{decoded_nw7}"
    );
}

#[test]
fn mm_sizing_quantizes_at_dpi_and_rejects_invalid_combinations() {
    let out = generate_detailed(&BarcodeInput {
        symbology: "CODE_128".into(),
        text: "MM-TEST-01".into(),
        dpi: Some(300),
        narrow_bar_mm: Some(0.254),
        bar_height_mm: Some(10.16),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(out.effective_scale, 3);
    assert_eq!(out.effective_height, 120);

    let invalid_cases = vec![
        BarcodeInput {
            symbology: "CODE_128".into(),
            text: "ABC".into(),
            narrow_bar_mm: Some(0.3),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "CODE_128".into(),
            text: "ABC".into(),
            scale: Some(3),
            dpi: Some(300),
            narrow_bar_mm: Some(0.3),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "EAN_13".into(),
            text: "123456789012".into(),
            check_digit: Some(false),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "CODE_128".into(),
            text: "ABC".into(),
            wide_ratio: Some(3.0),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "GS1_DATABAR_EXPANDED".into(),
            text: "1012A".into(),
            stacked_segments: Some(4),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "GS1_DATABAR_EXPANDED_STACKED".into(),
            text: "1012A".into(),
            stacked_segments: Some(3),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "DATA_MATRIX".into(),
            text: "ABC".into(),
            qr_ec_level: Some("H".into()),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "QR_CODE".into(),
            text: "ABC".into(),
            include_text: true,
            ..Default::default()
        },
        BarcodeInput {
            symbology: "QR_CODE".into(),
            text: "ABC".into(),
            dpi: Some(300),
            bar_height_mm: Some(10.0),
            ..Default::default()
        },
        BarcodeInput {
            symbology: "PDF_417".into(),
            text: "ABC".into(),
            pdf417_cols: Some(30),
            pdf417_rows: Some(40),
            ..Default::default()
        },
    ];
    for case in invalid_cases {
        assert!(
            generate(&case).is_err(),
            "expected error for {}",
            case.symbology
        );
    }
}

#[test]
fn legacy_minimal_json_payload_remains_backward_compatible() {
    let legacy: BarcodeInput = serde_json::from_value(json!({
        "symbology": "CODE_128",
        "text": "LEGACY-001",
        "scale": 3,
        "height": 60,
        "include_text": false
    }))
    .unwrap();
    let (png, w, h) = generate(&legacy).unwrap();
    assert_eq!(h, 72);
    let decoded = decode(&png).unwrap();
    assert_eq!(decoded["results"][0]["text"], "LEGACY-001");
    assert!(w > 100);
}

fn measure_ink_margins(png: &[u8]) -> (u32, u32, u32, u32, u32, u32) {
    let luma = image::load_from_memory(png).unwrap().to_luma8();
    let (w, h) = luma.dimensions();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0_u32, 0_u32);
    for y in 0..h {
        for x in 0..w {
            if luma[(x, y)][0] < 128 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    assert!(min_x <= max_x && min_y <= max_y, "blank barcode image");
    (w, h, min_x, w - 1 - max_x, min_y, h - 1 - max_y)
}

#[test]
fn standard_quiet_zones_without_double_padding() {
    let scale = 2_u32;

    // QR Code: ISO/IEC 18004 specifies 4X quiet zone on all 4 sides (21 + 8 = 29 modules for V1).
    let qr = generate_detailed(&BarcodeInput {
        symbology: "QR_CODE".into(),
        text: "12345678".into(),
        scale: Some(scale),
        ..Default::default()
    })
    .unwrap();
    let (w, h, l, r, t, b) = measure_ink_margins(&qr.png);
    assert_eq!((w, h), (29 * scale, 29 * scale), "QR V1 must be 29*scale");
    assert_eq!((l, r, t, b), (4 * scale, 4 * scale, 4 * scale, 4 * scale));

    // PDF417: ISO/IEC 15438 specifies 2X quiet zone on all 4 sides (not rxing 30X + 4X).
    let pdf = generate_detailed(&BarcodeInput {
        symbology: "PDF_417".into(),
        text: "PDF417-STANDARD-DATA-2026".into(),
        scale: Some(scale),
        ..Default::default()
    })
    .unwrap();
    let (_, _, l, r, t, b) = measure_ink_margins(&pdf.png);
    assert_eq!((l, r, t, b), (2 * scale, 2 * scale, 2 * scale, 2 * scale));

    // Data Matrix: ISO/IEC 16022 specifies 1X quiet zone on all 4 sides.
    let dm = generate_detailed(&BarcodeInput {
        symbology: "DATA_MATRIX".into(),
        text: "DM-SQUARE-2026".into(),
        scale: Some(scale),
        dm_shape: Some("square".into()),
        ..Default::default()
    })
    .unwrap();
    let (_, _, l, r, t, b) = measure_ink_margins(&dm.png);
    assert_eq!((l, r, t, b), (scale, scale, scale, scale));

    // Aztec: 1X tight quiet zone on all 4 sides.
    let aztec = generate_detailed(&BarcodeInput {
        symbology: "AZTEC".into(),
        text: "AZTEC-LABEL-2026".into(),
        scale: Some(scale),
        ..Default::default()
    })
    .unwrap();
    let (_, _, l, r, t, b) = measure_ink_margins(&aztec.png);
    assert_eq!((l, r, t, b), (scale, scale, scale, scale));

    // 1D rxing symbologies: symmetric 10X horizontal quiet zones, compact vertical padding.
    for (sym, text) in [
        ("CODE_128", "12345678"),
        ("EAN_13", "690123456789"),
        ("UPC_A", "03600029145"),
        ("CODE_39", "LABEL-39"),
        ("ITF", "12345678"),
    ] {
        let out = generate_detailed(&BarcodeInput {
            symbology: sym.into(),
            text: text.into(),
            scale: Some(scale),
            height: Some(60),
            include_text: false,
            ..Default::default()
        })
        .unwrap();
        let (_, _, l, r, t, b) = measure_ink_margins(&out.png);
        assert_eq!(
            (l, r),
            (10 * scale, 10 * scale),
            "{sym} must have symmetric 10X quiet zones"
        );
        assert_eq!(t, b, "{sym} vertical padding must be symmetric");
        assert!(t <= 6, "{sym} vertical padding {t} too large");
        let decoded = decode(&out.png).unwrap();
        assert!(
            !decoded["results"].as_array().unwrap().is_empty(),
            "{sym} failed to decode with compact quiet zone"
        );
    }

    // 1D with HRI text: tight gap between bars and HRI (not double-padded by quiet_y + gap).
    let with_hri = generate_detailed(&BarcodeInput {
        symbology: "CODE_128".into(),
        text: "12345678".into(),
        scale: Some(scale),
        height: Some(50),
        include_text: true,
        ..Default::default()
    })
    .unwrap();
    let (_, h_hri, _, _, top_hri, bot_hri) = measure_ink_margins(&with_hri.png);
    assert_eq!(top_hri, bot_hri);
    // Bars (50) + gap (<=6) + 7*2 (14) + top + bottom (<=12) <= 82 px.
    assert!(
        h_hri <= 82,
        "1D HRI total height {h_hri} still includes redundant vertical dead space"
    );
}
