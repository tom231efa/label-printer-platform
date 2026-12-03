//! Unit tests for Brother VC-500W pixel geometry, full-color RGB image preparation, and two-layer
//! job planning/encoding.
use super::{
    config::{Vc500wConfig, Vc500wMediaModeInfo, Vc500wWirePrintMode},
    encoding::{
        Vc500wImageInput, Vc500wPageInput, Vc500wPageSpec, Vc500wPrintOptions, encode_job,
        plan_job, prepare_raw_rgb,
    },
    geometry::{Vc500wOrientation, compute_geometry},
    models::{ROLLS, find_roll_by_cassette_type},
    xml::{Vc500wCutMode, Vc500wPrintMode},
};
use image::ImageEncoder;

fn sample_config(cassette_type: Option<&str>, crossweb_dpi: u32) -> Vc500wConfig {
    let mut cfg = Vc500wConfig {
        model_name: "VC-500W".to_owned(),
        serial_number: "TESTSN0001".to_owned(),
        crossweb_dpi,
        media_modes: vec![
            Vc500wMediaModeInfo {
                mode: Vc500wWirePrintMode::Vivid,
                speed: Some(0),
                lpi: Some(317),
            },
            Vc500wMediaModeInfo {
                mode: Vc500wWirePrintMode::Standard,
                speed: Some(1),
                lpi: Some(264),
            },
        ],
        ..Vc500wConfig::default()
    };
    cfg.media_feature.cassette_type = cassette_type.map(str::to_owned);
    cfg
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .unwrap();
    buf
}

#[test]
fn geometry_matches_official_widths_and_100mm_heights_for_all_five_rolls() {
    // At base_dpi = 320, the official formula produces exact cross-web widths:
    // 9mm -> 132, 12mm -> 172, 19mm -> 252, 25mm -> 332, 50mm -> 640.
    // For a 100 mm (3.937008") label: lpi=317 -> 1248 px, lpi=264 -> 1039 px.
    let expected = [
        ("3/8", 9_u8, 132_u32, 0.02_f32),
        ("1/2", 12_u8, 172_u32, 0.02_f32),
        ("3/4", 19_u8, 252_u32, 0.02_f32),
        ("1", 25_u8, 332_u32, 0.02_f32),
        ("2", 50_u8, 640_u32, 0.0_f32),
    ];
    for (token, width_mm, expected_dst_w, expected_margin_in) in expected {
        let roll = find_roll_by_cassette_type(token).unwrap();
        assert_eq!(roll.nominal_width_mm, width_mm);
        assert_eq!(roll.overprint_margin_each_side_in, expected_margin_in);

        // Construct exact 100.0 mm label aspect ratio at 40 px/mm (1016 px/in), where every roll
        // width (0.375", 0.5", 0.75", 1.0", 50 mm) yields an exact integer pixel width:
        // 381, 508, 762, 1016, 2000 px.
        let width_px = (roll.inch_value * 1016.0).round() as u32;
        let length_px = 4_000_u32; // 100.0 mm at 40 px/mm

        // Landscape: width = length_px, height = width_px
        let vivid_land = compute_geometry(
            roll,
            None,
            length_px,
            width_px,
            Vc500wOrientation::Landscape,
            320,
            317,
        )
        .unwrap();
        assert_eq!(vivid_land.base_dpi, 320);
        assert_eq!(vivid_land.dst_width, expected_dst_w, "roll {token}");
        assert_eq!(vivid_land.dst_height, 1248, "roll {token} vivid");
        assert_eq!(
            vivid_land.raw_rgb_bytes,
            (expected_dst_w as usize) * 1248 * 3
        );
        assert!((vivid_land.length_mm - 100.0).abs() < 0.05);

        let fast_land = compute_geometry(
            roll,
            None,
            length_px,
            width_px,
            Vc500wOrientation::Landscape,
            320,
            264,
        )
        .unwrap();
        assert_eq!(fast_land.dst_width, expected_dst_w, "roll {token} fast");
        assert_eq!(fast_land.dst_height, 1039, "roll {token} fast");

        // Portrait: width = width_px, height = length_px -> identical output dimensions
        let vivid_port = compute_geometry(
            roll,
            None,
            width_px,
            length_px,
            Vc500wOrientation::Portrait,
            320,
            317,
        )
        .unwrap();
        assert_eq!(vivid_port.dst_width, vivid_land.dst_width);
        assert_eq!(vivid_port.dst_height, vivid_land.dst_height);
    }
}

