//! Integration tests for ColorCapability, multi-color imaging & payload pipelines,
//! protocol encoder readiness (VC-500W full-color RGB24 & QL-8xx black/red two-color),
//! monochrome byte-level invariance, and 8-bit DeviceRGB FlateDecode color PDF export.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::ZlibDecoder;
use image::{ImageEncoder, ImageFormat, Luma, Rgb, RgbImage, Rgba, RgbaImage};
use label_printer_platform::{
    AppState, api,
    config::Config,
    imaging::{
        self, BICOLOR_BLACK_RGB, BICOLOR_RED_RGB, BICOLOR_WHITE_RGB, BicolorImageOptions,
        BicolorSeparationMode, ColorCapability, ColorImageOptions, ImageSettings,
        composite_over_white, prepare_bicolor_image, prepare_fullcolor_image,
        separate_bicolor_rgba,
    },
    model::{Printer, PrinterInput},
    native_color::{decode_pages_for_capability, validate_page_for_capability},
    native_payload, pdf_export,
    print_profiles::{
        self, PrintProfile, brother_options, epson_options, fbpl_options, ql_options,
    },
    print_settings::{PrintMode, PrintSettings},
    protocol::{
        brother_ql::{self, QL_820NWB, QlCompression, QlPrintOptions},
        brother_vc500w::{
            self, Vc500wConfig, Vc500wImageInput, Vc500wMediaModeInfo, Vc500wOrientation,
            Vc500wPageInput, Vc500wPrintOptions, Vc500wWirePrintMode,
        },
    },
};
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use tower::ServiceExt;

fn test_app() -> (AppState, Router, String) {
    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    let auth = format!("Bearer {token}");
    (state.clone(), api::router(state), auth)
}

async fn send_json(
    app: &Router,
    auth: &str,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8080")
        .header(header::AUTHORIZATION, auth);
    let req_body = if let Some(v) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(v.to_string())
    } else {
        Body::empty()
    };
    let resp = app
        .clone()
        .oneshot(builder.body(req_body).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 16 * 1024 * 1024).await.unwrap();
    let val = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}));
    (status, val)
}

fn sample_printer(
    adapter: &str,
    manufacturer: &str,
    model: &str,
    width: Option<u8>,
    endpoint: &str,
) -> Printer {
    Printer {
        id: uuid::Uuid::new_v4().to_string(),
        config: PrinterInput {
            name: format!("{model}-test"),
            manufacturer: manufacturer.into(),
            model: model.into(),
            location: String::new(),
            adapter: adapter.into(),
            endpoint: endpoint.into(),
            web_url: None,
            media_width_mm: width,
            enabled: true,
        },
        capabilities: Value::Null,
        status: "ready".into(),
        last_seen: None,
        last_error: None,
        created_at: 1_700_000_000,
    }
}

fn encode_rgba_png(img: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    out
}

fn encode_rgb_png(img: &RgbImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

fn encode_luma_png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(pixels, width, height, image::ExtendedColorType::L8)
        .unwrap();
    out
}

