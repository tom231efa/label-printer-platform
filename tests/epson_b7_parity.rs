//! B7 parity and integration tests for Epson status-aware LAN encoding,
//! dispatch planning, 20B no-speed self-laminating masking, die-cut alignment,
//! and auto-configuration.
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgba, RgbaImage};
use label_printer_platform::{
    model::{Printer, PrinterInput},
    native_dispatch,
    print_settings::{CutMode as SettingsCut, PrintMode, PrintSettings},
    protocol::epson::{
        self,
        options::{CutMode, EpsonOptions, Speed, big_roll_die_cut_spec, codec_l2, codec_z900},
    },
};
use serde_json::json;
use std::io::Cursor;

fn width_code_for_mm(mm: u8) -> u8 {
    match mm {
        4 => 11,
        6 => 1,
        9 => 2,
        12 => 3,
        18 => 4,
        24 => 5,
        36 => 6,
        50 => 7,
        other => panic!("unexpected standard width {other}"),
    }
}

fn ordinary_status(model: &str, width_mm: u8, media_type: u8) -> epson::EpsonStatus {
    let profile = epson::profile(model).unwrap();
    let len = usize::from(profile.status_length);
    let mut raw = vec![0u8; len];
    raw[0] = profile.status_length;
    raw[3] = width_code_for_mm(width_mm);
    raw[4] = media_type;
    if len == 78 {
        raw[25..29].copy_from_slice(&31000_u32.to_be_bytes());
        raw[31] = 1;
    }
    epson::parse_status_20_78(model, &raw).unwrap()
}