#[test]
fn geometry_uses_dynamic_base_dpi_and_enforces_length_bounds() {
    let roll_25 = find_roll_by_cassette_type("1").unwrap();
    // When lpi > crossweb_dpi, base_dpi = lpi (dynamic, never hardcoded 320).
    let g = compute_geometry(
        roll_25,
        None,
        200,
        100,
        Vc500wOrientation::Landscape,
        300,
        360,
    )
    .unwrap();
    assert_eq!(g.base_dpi, 360);
    // 1.04 * 360 = 374.4 -> 374
    assert_eq!(g.dst_width, 374);
    // length = 2.0 in -> 2.0 * 360 = 720
    assert_eq!(g.dst_height, 720);

    // Narrow design (12 mm) on wider cassette (25 mm): inch_width = min(0.5, 1.0) = 0.5,
    // margin from loaded 25 mm cassette (0.02") -> 320 * (0.5 + 0.04) = 172.8 -> 172.
    let roll_12 = find_roll_by_cassette_type("1/2").unwrap();
    let narrow = compute_geometry(
        roll_25,
        Some(roll_12),
        400,
        100,
        Vc500wOrientation::Landscape,
        320,
        317,
    )
    .unwrap();
    assert_eq!(narrow.dst_width, 172);
    assert_eq!(narrow.length_inches, 2.0);

    // Every roll enforces its exact minimum length and the 17.0" maximum length.
    for roll in &ROLLS {
        let roll_width_mm = f64::from(roll.inch_value) * 25.4;
        // Exact minimum passes
        let min_w = (roll.min_length_mm * 10.0).round() as u32;
        let base_h = (roll_width_mm * 10.0).round() as u32;
        assert!(
            compute_geometry(
                roll,
                None,
                min_w,
                base_h,
                Vc500wOrientation::Landscape,
                320,
                317
            )
            .is_ok(),
            "exact min length should pass for {}",
            roll.part_number
        );
        // 1 mm shorter than minimum fails
        let too_short_w = ((roll.min_length_mm - 1.0) * 10.0).round() as u32;
        assert!(
            compute_geometry(
                roll,
                None,
                too_short_w,
                base_h,
                Vc500wOrientation::Landscape,
                320,
                317
            )
            .is_err(),
            "below min length should fail for {}",
            roll.part_number
        );
        // Exact 17.0" passes
        let exact_max_w = (17.0_f64 / f64::from(roll.inch_value) * 100.0).floor() as u32;
        assert!(
            compute_geometry(
                roll,
                None,
                exact_max_w,
                100,
                Vc500wOrientation::Landscape,
                320,
                317
            )
            .is_ok(),
            "<= 17.0 in should pass for {}",
            roll.part_number
        );
        // 17.2" fails
        let too_long_w = (17.2_f64 / f64::from(roll.inch_value) * 100.0).ceil() as u32;
        assert!(
            compute_geometry(
                roll,
                None,
                too_long_w,
                100,
                Vc500wOrientation::Landscape,
                320,
                317
            )
            .is_err(),
            "> 17.0 in should fail for {}",
            roll.part_number
        );
    }

    // Invalid zero / excessive DPI rejected cleanly (OOM guard).
    assert!(
        compute_geometry(
            roll_25,
            None,
            200,
            100,
            Vc500wOrientation::Landscape,
            0,
            317
        )
        .is_err()
    );
    assert!(
        compute_geometry(
            roll_25,
            None,
            200,
            100,
            Vc500wOrientation::Landscape,
            320,
            0
        )
        .is_err()
    );
    assert!(
        compute_geometry(
            roll_25,
            None,
            200,
            100,
            Vc500wOrientation::Landscape,
            99_999,
            317
        )
        .is_err()
    );
}