#[tokio::test]
async fn color_capability_exposed_across_apis_and_monochrome_adapters_reject_color_settings() {
    // 1. Serde wire names match frontend/design contract verbatim.
    assert_eq!(
        serde_json::to_value(ColorCapability::Monochrome1Bit).unwrap(),
        json!("monochrome_1bit")
    );
    assert_eq!(
        serde_json::to_value(ColorCapability::BiColorBlackRed).unwrap(),
        json!("bicolor_black_red")
    );
    assert_eq!(
        serde_json::to_value(ColorCapability::FullColorRgb24).unwrap(),
        json!("full_color_rgb24")
    );

    // 2. Default PrintSettings JSON omits all new optional color fields (byte-compatible with mono).
    let default_json = serde_json::to_value(PrintSettings::default()).unwrap();
    let obj = default_json.as_object().unwrap();
    for key in ["two_color", "brightness", "color_balance", "bicolor_dither"] {
        assert!(!obj.contains_key(key), "default JSON must omit {key}");
    }

    // 3. validate_shape rejects out-of-range brightness & color_balance.
    let mut bad = PrintSettings {
        brightness: Some(4),
        ..Default::default()
    };
    assert!(bad.validate_shape().is_err());
    bad.brightness = Some(0);
    bad.color_balance = Some([-4, 0, 1]);
    assert!(bad.validate_shape().is_err());
    bad.color_balance = Some([-3, 0, 3]);
    assert!(bad.validate_shape().is_ok());

    // 4. API endpoints expose color_capability == "monochrome_1bit" for all existing models.
    let (state, app, auth) = test_app();
    let p_pt = state
        .store
        .add_printer(
            sample_printer(
                "brother_raster",
                "Brother",
                "PT-P950NW",
                Some(24),
                "tcp://192.168.80.10:9100",
            )
            .config,
        )
        .unwrap();
    let p_ql = state
        .store
        .add_printer(
            sample_printer(
                "brother_ql",
                "Brother",
                "QL-820NWB",
                Some(62),
                "tcp://192.168.80.11:9100",
            )
            .config,
        )
        .unwrap();
    let p_fbpl = sample_printer(
        "brother_fbpl",
        "Brother",
        "TD-4420TN",
        Some(60),
        "tcp://192.168.80.12:9100",
    );

    let (st, models_val) = send_json(&app, &auth, Method::GET, "/api/models", None).await;
    assert_eq!(st, StatusCode::OK);
    let native_rows: Vec<_> = models_val
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["native"] == true)
        .collect();
    assert!(!native_rows.is_empty());
    for row in native_rows {
        let model = row["model"].as_str().unwrap();
        let expected = match model {
            "VC-500W" => "full_color_rgb24",
            "QL-800" | "QL-810W" | "QL-820NWB" | "QL-2110" | "QL-2140NW" | "QL-2150NWB" => {
                "bicolor_black_red"
            }
            _ => "monochrome_1bit",
        };
        assert_eq!(row["color_capability"], expected, "model {model}");
    }

    let (st, printers_val) = send_json(&app, &auth, Method::GET, "/api/printers", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(printers_val.as_array().unwrap().len(), 2);
    for p in printers_val.as_array().unwrap() {
        assert_eq!(p["color_capability"], "monochrome_1bit");
    }

    let (st, overview_val) = send_json(&app, &auth, Method::GET, "/api/overview", None).await;
    assert_eq!(st, StatusCode::OK);
    for p in overview_val["printers"].as_array().unwrap() {
        assert_eq!(p["color_capability"], "monochrome_1bit");
    }

    for id in [&p_pt.id, &p_ql.id] {
        let (st, caps) = send_json(
            &app,
            &auth,
            Method::GET,
            &format!("/api/printers/{id}/print-capabilities"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "capabilities error: {caps}");
        assert_eq!(caps["color_capability"], "monochrome_1bit");
        for mode in caps["modes"].as_array().unwrap() {
            assert_eq!(mode["color_capability"], "monochrome_1bit");
        }
    }

    // 5. All monochrome adapters reject full-color and two-color settings.
    let color_mutations: [fn(&mut PrintSettings); 5] = [
        |s| s.mode = PrintMode::Vivid,
        |s| s.brightness = Some(1),
        |s| s.color_balance = Some([1, 0, -1]),
        |s| s.two_color = Some(true),
        |s| s.bicolor_dither = Some(true),
    ];
    for mutate in &color_mutations {
        let mut s_pt = print_profiles::defaults(&p_pt).unwrap();
        mutate(&mut s_pt);
        assert!(brother_options(&s_pt, &p_pt).is_err());

        let mut s_ql = print_profiles::defaults(&p_ql).unwrap();
        mutate(&mut s_ql);
        assert!(ql_options(&s_ql, &p_ql).is_err());

        let mut s_fbpl = print_profiles::defaults(&p_fbpl).unwrap();
        mutate(&mut s_fbpl);
        assert!(fbpl_options(&s_fbpl, &p_fbpl).is_err());

        let mut s_ep = PrintSettings {
            mode: PrintMode::Fast,
            ..Default::default()
        };
        mutate(&mut s_ep);
        assert!(epson_options("LW-Z5000", &s_ep).is_err());
    }
}

#[test]
fn monochrome_pipeline_payload_and_pdf_remain_byte_for_byte_identical() {
    // 1. Exact native_payload envelope bytes unchanged.
    let page = encode_luma_png(4, 2, &[0, 255, 0, 255, 255, 0, 255, 0]);
    let packed = native_payload::pack(std::slice::from_ref(&page)).unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(b"LPJP\x01\0\0\0");
    expected.extend_from_slice(&1_u16.to_be_bytes());
    expected.extend_from_slice(&(page.len() as u32).to_be_bytes());
    expected.extend_from_slice(&page);
    assert_eq!(packed, expected);
    assert_eq!(
        native_payload::unpack(&packed).unwrap(),
        vec![page.as_slice()]
    );

    // 2. Monochrome imaging::convert produces pure 0/255 L8 pixels deterministically.
    let src = encode_rgb_png(&RgbImage::from_fn(8, 4, |x, _| {
        if x < 4 {
            Rgb([10, 10, 10])
        } else {
            Rgb([240, 240, 240])
        }
    }));
    let r1 = imaging::convert(&src, &ImageSettings::default()).unwrap();
    let r2 = imaging::convert(&src, &ImageSettings::default()).unwrap();
    assert_eq!(r1.png, r2.png);
    let gray = image::load_from_memory(&r1.png).unwrap().into_luma8();
    assert!(gray.pixels().all(|Luma([v])| *v == 0 || *v == 255));

    // 3. Default pdf_export emits 1-bit DeviceGray and still rejects gray pixels.
    let mono_pdf = pdf_export::export(&pdf_export::PdfInput {
        pages: vec![pdf_export::PdfPage::new(STANDARD.encode(&page), 50.0, 18.0)],
        ..Default::default()
    })
    .unwrap();
    let text = String::from_utf8_lossy(&mono_pdf);
    assert!(text.contains("/BitsPerComponent 1"));
    assert!(text.contains("/ColorSpace /DeviceGray"));

    let gray_png = encode_luma_png(2, 2, &[128; 4]);
    let err = pdf_export::export(&pdf_export::PdfInput {
        pages: vec![pdf_export::PdfPage::new(
            STANDARD.encode(&gray_png),
            50.0,
            18.0,
        )],
        ..Default::default()
    })
    .unwrap_err();
    assert!(err.to_string().contains("纯黑白"));
}

#[test]
fn bicolor_separation_matches_frontend_color_ops_and_protocol_classifier_pixel_for_pixel() {
    // 1. Exact boundary cases from frontend/color-editor/src/model/color-ops.test.ts.
    let cases = [
        ([0, 0, 0, 255], (true, false)),
        ([255, 0, 0, 255], (false, true)),
        ([255, 0, 0, 0], (false, false)),
        ([214, 40, 40, 255], (false, true)),
        ([255, 255, 255, 255], (false, false)),
        ([128, 64, 64, 255], (false, true)),
        ([128, 65, 64, 255], (true, false)),
        ([127, 0, 0, 255], (true, false)),
        ([255, 128, 128, 255], (false, false)),
        ([255, 0, 0, 128], (false, true)),
        ([255, 0, 0, 127], (false, false)),
        ([127, 127, 127, 255], (true, false)),
        ([128, 128, 128, 255], (false, false)),
        ([255, 255, 0, 255], (false, false)),
        ([0, 0, 255, 255], (true, false)),
    ];
    for (rgba, expected) in cases {
        assert_eq!(
            brother_ql::classify_two_color_pixel(rgba),
            expected,
            "rgba={rgba:?}"
        );
    }
    assert_eq!(composite_over_white([255, 0, 0, 128]), [255, 127, 127]);
    assert_eq!(composite_over_white([255, 0, 0, 127]), [255, 128, 128]);

    // 2. Mutual exclusion across sampled RGBA space.
    for r in [0, 64, 127, 128, 192, 255] {
        for g in [0, 64, 127, 128, 192, 255] {
            for b in [0, 64, 127, 128, 192, 255] {
                for a in [0, 127, 128, 255] {
                    let (bk, rd) = brother_ql::classify_two_color_pixel([r, g, b, a]);
                    assert!(
                        !(bk && rd),
                        "mutual exclusion failed for {:?}",
                        [r, g, b, a]
                    );
                }
            }
        }
    }

    // 3. Threshold 3x1 fixture matches frontend test verbatim.
    let input = [0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0];
    let sep = separate_bicolor_rgba(&input, 3, 1, BicolorSeparationMode::Threshold).unwrap();
    assert_eq!(sep.black_plane, vec![1, 0, 0]);
    assert_eq!(sep.red_plane, vec![0, 1, 0]);
    assert_eq!(sep.preview_rgb, vec![0, 0, 0, 214, 40, 40, 255, 255, 255]);

    // 4. Dither neutral-gray protection: 4x4 mid-gray (128,128,128) emits zero red pixels.
    let gray_4x4 = [128_u8, 128, 128, 255].repeat(16);
    let gray_sep = separate_bicolor_rgba(&gray_4x4, 4, 4, BicolorSeparationMode::Dither).unwrap();
    let red_count: usize = gray_sep.red_plane.iter().map(|&v| usize::from(v)).sum();
    let black_count: usize = gray_sep.black_plane.iter().map(|&v| usize::from(v)).sum();
    assert_eq!(red_count, 0);
    assert!(black_count > 0 && black_count < 16);

    // 5. Dither preserves exact 3-color solids and produces mutually exclusive red+white on warm salmon.
    let exact = [0, 0, 0, 255, 214, 40, 40, 255, 255, 255, 255, 255];
    let exact_sep = separate_bicolor_rgba(&exact, 3, 1, BicolorSeparationMode::Dither).unwrap();
    assert_eq!(exact_sep.black_plane, vec![1, 0, 0]);
    assert_eq!(exact_sep.red_plane, vec![0, 1, 0]);

    let warm = [235_u8, 140, 140, 255].repeat(16);
    let warm_sep = separate_bicolor_rgba(&warm, 4, 4, BicolorSeparationMode::Dither).unwrap();
    assert!(warm_sep.red_plane.contains(&1));
    for i in 0..16 {
        assert_eq!(warm_sep.black_plane[i] & warm_sep.red_plane[i], 0);
        let rgb = [
            warm_sep.preview_rgb[i * 3],
            warm_sep.preview_rgb[i * 3 + 1],
            warm_sep.preview_rgb[i * 3 + 2],
        ];
        assert!(matches!(
            rgb,
            BICOLOR_WHITE_RGB | BICOLOR_BLACK_RGB | BICOLOR_RED_RGB
        ));
    }
}

#[test]
fn fullcolor_pipeline_feeds_directly_into_brother_vc500w_and_respects_40mib_budget() {
    // 1. Build a rich RGBA image (landscape 1000x500 -> 2:1 aspect for 50mm x 100mm VC-500W label).
    let rgba = RgbaImage::from_fn(200, 100, |x, y| {
        if x < 50 {
            Rgba([220, 30, 50, 255])
        } else if x < 100 {
            Rgba([30, 170, 80, 255])
        } else if x < 150 {
            Rgba([40, 90, 230, 255])
        } else if y < 50 {
            Rgba([255, 128, 0, 128]) // semi-transparent orange -> composites over white
        } else {
            Rgba([255, 255, 255, 0]) // transparent -> pure white
        }
    });
    let raw_png = encode_rgba_png(&rgba);
    let prepared = prepare_fullcolor_image(&raw_png, &ColorImageOptions::default()).unwrap();
    assert_eq!((prepared.width, prepared.height), (200, 100));
    assert_eq!(prepared.rgb24.len(), 200 * 100 * 3);
    // Verify alpha compositing on semi-transparent orange (x=160, y=10) and transparent (x=160, y=60).
    let idx_orange = (10 * 200 + 160) * 3;
    assert_eq!(
        &prepared.rgb24[idx_orange..idx_orange + 3],
        &composite_over_white([255, 128, 0, 128])
    );
    let idx_clear = (60 * 200 + 160) * 3;
    assert_eq!(&prepared.rgb24[idx_clear..idx_clear + 3], &[255, 255, 255]);

    // 2. Pack/unpack & validate through FullColorRgb24 capability with dynamic_geometry.
    let packed = native_payload::pack_for_capability(
        std::slice::from_ref(&prepared.png),
        ColorCapability::FullColorRgb24,
    )
    .unwrap();
    let unpacked =
        native_payload::unpack_for_capability(&packed, ColorCapability::FullColorRgb24).unwrap();
    assert_eq!(unpacked, vec![prepared.png.as_slice()]);

    let dynamic_profile = PrintProfile {
        adapter: "brother_vc500w".into(),
        model: "VC-500W".into(),
        id: PrintMode::Vivid,
        label: "鲜艳".into(),
        feed_dpi: 317,
        head_dpi: 320,
        printable_height_points: 640,
        min_length_dots: 640,
        max_length_dots: 5400,
        total_max_length_dots: 5400,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        actual_margin_mm: 0.0,
        tape_width_mm: 50.0,
        cross_min_margin_mm: 0.0,
        limitations: Vec::new(),
        upright_bitmap: false,
        dots_per_mm: None,
        label_width_mm: Some(50.0),
        label_length_mm: None,
        media_code: None,
        media_shape: Some("continuous".into()),
        length_offset_mm: None,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: Some(8192),
        max_bitmap_height_dots: Some(8192),
        color_capability: ColorCapability::FullColorRgb24,
        dynamic_geometry: true,
        label_shape: None,
    };
    let (vw, vh, mirrored) = validate_page_for_capability(
        unpacked[0],
        &dynamic_profile,
        ColorCapability::FullColorRgb24,
        true,
    )
    .unwrap();
    assert_eq!((vw, vh), (200, 100));
    let mirror_rgb = image::load_from_memory(&mirrored.unwrap())
        .unwrap()
        .into_rgb8();
    // Original left stripe (red [220,30,50]) is now on the right after horizontal flip.
    assert_eq!(mirror_rgb.get_pixel(199, 0).0, [220, 30, 50]);

    // 3. Feed directly into protocol::brother_vc500w::encode_job (both Encoded PNG and raw Rgb24).
    let mut cfg = Vc500wConfig {
        model_name: "VC-500W".into(),
        serial_number: "TESTVC01".into(),
        crossweb_dpi: 320,
        media_modes: vec![Vc500wMediaModeInfo {
            mode: Vc500wWirePrintMode::Vivid,
            speed: Some(0),
            lpi: Some(317),
        }],
        ..Vc500wConfig::default()
    };
    cfg.media_feature.cassette_type = Some("2".into()); // 50 mm roll
    let opts = Vc500wPrintOptions::default();

    let job_from_png = brother_vc500w::encode_job(
        &cfg,
        &[Vc500wPageInput::new(
            Vc500wImageInput::Encoded(unpacked[0]),
            Vc500wOrientation::Landscape,
        )],
        &opts,
    )
    .unwrap();
    let job_from_rgb = brother_vc500w::encode_job(
        &cfg,
        &[Vc500wPageInput::new(
            Vc500wImageInput::Rgb24 {
                width: prepared.width,
                height: prepared.height,
                pixels: &prepared.rgb24,
            },
            Vc500wOrientation::Landscape,
        )],
        &opts,
    )
    .unwrap();
    assert_eq!(job_from_png.total_dispatches(), 1);
    let (xml1, rgb1) = job_from_png.dispatch_payload(0).unwrap();
    let (xml2, rgb2) = job_from_rgb.dispatch_payload(0).unwrap();
    assert_eq!(xml1, xml2);
    assert_eq!(rgb1, rgb2);
    assert!(xml1.contains("<mode>vivid</mode>"));
    assert_eq!(job_from_png.pages[0].geometry.dst_width, 640);
    assert_eq!(
        rgb1.len(),
        640 * job_from_png.pages[0].geometry.dst_height as usize * 3
    );

    // 4. Verify 20 MiB mono vs 40 MiB color payload envelope & base64 decode budgets.
    let mut fake_7m = b"\x89PNG\r\n\x1a\n".to_vec();
    fake_7m.resize(7 * 1024 * 1024, 0);
    let four_pages = vec![fake_7m.clone(); 4]; // 28 MiB > 20 MiB mono, <= 40 MiB color
    assert!(native_payload::pack(&four_pages).is_err());
    let color_packed =
        native_payload::pack_for_capability(&four_pages, ColorCapability::FullColorRgb24).unwrap();
    assert_eq!(
        native_payload::unpack_for_capability(&color_packed, ColorCapability::FullColorRgb24)
            .unwrap()
            .len(),
        4
    );
    let six_pages = vec![fake_7m; 6]; // 42 MiB > 40 MiB color
    assert!(
        native_payload::pack_for_capability(&six_pages, ColorCapability::FullColorRgb24).is_err()
    );

    let b64_small = STANDARD.encode(&prepared.png);
    let (decoded_pages, bytes) =
        decode_pages_for_capability(vec![b64_small], 0, ColorCapability::FullColorRgb24).unwrap();
    assert_eq!(decoded_pages.len(), 1);
    assert_eq!(bytes, prepared.png.len());
}

#[test]
fn bicolor_pipeline_feeds_directly_into_brother_ql_two_color_encoder_pixel_for_pixel() {
    let media_62 = brother_ql::find_media(&QL_820NWB, "62").unwrap();
    let width = 200_u32;
    let height = media_62.printable_pins; // 696 px
    let right_margin = media_62.right_margin_pins;
    let line_bytes = QL_820NWB.line_bytes; // 90 bytes

    // Rich source image with pure black, pure red, neutral gray, warm salmon, and alpha edges.
    let src_img = RgbaImage::from_fn(width, height, |x, y| {
        if y < 120 {
            Rgba([0, 0, 0, 255])
        } else if y < 240 {
            Rgba([220, 35, 35, 255])
        } else if y < 360 {
            let v = ((x * 2) % 256) as u8;
            Rgba([v, v, v, 255]) // neutral gray gradient
        } else if y < 480 {
            Rgba([235, 140, 140, 255]) // warm salmon
        } else if y < 580 {
            Rgba([255, 0, 0, if x % 2 == 0 { 128 } else { 127 }])
        } else {
            Rgba([255, 255, 255, 255])
        }
    });
    let src_png = encode_rgba_png(&src_img);

    let ql_printer = sample_printer(
        "brother_ql",
        "Brother",
        "QL-820NWB",
        Some(62),
        "tcp://192.0.2.13:9100",
    );
    let mut bi_profile =
        print_profiles::profile(&ql_printer, &print_profiles::defaults(&ql_printer).unwrap())
            .unwrap();
    bi_profile.color_capability = ColorCapability::BiColorBlackRed;

    for mode in [
        BicolorSeparationMode::Threshold,
        BicolorSeparationMode::Dither,
    ] {
        let prepared = prepare_bicolor_image(
            &src_png,
            &BicolorImageOptions {
                mode,
                rotate_90_cw: false,
                target_width: None,
                target_height: None,
            },
        )
        .unwrap();
        assert_eq!((prepared.width, prepared.height), (width, height));

        // Pack/unpack & capability validation accept the 3-color preview PNG.
        let packed = native_payload::pack_for_capability(
            std::slice::from_ref(&prepared.png),
            ColorCapability::BiColorBlackRed,
        )
        .unwrap();
        let unpacked =
            native_payload::unpack_for_capability(&packed, ColorCapability::BiColorBlackRed)
                .unwrap();
        let (vw, vh, _) = validate_page_for_capability(
            unpacked[0],
            &bi_profile,
            ColorCapability::BiColorBlackRed,
            false,
        )
        .unwrap();
        assert_eq!((vw, vh), (width, height));

        // Encode directly through protocol::brother_ql::encode_job with two_color: true.
        let ql_opts = QlPrintOptions {
            two_color: true,
            compression: QlCompression::None,
            ..QlPrintOptions::default()
        };
        let encoded =
            brother_ql::encode_job(&QL_820NWB, &[unpacked[0]], media_62, &ql_opts).unwrap();
        assert_eq!(encoded.pages.len(), 1);

        // Locate paired `w 01 <90B>` + `w 02 <90B>` raster rows and verify pixel-for-pixel match!
        let wire = &encoded.pages[0];
        let mut cursor = wire
            .windows(3)
            .position(|w| w == [0x77, 0x01, line_bytes as u8])
            .expect("first w 01 black raster row");
        for x in 0..width {
            assert_eq!(&wire[cursor..cursor + 3], &[0x77, 0x01, line_bytes as u8]);
            let black_row = &wire[cursor + 3..cursor + 3 + line_bytes];
            cursor += 3 + line_bytes;
            assert_eq!(&wire[cursor..cursor + 3], &[0x77, 0x02, line_bytes as u8]);
            let red_row = &wire[cursor + 3..cursor + 3 + line_bytes];
            cursor += 3 + line_bytes;

            for y in 0..height {
                let pin = right_margin + y;
                let bit = 0x80 >> (pin % 8);
                let byte_idx = (pin / 8) as usize;
                let wire_black = u8::from(black_row[byte_idx] & bit != 0);
                let wire_red = u8::from(red_row[byte_idx] & bit != 0);
                let plane_idx = (y * width + x) as usize;
                assert_eq!(
                    (wire_black, wire_red),
                    (
                        prepared.black_plane[plane_idx],
                        prepared.red_plane[plane_idx]
                    ),
                    "mode={mode:?} mismatch at ({x}, {y})"
                );
            }
        }
        assert_eq!(
            wire[cursor], 0x1A,
            "print-with-feeding terminator follows last row"
        );
    }
}

#[tokio::test]
async fn color_pdf_export_embeds_8bit_device_rgb_flate_stream_with_exact_mm_geometry() {
    let (_state, app, auth) = test_app();
    let img = RgbaImage::from_fn(8, 4, |x, y| match (x % 4, y) {
        (0, _) => Rgba([214, 40, 40, 255]),
        (1, _) => Rgba([25, 160, 90, 255]),
        (2, _) => Rgba([30, 80, 220, 128]), // semi-transparent blue
        _ => Rgba([0, 0, 0, 255]),
    });
    let png = encode_rgba_png(&img);
    let b64 = STANDARD.encode(&png);

    // 1. Default omitted color_mode stays monochrome and rejects color PNG.
    let (st, err) = send_json(
        &app,
        &auth,
        Method::POST,
        "/api/export/pdf",
        Some(json!({"pages": [{"png_base64": b64, "width_mm": 50.0, "height_mm": 85.0}]})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(err["error"].as_str().unwrap().contains("纯黑白"));

    // 2. Explicit color_mode: "color" (and alias "bicolor_black_red") emits 8-bit DeviceRGB + FlateDecode.
    for mode in ["color", "full_color", "bicolor_black_red"] {
        let (st, resp) = send_json(
            &app,
            &auth,
            Method::POST,
            "/api/export/pdf",
            Some(json!({
                "color_mode": mode,
                "title": "彩色标签导出",
                "pages": [{"png_base64": b64, "width_mm": 50.0, "height_mm": 85.0}]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "mode={mode}: {resp}");
        assert_eq!(resp["pages"], 1);
        let pdf_bytes = STANDARD
            .decode(resp["pdf_base64"].as_str().unwrap())
            .unwrap();
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&pdf_bytes);
        assert!(text.contains("/BitsPerComponent 8"));
        assert!(text.contains("/ColorSpace /DeviceRGB"));
        assert!(text.contains("/Filter /FlateDecode"));
        assert!(text.contains("/MediaBox [0 0 141.73"));
        assert!(text.contains("240.94"));

        // Extract and inflate the embedded FlateDecode RGB24 stream to verify pixel-exact round-trip!
        let marker = b"/ColorSpace /DeviceRGB";
        let pos = pdf_bytes
            .windows(marker.len())
            .position(|w| w == marker)
            .expect("DeviceRGB image dict");
        let after_dict = &pdf_bytes[pos..];
        let stream_start = after_dict
            .windows(7)
            .position(|w| w == b"stream\n")
            .expect("stream start")
            + 7;
        let stream_end = after_dict[stream_start..]
            .windows(10)
            .position(|w| w == b"\nendstream")
            .expect("stream end");
        let compressed = &after_dict[stream_start..stream_start + stream_end];
        let mut inflated = Vec::new();
        ZlibDecoder::new(compressed)
            .read_to_end(&mut inflated)
            .unwrap();

        let mut expected_rgb = Vec::with_capacity(8 * 4 * 3);
        for px in img.pixels() {
            expected_rgb.extend_from_slice(&composite_over_white(px.0));
        }
        assert_eq!(inflated, expected_rgb, "inflated RGB pixels must match 1:1");
    }
}