fn luma_png(width: u32, height: u32, marks: &[(u32, u32)]) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for &(x, y) in marks {
        img.put_pixel(x, y, Luma([0]));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn rgba_png(width: u32, height: u32, marks: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    for &(x, y, px) in marks {
        img.put_pixel(x, y, Rgba(px));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn bool_cases<const N: usize>() -> impl Iterator<Item = [bool; N]> {
    (0..1usize << N).map(|mask| std::array::from_fn(|bit| mask & (1 << bit) != 0))
}

#[test]
fn ordinary_continuous_tape_encode_pages_with_status_is_byte_identical_across_all_network_models() {
    let network_models = ["LW-Z5000", "LW-Z5010", "LW-1000P", "OK1000P", "LW-PX800"];

    // 1. Exhaustive option combinations on representative width per model (covering both Luma8 and
    // Rgba8 inputs with leading blank columns and ink).
    for model in network_models {
        let profile = epson::profile(model).unwrap();
        let width_mm = 24u8;
        let h = epson::printable_height(profile, width_mm).unwrap();
        let page_luma = luma_png(6, h, &[(2, 0), (4, h / 2), (5, h - 1)]);
        let page_rgba = rgba_png(
            5,
            h,
            &[
                (1, 1, [0, 0, 0, 255]),
                (3, h - 2, [20, 40, 60, 255]),
                (4, h / 2, [255, 255, 255, 0]),
            ],
        );
        let pages: [&[u8]; 2] = [&page_luma, &page_rgba];
        let meta = [(6, h, page_luma.len()), (5, h, page_rgba.len())];
        let status = ordinary_status(model, width_mm, 0);

        for speed in [Speed::High, Speed::Middle, Speed::Low] {
            for density in [-5i8, 0, 5] {
                for cut_mode in [
                    CutMode::None,
                    CutMode::EachLabel,
                    CutMode::AfterJob,
                    CutMode::EveryN,
                ] {
                    let first_groups: &[Option<u16>] = if cut_mode == CutMode::EveryN {
                        &[None, Some(1)]
                    } else {
                        &[None]
                    };
                    for &cut_first_group_n in first_groups {
                        for [
                            half_cut,
                            half_cut_continuous,
                            half_cut_error_detection,
                            drop_stop,
                            mirror,
                            reverse_order,
                        ] in bool_cases()
                        {
                            for copies in [1u16, 2] {
                                let opts = EpsonOptions {
                                    speed,
                                    density,
                                    cut_mode,
                                    cut_every_n: (cut_mode == CutMode::EveryN).then_some(2),
                                    cut_first_group_n,
                                    half_cut,
                                    half_cut_continuous,
                                    half_cut_error_detection,
                                    drop_stop,
                                    mirror,
                                    reverse_order,
                                    ..Default::default()
                                };
                                let old =
                                    epson::encode_pages(model, &pages, width_mm, copies, &opts);
                                let new = epson::encode_pages_with_status(
                                    model, &pages, width_mm, copies, &opts, &status,
                                );
                                assert_eq!(old.is_ok(), new.is_ok(), "{model} {copies} {opts:?}");
                                if let (Ok(old), Ok(new)) = (old, new) {
                                    assert_eq!(old.total_pages, new.total_pages);
                                    assert_eq!(old.encoded_bytes, new.encoded_bytes);
                                    assert_eq!(old.cut_after, new.cut_after);
                                    assert_eq!(old.half_cut_after, new.half_cut_after);
                                    assert_eq!(old.half_cut_requested, new.half_cut_requested);
                                    assert_eq!(old.warnings, new.warnings);
                                    assert_eq!(old.groups.len(), new.groups.len());
                                    for (og, ng) in old.groups.iter().zip(new.groups.iter()) {
                                        assert_eq!(og.expected_pages, ng.expected_pages);
                                        assert_eq!(og.page_indices, ng.page_indices);
                                        assert_eq!(
                                            og.data, ng.data,
                                            "byte mismatch for {model} copies={copies} opts={opts:?}"
                                        );
                                    }
                                    let plan_old = epson::plan_pages(
                                        model,
                                        &meta,
                                        &[0, 1],
                                        width_mm,
                                        copies,
                                        &opts,
                                    )
                                    .unwrap();
                                    let plan_new = epson::options::plan_pages_with_status(
                                        model,
                                        &meta,
                                        &[0, 1],
                                        width_mm,
                                        copies,
                                        &opts,
                                        &status,
                                    )
                                    .unwrap();
                                    assert_eq!(plan_old.encoded_bytes, plan_new.encoded_bytes);
                                    assert_eq!(plan_old.encoded_bytes, new.encoded_bytes);
                                    assert_eq!(plan_old.cut_after, plan_new.cut_after);
                                    assert_eq!(plan_old.half_cut_after, plan_new.half_cut_after);
                                    assert_eq!(plan_old.warnings, plan_new.warnings);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Every supported ordinary width on every networked model, plus non-masking TR types.
    for model in network_models {
        let profile = epson::profile(model).unwrap();
        for &(width_mm, dots) in profile.printable_dots {
            let dots = u32::from(dots);
            let page = luma_png(8, dots, &[(3, 0), (3, dots - 1), (7, dots / 2)]);
            for media_type in [0u8, 1, 17, 80, 146] {
                let status = ordinary_status(model, width_mm, media_type);
                let opts = EpsonOptions {
                    density: 2,
                    mirror: media_type == 1,
                    cut_mode: if media_type == 146 {
                        CutMode::None
                    } else {
                        CutMode::EachLabel
                    },
                    ..Default::default()
                };
                let old = epson::encode_pages(model, &[&page], width_mm, 1, &opts).unwrap();
                let new =
                    epson::encode_pages_with_status(model, &[&page], width_mm, 1, &opts, &status)
                        .unwrap();
                assert_eq!(
                    old.groups[0].data, new.groups[0].data,
                    "width/media mismatch {model} {width_mm}mm TR={media_type}"
                );
            }
        }
    }
}

fn synthetic_epson(model: &str, width_mm: u8, capabilities: serde_json::Value) -> Printer {
    Printer {
        id: format!("b7-{model}"),
        config: PrinterInput {
            name: format!("B7 {model}"),
            manufacturer: "Epson".into(),
            model: model.into(),
            location: String::new(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(width_mm),
            enabled: true,
        },
        capabilities,
        status: "ready".into(),
        last_seen: Some(1),
        last_error: None,
        created_at: 1,
    }
}

fn big_roll_die_cut_status(model: &str, btk: u16) -> epson::EpsonStatus {
    let mut raw = [0u8; 78];
    raw[0] = 78;
    raw[3] = 7; // 50 mm
    raw[4] = 151; // TR=151
    raw[20] = 0x10; // TS big-roll
    raw[25..29].copy_from_slice(&31000_u32.to_be_bytes());
    raw[31] = 1;
    raw[33] = 1; // BR=1
    raw[58] = 7; // BTW=7
    raw[59..61].copy_from_slice(&btk.to_be_bytes());
    raw[61] = 2; // BPS=High
    epson::parse_status_20_78(model, &raw).unwrap()
}

#[test]
fn native_dispatch_plan_uses_status_for_big_roll_pro100_and_z900_die_cut_budgets() {
    // 1. LW-Z5000 big-roll die-cut (BTK 100..=105)
    for btk in 100u16..=105 {
        let spec = big_roll_die_cut_spec(btk).unwrap();
        let status = big_roll_die_cut_status("LW-Z5000", btk);
        let printer = synthetic_epson("LW-Z5000", 50, serde_json::to_value(&status).unwrap());
        let page = luma_png(spec.fixed_length_dots, spec.printable_height, &[(1, 1)]);
        let settings = PrintSettings {
            mode: PrintMode::Fast,
            cut_mode: if spec.each_label_cut_allowed {
                SettingsCut::EachLabel
            } else {
                SettingsCut::AfterJob
            },
            ..Default::default()
        };
        let planned = native_dispatch::plan_adapter(
            &printer,
            &[(spec.fixed_length_dots, spec.printable_height, page.len())],
            &[0, 0],
            1,
            &settings,
        )
        .unwrap();
        let opts =
            label_printer_platform::print_profiles::epson_options("LW-Z5000", &settings).unwrap();
        let wire =
            epson::encode_pages_with_status("LW-Z5000", &[&page, &page], 50, 1, &opts, &status)
                .unwrap();
        assert_eq!(planned.encoded_bytes, wire.encoded_bytes, "BTK={btk}");
        assert_eq!(planned.cut_after, wire.cut_after, "BTK={btk}");
    }

    // 2. Pro100 pre-cut (PRO_OPT=0x80), shrink tube (TR=82), and die-cut 1..5 (TR=84..=88)
    for (width_mm, tw, tr, pro_opt) in [
        (100u8, 0x23u8, 0u8, 0x80u8),
        (50, 0x21, 82, 0),
        (100, 0x23, 84, 0),
        (100, 0x23, 85, 0),
        (100, 0x23, 86, 0),
        (100, 0x23, 87, 0),
        (50, 0x21, 88, 0),
    ] {
        let spec = codec_l2::media_spec(width_mm, tr, pro_opt & 0x80 != 0).unwrap();
        let w = spec.fixed_length_dots.unwrap_or(64);
        let h = spec.printable_height;
        let status =
            epson::parse_status_12b("Pro100", &[12, 0, 0, tw, tr, 0, 0, 0, pro_opt, 0x03, 0, 0])
                .unwrap();
        let printer = synthetic_epson("Pro100", width_mm, serde_json::to_value(&status).unwrap());
        let page = luma_png(w, h, &[(2, 2)]);
        let settings = PrintSettings {
            mode: PrintMode::Standard,
            cut_mode: SettingsCut::EachLabel,
            ..Default::default()
        };
        let planned =
            native_dispatch::plan_adapter(&printer, &[(w, h, page.len())], &[0], 1, &settings)
                .unwrap();
        let opts =
            label_printer_platform::print_profiles::epson_options("Pro100", &settings).unwrap();
        let wire = epson::encode_pages_with_status("Pro100", &[&page], width_mm, 1, &opts, &status)
            .unwrap();
        assert_eq!(
            planned.encoded_bytes, wire.encoded_bytes,
            "Pro100 w={width_mm} tr={tr} pro_opt={pro_opt:#x}"
        );
    }

    // 3. LW-Z900 36 mm die-cut (TR=96..=98)
    for tr in [96u8, 97, 98] {
        let spec = codec_z900::die_cut_spec(36, tr).unwrap();
        let mut raw = [0u8; 20];
        raw[0] = 20;
        raw[3] = 6; // 36 mm
        raw[4] = tr;
        let status = epson::parse_status_20_78("LW-Z900", &raw).unwrap();
        let printer = synthetic_epson("LW-Z900", 36, serde_json::to_value(&status).unwrap());
        let page = luma_png(spec.fixed_length_dots, spec.printable_height, &[(50, 50)]);
        let settings = PrintSettings {
            mode: PrintMode::Standard,
            cut_mode: SettingsCut::EachLabel,
            ..Default::default()
        };
        let planned = native_dispatch::plan_adapter(
            &printer,
            &[(spec.fixed_length_dots, spec.printable_height, page.len())],
            &[0],
            1,
            &settings,
        )
        .unwrap();
        let opts =
            label_printer_platform::print_profiles::epson_options("LW-Z900", &settings).unwrap();
        let wire =
            epson::encode_pages_with_status("LW-Z900", &[&page], 36, 1, &opts, &status).unwrap();
        assert_eq!(planned.encoded_bytes, wire.encoded_bytes, "Z900 TR={tr}");
    }

    // 4. Fallback when cached capabilities are empty: continuous tape planning still works.
    let no_status = synthetic_epson("LW-Z5000", 24, json!({}));
    let page = luma_png(32, 240, &[(0, 0)]);
    let settings = PrintSettings {
        mode: PrintMode::Fast,
        ..Default::default()
    };
    let planned =
        native_dispatch::plan_adapter(&no_status, &[(32, 240, page.len())], &[0], 1, &settings)
            .unwrap();
    let opts =
        label_printer_platform::print_profiles::epson_options("LW-Z5000", &settings).unwrap();
    let wire = epson::encode_pages("LW-Z5000", &[&page], 24, 1, &opts).unwrap();
    assert_eq!(planned.encoded_bytes, wire.encoded_bytes);
}

#[test]
fn nospeed_20b_self_laminating_masks_clear_zone_and_keeps_ordinary_tape_identical() {
    // LW-Z700 / LW-K600 / LW-PX700 / LW-PX750: 180 dpi, 24 mm -> 128 dots;
    // white zone = 4.0 mm -> round(4.0 * 180 / 25.4) = 28 dots (y in 0..28 printable, y >= 28 clear).
    for model in ["LW-Z700", "LW-PX700", "LW-K600", "LW-PX750"] {
        let height = 128u32;
        // Column 0 has ink ONLY in clear zone (y=80); column 2 has ink in white zone (y=5) AND clear zone (y=100).
        let luma = luma_png(4, height, &[(0, 80), (2, 5), (2, 100)]);
        let rgba = rgba_png(
            4,
            height,
            &[
                (0, 80, [0, 0, 0, 255]),
                (2, 5, [0, 0, 0, 255]),
                (2, 100, [0, 0, 0, 255]),
            ],
        );
        let luma_white_only = luma_png(4, height, &[(2, 5)]);
        let rgba_white_only = rgba_png(4, height, &[(2, 5, [0, 0, 0, 255])]);

        let mut raw_tr16 = [0u8; 20];
        raw_tr16[0] = 20;
        raw_tr16[3] = 5; // 24 mm
        raw_tr16[4] = 16; // TR=16 self-laminating
        let st_tr16 = epson::parse_status_20_78(model, &raw_tr16).unwrap();

        let mut raw_tr0 = raw_tr16;
        raw_tr0[4] = 0;
        let st_tr0 = epson::parse_status_20_78(model, &raw_tr0).unwrap();

        let opts = EpsonOptions::default();
        let opts_tr16 = EpsonOptions {
            expected_media_type: Some(16),
            ..Default::default()
        };

        for (full, expected_white_only) in [(&luma, &luma_white_only), (&rgba, &rgba_white_only)] {
            let masked_via_status =
                epson::encode_pages_with_status(model, &[full], 24, 1, &opts, &st_tr16).unwrap();
            let masked_via_opt = epson::encode_pages(model, &[full], 24, 1, &opts_tr16).unwrap();
            let baseline_white =
                epson::encode_pages(model, &[expected_white_only], 24, 1, &opts).unwrap();
            let unmasked_tr0 =
                epson::encode_pages_with_status(model, &[full], 24, 1, &opts, &st_tr0).unwrap();
            let unmasked_plain = epson::encode_pages(model, &[full], 24, 1, &opts).unwrap();

            // Clear-zone pixels are zeroed (and T leading-blank advances past column 0), matching white-only image.
            assert_eq!(
                masked_via_status.groups[0].data, baseline_white.groups[0].data,
                "{model}: status-driven TR=16 mask mismatch"
            );
            assert_eq!(
                masked_via_opt.groups[0].data, baseline_white.groups[0].data,
                "{model}: expected_media_type TR=16 mask mismatch"
            );
            // TR=0 stays untouched and byte-identical between encode_pages and encode_pages_with_status.
            assert_eq!(
                unmasked_tr0.groups[0].data, unmasked_plain.groups[0].data,
                "{model}: TR=0 parity mismatch"
            );
            assert_ne!(
                masked_via_status.groups[0].data, unmasked_tr0.groups[0].data,
                "{model}: TR=16 must differ from TR=0 when clear zone has ink"
            );
        }
    }
}

#[test]
fn die_cut_alignment_capabilities_validation_and_automation() {
    use label_printer_platform::{print_automation, print_profiles};

    let make_z900_status = |tw: u8, tr: u8| {
        let mut raw = [0u8; 20];
        raw[0] = 20;
        raw[3] = tw;
        raw[4] = tr;
        epson::parse_status_20_78("LW-Z900", &raw).unwrap()
    };

    // 1. Supported media expose exact official names and bounds in capabilities().
    let z5_br = big_roll_die_cut_status("LW-Z5000", 102);
    let p_z5_br = synthetic_epson("LW-Z5000", 50, serde_json::to_value(&z5_br).unwrap());
    let z9_dc = make_z900_status(6, 96);
    let p_z9_dc = synthetic_epson("LW-Z900", 36, serde_json::to_value(&z9_dc).unwrap());

    for (label, printer) in [("LW-Z5000 BTK=102", &p_z5_br), ("LW-Z900 TR=96", &p_z9_dc)] {
        let cap = print_profiles::capabilities(printer).unwrap();
        assert_eq!(
            cap["fields"]["die_cut_width_offset"],
            json!({
                "supported": true,
                "group": "模切标签对齐",
                "label": "标签带宽度方向",
                "min": -5,
                "max": 5,
                "step": 1,
                "default": 0
            }),
            "{label}"
        );
        assert_eq!(
            cap["fields"]["die_cut_length_offset"],
            json!({
                "supported": true,
                "group": "模切标签对齐",
                "label": "标签带长度方向",
                "min": -5,
                "max": 5,
                "step": 1,
                "default": 0
            }),
            "{label}"
        );
        // Default settings omit optional alignment fields (compatible with legacy clients).
        assert!(
            cap["default_settings"]
                .get("die_cut_width_offset")
                .is_none()
        );
        assert!(
            cap["default_settings"]
                .get("die_cut_length_offset")
                .is_none()
        );
    }

    // 2. Non-die-cut media and non-L4/Z900 models MUST omit both fields from capabilities().
    let p_z5_cont = synthetic_epson(
        "LW-Z5000",
        24,
        serde_json::to_value(ordinary_status("LW-Z5000", 24, 0)).unwrap(),
    );
    let p_z5_tr16 = synthetic_epson(
        "LW-Z5000",
        24,
        serde_json::to_value(ordinary_status("LW-Z5000", 24, 16)).unwrap(),
    );
    let p_z9_cont = synthetic_epson(
        "LW-Z900",
        36,
        serde_json::to_value(make_z900_status(6, 0)).unwrap(),
    );
    let pro_dc1 =
        epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 84, 0, 0, 0, 0, 5, 0, 0]).unwrap();
    let p_pro_dc1 = synthetic_epson("Pro100", 100, serde_json::to_value(&pro_dc1).unwrap());
    let p_1000p = synthetic_epson(
        "LW-1000P",
        24,
        serde_json::to_value(ordinary_status("LW-1000P", 24, 0)).unwrap(),
    );

    for (label, printer) in [
        ("LW-Z5000 TR=0", &p_z5_cont),
        ("LW-Z5000 TR=16", &p_z5_tr16),
        ("LW-Z900 TR=0", &p_z9_cont),
        ("Pro100 TR=84", &p_pro_dc1),
        ("LW-1000P TR=0", &p_1000p),
    ] {
        let cap = print_profiles::capabilities(printer).unwrap();
        assert!(
            cap["fields"].get("die_cut_width_offset").is_none(),
            "{label} should omit die_cut_width_offset"
        );
        assert!(
            cap["fields"].get("die_cut_length_offset").is_none(),
            "{label} should omit die_cut_length_offset"
        );
    }

    // 3. Valid offsets forward into EpsonOptions & wire `l` command; invalid or unsupported fail.
    let mut s_z5 = print_profiles::defaults(&p_z5_br).unwrap();
    s_z5.die_cut_width_offset = Some(3);
    s_z5.die_cut_length_offset = Some(-4);
    print_profiles::profile(&p_z5_br, &s_z5).unwrap();
    print_profiles::validate_media(&p_z5_br, &s_z5).unwrap();
    let opts = print_profiles::epson_options("LW-Z5000", &s_z5).unwrap();
    assert_eq!(
        (opts.die_cut_width_offset, opts.die_cut_length_offset),
        (3, -4)
    );
    let spec102 = big_roll_die_cut_spec(102).unwrap();
    let page102 = luma_png(
        spec102.fixed_length_dots,
        spec102.printable_height,
        &[(1, 1)],
    );
    let wire =
        epson::encode_pages_with_status("LW-Z5000", &[&page102], 50, 1, &opts, &z5_br).unwrap();
    let expected_l = epson::frames::encode_die_cut_alignment(3, -4).unwrap();
    assert!(wire.groups[0].data.windows(8).any(|w| w == expected_l));

    // Reject nonzero offset on non-die-cut media and unsupported models.
    let mut s_cont = print_profiles::defaults(&p_z5_cont).unwrap();
    s_cont.die_cut_width_offset = Some(1);
    assert!(print_profiles::profile(&p_z5_cont, &s_cont).is_err());
    assert!(print_profiles::validate_media(&p_z5_cont, &s_cont).is_err());

    let mut s_pro = print_profiles::defaults(&p_pro_dc1).unwrap();
    s_pro.die_cut_length_offset = Some(-1);
    assert!(print_profiles::epson_options("Pro100", &s_pro).is_err());
    assert!(print_profiles::validate_media(&p_pro_dc1, &s_pro).is_err());

    // 4. Automation preserves offsets on supported die-cut media and clears them elsewhere.
    let keep = print_automation::configure(&p_z5_br, "current", Some(s_z5.clone()), None).unwrap();
    assert_eq!(keep["apply_allowed"], true);
    assert_eq!(keep["proposed_settings"]["die_cut_width_offset"], 3);
    assert_eq!(keep["proposed_settings"]["die_cut_length_offset"], -4);

    let cleared_cont =
        print_automation::configure(&p_z5_cont, "current", Some(s_cont), None).unwrap();
    assert_eq!(cleared_cont["apply_allowed"], true);
    assert!(
        cleared_cont["proposed_settings"]
            .get("die_cut_width_offset")
            .is_none()
    );

    let cleared_pro =
        print_automation::configure(&p_pro_dc1, "current", Some(s_pro), None).unwrap();
    assert_eq!(cleared_pro["apply_allowed"], true);
    assert!(
        cleared_pro["proposed_settings"]
            .get("die_cut_length_offset")
            .is_none()
    );
}

#[test]
fn epson_automation_switches_big_roll_non_each_label_cut_to_after_job() {
    use label_printer_platform::{print_automation, print_profiles};

    // BTK 100 and 101 forbid EachLabel cut -> automation replaces EachLabel with AfterJob
    // (and disables drop_stop cleanly), while leaving None untouched.
    for btk in [100u16, 101] {
        let status = big_roll_die_cut_status("LW-Z5000", btk);
        let printer = synthetic_epson("LW-Z5000", 50, serde_json::to_value(&status).unwrap());
        let base = print_profiles::defaults(&printer).unwrap();
        let carried = PrintSettings {
            cut_mode: SettingsCut::EachLabel,
            drop_stop: true,
            ..base.clone()
        };
        for source in ["current", "last_used"] {
            let prop = if source == "current" {
                print_automation::configure(&printer, source, Some(carried.clone()), None).unwrap()
            } else {
                print_automation::configure(&printer, source, None, Some(carried.clone())).unwrap()
            };
            assert_eq!(prop["apply_allowed"], true, "BTK={btk} {source}: {prop}");
            assert_eq!(
                prop["proposed_settings"]["cut_mode"], "after_job",
                "BTK={btk} {source}"
            );
            assert_eq!(
                prop["proposed_settings"]["drop_stop"], false,
                "BTK={btk} {source}"
            );
        }

        let no_cut = PrintSettings {
            cut_mode: SettingsCut::None,
            ..base
        };
        let prop_none =
            print_automation::configure(&printer, "current", Some(no_cut), None).unwrap();
        assert_eq!(prop_none["apply_allowed"], true, "BTK={btk}");
        assert_eq!(prop_none["proposed_settings"]["cut_mode"], "none");
    }

    // BTK 102..=105 allow EachLabel cut -> preserved.
    for btk in 102u16..=105 {
        let status = big_roll_die_cut_status("LW-Z5000", btk);
        let printer = synthetic_epson("LW-Z5000", 50, serde_json::to_value(&status).unwrap());
        let base = print_profiles::defaults(&printer).unwrap();
        let carried = PrintSettings {
            cut_mode: SettingsCut::EachLabel,
            ..base
        };
        let prop = print_automation::configure(&printer, "current", Some(carried), None).unwrap();
        assert_eq!(prop["apply_allowed"], true, "BTK={btk}: {prop}");
        assert_eq!(prop["proposed_settings"]["cut_mode"], "each_label");
    }
}