#[test]
fn small_image_rotation_rgb_order_and_alpha_compositing_are_byte_exact() {
    // 3x2 source image:
    // Row 0: A(10,20,30)  B(40,50,60)   C(70,80,90)
    // Row 1: D(110,120,130) E(140,150,160) F(170,180,190)
    #[rustfmt::skip]
    let src_rgb: [u8; 18] = [
        10, 20, 30,    40, 50, 60,    70, 80, 90,
        110, 120, 130, 140, 150, 160, 170, 180, 190,
    ];

    // Portrait identity (3x2): unchanged [R, G, B], no mirror, no BGR swap.
    let port = prepare_raw_rgb(
        Vc500wImageInput::Rgb24 {
            width: 3,
            height: 2,
            pixels: &src_rgb,
        },
        Vc500wOrientation::Portrait,
        3,
        2,
    )
    .unwrap();
    assert_eq!(port, src_rgb);

    // Landscape 90° clockwise rotation -> 2x3 output:
    // Row 0: D  A
    // Row 1: E  B
    // Row 2: F  C
    let land = prepare_raw_rgb(
        Vc500wImageInput::Rgb24 {
            width: 3,
            height: 2,
            pixels: &src_rgb,
        },
        Vc500wOrientation::Landscape,
        2,
        3,
    )
    .unwrap();
    #[rustfmt::skip]
    let expected_cw90: [u8; 18] = [
        110, 120, 130,  10, 20, 30,
        140, 150, 160,  40, 50, 60,
        170, 180, 190,  70, 80, 90,
    ];
    assert_eq!(land, expected_cw90);

    // RGBA white compositing (2x1):
    // Pixel 0: transparent black (0, 0, 0, 0) -> pure white (255, 255, 255)
    // Pixel 1: semi-transparent red (255, 0, 0, 128) -> (255, 127, 127)
    let rgba = [0, 0, 0, 0, 255, 0, 0, 128];
    let composited = prepare_raw_rgb(
        Vc500wImageInput::Rgba32 {
            width: 2,
            height: 1,
            pixels: &rgba,
        },
        Vc500wOrientation::Portrait,
        2,
        1,
    )
    .unwrap();
    assert_eq!(composited, [255, 255, 255, 255, 127, 127]);

    // Encoded PNG with alpha produces identical white-composited RGB24.
    let png = encode_rgba_png(2, 1, &rgba);
    let from_png = prepare_raw_rgb(
        Vc500wImageInput::Encoded(&png),
        Vc500wOrientation::Portrait,
        2,
        1,
    )
    .unwrap();
    assert_eq!(from_png, composited);
}

#[test]
fn bilinear_anisotropic_resize_matches_hand_computed_values() {
    // 2x1 horizontal gradient: left = (0, 100, 200), right = (200, 100, 0)
    let src = [0_u8, 100, 200, 200, 100, 0];
    // Upscale horizontally to 4x1 using pixel-center mapping:
    // fx(0) = clamp(0.5*0.5 - 0.5, 0, 1) = 0.0 -> (0, 100, 200)
    // fx(1) = 1.5*0.5 - 0.5 = 0.25 -> (50, 100, 150)
    // fx(2) = 2.5*0.5 - 0.5 = 0.75 -> (150, 100, 50)
    // fx(3) = clamp(3.5*0.5 - 0.5, 0, 1) = 1.0 -> (200, 100, 0)
    let out = prepare_raw_rgb(
        Vc500wImageInput::Rgb24 {
            width: 2,
            height: 1,
            pixels: &src,
        },
        Vc500wOrientation::Portrait,
        4,
        1,
    )
    .unwrap();
    assert_eq!(out, [0, 100, 200, 50, 100, 150, 150, 100, 50, 200, 100, 0]);
}

#[test]
fn plan_and_encode_job_handle_collated_multi_label_copies_and_cutmode_rewrite() {
    let cfg = sample_config(Some("1"), 320); // 25 mm roll -> dstWidth = 332
    // Two distinct solid-color landscape labels (2:1 aspect => 2.0 in long => dstHeight = 634)
    let red_px = [250_u8, 10, 20].repeat(20 * 10);
    let blue_px = [10_u8, 20, 240].repeat(30 * 15);

    let options = Vc500wPrintOptions {
        mode: Vc500wPrintMode::Vivid,
        brightness_step: 1,
        red_step: -2,
        green_step: 0,
        blue_step: 3,
        cut_mode: Vc500wCutMode::Full,
        copies: 2,
    };

    let specs = [
        Vc500wPageSpec::new(20, 10, Vc500wOrientation::Landscape),
        Vc500wPageSpec::new(30, 15, Vc500wOrientation::Landscape),
    ];
    let plan = plan_job(&cfg, &specs, &options).unwrap();
    assert_eq!(plan.pages.len(), 2);
    assert_eq!(plan.dispatches.len(), 4);
    // Collated order: [0, 1, 0, 1]; non-last forced Half, last Full.
    let expected_order = [
        (0_usize, Vc500wCutMode::Half),
        (1, Vc500wCutMode::Half),
        (0, Vc500wCutMode::Half),
        (1, Vc500wCutMode::Full),
    ];
    for (idx, (src_idx, cut_mode)) in expected_order.into_iter().enumerate() {
        let d = &plan.dispatches[idx];
        assert_eq!(d.source_page_index, src_idx);
        assert_eq!(d.cut_mode, cut_mode);
        assert!(
            d.xml_command
                .contains(&format!("<cutmode>{}</cutmode>", cut_mode.wire_value()))
        );
        assert!(d.xml_command.contains("<brightness>0.17</brightness>"));
        assert!(
            d.xml_command
                .contains("<color_balance_red>-0.33</color_balance_red>")
        );
        assert!(
            d.xml_command
                .contains("<color_balance_green>0</color_balance_green>")
        );
        assert!(
            d.xml_command
                .contains("<color_balance_blue>0.5</color_balance_blue>")
        );
        assert!(!d.xml_command.contains("<autofit>"));
        assert_eq!(d.raw_rgb_bytes, 332 * 634 * 3);
    }

    let encoded = encode_job(
        &cfg,
        &[
            Vc500wPageInput::new(
                Vc500wImageInput::Rgb24 {
                    width: 20,
                    height: 10,
                    pixels: &red_px,
                },
                Vc500wOrientation::Landscape,
            ),
            Vc500wPageInput::new(
                Vc500wImageInput::Rgb24 {
                    width: 30,
                    height: 15,
                    pixels: &blue_px,
                },
                Vc500wOrientation::Landscape,
            ),
        ],
        &options,
    )
    .unwrap();
    assert_eq!(encoded.plan, plan);
    assert_eq!(encoded.pages.len(), 2); // Unique RGB buffers stored once
    assert_eq!(encoded.total_dispatches(), 4);

    let (xml0, rgb0) = encoded.dispatch_payload(0).unwrap();
    let (xml1, rgb1) = encoded.dispatch_payload(1).unwrap();
    let (xml2, rgb2) = encoded.dispatch_payload(2).unwrap();
    let (xml3, rgb3) = encoded.dispatch_payload(3).unwrap();
    assert!(xml0.contains("<cutmode>half</cutmode>"));
    assert!(xml1.contains("<cutmode>half</cutmode>"));
    assert!(xml2.contains("<cutmode>half</cutmode>"));
    assert!(xml3.contains("<cutmode>full</cutmode>"));
    assert_eq!(&rgb0[..3], &[250, 10, 20]);
    assert_eq!(&rgb1[..3], &[10, 20, 240]);
    assert_eq!(rgb2, rgb0);
    assert_eq!(rgb3, rgb1);
}

#[test]
fn plan_and_options_reject_out_of_range_values_and_missing_cassette() {
    let cfg = sample_config(Some("1"), 320);
    let spec = [Vc500wPageSpec::new(200, 100, Vc500wOrientation::Landscape)];

    // Copies bounds: 0 and 100 rejected; 1 and 99 accepted.
    assert!(
        plan_job(
            &cfg,
            &spec,
            &Vc500wPrintOptions {
                copies: 0,
                ..Vc500wPrintOptions::default()
            }
        )
        .is_err()
    );
    assert!(
        plan_job(
            &cfg,
            &spec,
            &Vc500wPrintOptions {
                copies: 100,
                ..Vc500wPrintOptions::default()
            }
        )
        .is_err()
    );
    let max_copies = plan_job(
        &cfg,
        &spec,
        &Vc500wPrintOptions {
            copies: 99,
            ..Vc500wPrintOptions::default()
        },
    )
    .unwrap();
    assert_eq!(max_copies.dispatches.len(), 99);
    assert_eq!(max_copies.pages.len(), 1);
    assert!(
        max_copies.dispatches[..98]
            .iter()
            .all(|d| d.cut_mode == Vc500wCutMode::Half)
    );
    assert_eq!(max_copies.dispatches[98].cut_mode, Vc500wCutMode::Full);

    // Out-of-range brightness/RGB steps rejected.
    for bad in [
        Vc500wPrintOptions {
            brightness_step: -4,
            ..Vc500wPrintOptions::default()
        },
        Vc500wPrintOptions {
            red_step: 4,
            ..Vc500wPrintOptions::default()
        },
        Vc500wPrintOptions {
            green_step: -4,
            ..Vc500wPrintOptions::default()
        },
        Vc500wPrintOptions {
            blue_step: 4,
            ..Vc500wPrintOptions::default()
        },
    ] {
        assert!(plan_job(&cfg, &spec, &bad).is_err());
    }

    // Missing or unsupported cassette rejected.
    let no_roll = sample_config(None, 320);
    assert!(plan_job(&no_roll, &spec, &Vc500wPrintOptions::default()).is_err());
    let unknown_roll = sample_config(Some("4"), 320);
    assert!(plan_job(&unknown_roll, &spec, &Vc500wPrintOptions::default()).is_err());
    // Empty page list rejected.
    assert!(plan_job(&cfg, &[], &Vc500wPrintOptions::default()).is_err());
}
