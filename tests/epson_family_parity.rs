//! Planner/encoder parity and capability/validation tests across every new Epson sub-family,
//! matching the structure of `tests/print_plan_parity.rs`.
use image::{DynamicImage, GrayImage, ImageFormat};
use label_printer_platform::{
    model::{Printer, PrinterInput, digest_hex},
    print_automation, print_configuration, print_profiles,
    print_settings::{CutMode as SettingsCut, PrintMode, PrintSettings, output_order},
    protocol::{
        brother,
        epson::{
            self,
            options::{CutMode, EpsonOptions, Speed},
        },
    },
    supplies,
};
use serde_json::json;
use std::io::Cursor;

fn blank_gray_png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(GrayImage::from_pixel(width, height, image::Luma([255])))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn planner_and_encoder_stay_in_parity_across_all_epson_subfamilies() {
    let cases = [
        ("LW-Z900", 12u8),
        ("LW-600P", 12),
        ("LW-C410", 18),
        ("LW-900P", 24),
        ("PEARLabel 270", 12),
        ("LW-Z700", 12),
        ("LW-C610", 24),
        ("LW-C630", 12),
        ("LW-Z730", 12),
        ("LW-C650", 24),
        ("Pro100", 24),
        ("Pro100", 50),
        ("PEARLabel 400iXL", 100),
    ];
    for (model, width_mm) in cases {
        let height = epson::printable_height(epson::profile(model).unwrap(), width_mm).unwrap();
        let widths = [2u32, 3];
        let pngs = widths.map(|w| blank_gray_png(w, height));
        let meta = std::array::from_fn::<_, 2, _>(|i| (widths[i], height, pngs[i].len()));
        for speed in [Speed::High, Speed::Middle, Speed::Low] {
            for cut_mode in [
                CutMode::None,
                CutMode::EachLabel,
                CutMode::AfterJob,
                CutMode::EveryN,
            ] {
                for half_cut in [false, true] {
                    for (reverse, collate) in [(false, false), (true, true)] {
                        let order = output_order(
                            2,
                            2,
                            &PrintSettings {
                                reverse_order: reverse,
                                collate,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                        let refs: Vec<_> = order.iter().map(|&i| pngs[i].as_slice()).collect();
                        let opts = EpsonOptions {
                            speed,
                            cut_mode,
                            cut_every_n: (cut_mode == CutMode::EveryN).then_some(3),
                            cut_first_group_n: (cut_mode == CutMode::EveryN).then_some(2),
                            half_cut,
                            ..EpsonOptions::default()
                        };
                        let plan = epson::plan_pages(model, &meta, &order, width_mm, 1, &opts);
                        let wire = if matches!(model, "Pro100" | "PEARLabel 400iXL") {
                            let tw = match width_mm {
                                24 => 0x22,
                                50 => 0x21,
                                100 => 0x23,
                                _ => unreachable!(),
                            };
                            let st = epson::parse_status_12b(
                                model,
                                &[12, 0, 0, tw, 0, 0, 0, 0, 0, 0x03, 0, 0],
                            )
                            .unwrap();
                            epson::encode_pages_with_status(model, &refs, width_mm, 1, &opts, &st)
                        } else {
                            epson::encode_pages(model, &refs, width_mm, 1, &opts)
                        };
                        assert_eq!(plan.is_ok(), wire.is_ok(), "{model} {opts:?}");
                        if let (Ok(plan), Ok(wire)) = (plan, wire) {
                            assert_eq!(
                                plan.encoded_bytes,
                                wire.groups.iter().map(|g| g.data.len()).sum::<usize>(),
                                "{model}"
                            );
                            assert_eq!(plan.cut_after, wire.cut_after, "{model}");
                            assert_eq!(plan.half_cut_after, wire.half_cut_after, "{model}");
                            assert_eq!(plan.warnings, wire.warnings, "{model}");
                            let printed: Vec<_> = wire
                                .groups
                                .iter()
                                .flat_map(|g| {
                                    g.data
                                        .windows(8)
                                        .filter(|w| w.starts_with(b"\x1b{\x07L"))
                                        .map(|w| u32::from_le_bytes(w[4..8].try_into().unwrap()))
                                })
                                .collect();
                            assert_eq!(
                                printed,
                                order.iter().map(|&i| widths[i]).collect::<Vec<_>>(),
                                "{model}"
                            );
                        }
                    }
                }
            }
        }
    }
}

fn synthetic_epson(model: &str, width_mm: u8, status: epson::EpsonStatus) -> Printer {
    Printer {
        id: format!("synthetic-{model}"),
        config: PrinterInput {
            name: format!("Synthetic {model}"),
            manufacturer: "Epson".into(),
            model: model.into(),
            location: String::new(),
            adapter: "epson_labelworks".into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(width_mm),
            enabled: true,
        },
        capabilities: serde_json::to_value(status).unwrap(),
        status: "ready".into(),
        last_seen: Some(1),
        last_error: None,
        created_at: 1,
    }
}

#[test]
fn capabilities_and_validation_match_official_options_across_all_subfamilies() {
    let mut c610_bt2 = Vec::with_capacity(92);
    c610_bt2.extend_from_slice(b"@BDC ST2\r\n");
    c610_bt2.extend_from_slice(&80_u16.to_le_bytes());
    c610_bt2.push(b';');
    let mut inner78 = [0u8; 78];
    inner78[0] = 78;
    inner78[3] = 5; // 24 mm
    c610_bt2.extend_from_slice(&inner78);
    c610_bt2.push(0x00);

    let mut c630_ble = Vec::with_capacity(36);
    c630_ble.extend_from_slice(b"@BDC ST2\r\n");
    c630_ble.extend_from_slice(&24_u16.to_le_bytes());
    c630_ble.push(b';');
    let mut inner22 = [0u8; 22];
    inner22[0] = 22;
    inner22[6] = 5; // 24 mm
    c630_ble.extend_from_slice(&inner22);
    c630_ble.push(0x00);

    let checks: [(&str, u8, &[u8], bool, u32); 14] = [
        (
            "LW-Z900",
            36,
            &[20, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            true,
            384,
        ),
        ("LW-600P", 24, &[8, 0, 0, 5, 0, 0, 0, 0], false, 128),
        (
            "LW-C410",
            18,
            b"@BDC ST\r\nST:00;ER:00;TW:04;TR:00;EI:00;TO:00;                  \xff",
            false,
            96,
        ),
        ("LW-700", 24, &[8, 0, 0, 5, 0, 0, 0, 0], false, 128),
        ("LW-900P", 36, &[8, 0, 0, 6, 0, 0, 0, 0], true, 384),
        ("PEARLabel 270", 24, &[8, 0, 0, 5, 0, 0, 0, 0], false, 192),
        (
            "LW-Z700",
            24,
            &[20, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            true,
            128,
        ),
        (
            "LW-K600",
            24,
            &[20, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            true,
            128,
        ),
        ("LW-C610", 24, &c610_bt2, false, 256),
        ("LW-C630", 24, &c630_ble, false, 128),
        (
            "LW-Z730",
            24,
            &[
                22, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 180,
            ],
            false,
            128,
        ),
        (
            "LW-C650",
            24,
            &[
                22, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 104,
            ],
            false,
            256,
        ),
        (
            "Pro100",
            50,
            &[12, 0, 0, 0x21, 0, 0, 0, 0, 0, 0x03, 0, 0],
            false,
            496,
        ),
        (
            "PEARLabel 400iXL",
            100,
            &[12, 0, 0, 0x23, 0, 0, 0, 0, 0, 0x03, 0, 0],
            false,
            1088,
        ),
    ];

    for (model, width_mm, raw_status, supports_half_cut, expected_dots) in checks {
        let parsed = epson::parse_status_for_model(model, raw_status).unwrap();
        let printer = synthetic_epson(model, width_mm, parsed);

        let cap = print_profiles::capabilities(&printer).unwrap();
        assert_eq!(
            cap["fields"]["mode"]["values"],
            json!(["standard"]),
            "{model}"
        );
        assert_eq!(
            cap["modes"][0]["printable_height_points"], expected_dots,
            "{model}"
        );
        assert_eq!(
            cap["fields"]["half_cut"]["supported"], supports_half_cut,
            "{model}"
        );
        assert_eq!(
            cap["fields"]["half_cut_continuous"]["supported"], false,
            "{model}"
        );
        assert_eq!(
            cap["fields"]["half_cut_error_detection"]["supported"], false,
            "{model}"
        );
        assert_eq!(cap["fields"]["drop_stop"]["supported"], false, "{model}");

        let defaults = print_profiles::defaults(&printer).unwrap();
        assert_eq!(defaults.mode, PrintMode::Standard, "{model}");
        print_profiles::validate_media(&printer, &defaults).unwrap();

        for bad_mode in [PrintMode::Fast, PrintMode::Medium, PrintMode::Slow] {
            let mut s = defaults.clone();
            s.mode = bad_mode;
            assert!(
                print_profiles::epson_options(model, &s).is_err(),
                "{model} {bad_mode:?}"
            );
        }

        let half = PrintSettings {
            cut_mode: SettingsCut::EachLabel,
            half_cut: true,
            ..defaults.clone()
        };
        assert_eq!(
            print_profiles::validate_media(&printer, &half).is_ok(),
            supports_half_cut,
            "{model}"
        );

        let carried = PrintSettings {
            mode: PrintMode::Fast,
            half_cut: true,
            half_cut_continuous: true,
            half_cut_error_detection: true,
            drop_stop: true,
            density: Some(0),
            ..Default::default()
        };
        let auto = print_automation::configure(&printer, "current", Some(carried), None).unwrap();
        assert_eq!(auto["apply_allowed"], true, "{model}: {auto}");
        assert_eq!(auto["proposed_settings"]["mode"], "standard", "{model}");
        assert_eq!(
            auto["proposed_settings"]["half_cut"], supports_half_cut,
            "{model}"
        );
        assert_eq!(
            auto["proposed_settings"]["half_cut_continuous"], false,
            "{model}"
        );
        assert_eq!(auto["proposed_settings"]["drop_stop"], false, "{model}");

        let content = print_configuration::ContentHints {
            bitmap_images: 1,
            solid_fills: 1,
            limited_barcodes: 1,
        };
        let prop = print_configuration::proposal(&printer, "device", None, None, &content).unwrap();
        assert_eq!(prop["proposed_settings"]["mode"], "standard", "{model}");
    }
}

#[test]
fn f5_22b_safety_bits_enforce_magnetic_big_roll_and_cut_prohibitions() {
    let base_22b = |tw: u8, ts_byte: u8, t8o: u8| -> [u8; 22] {
        let mut frame = [0u8; 22];
        frame[0] = 22;
        frame[6] = tw;
        frame[8] = ts_byte;
        frame[10] = t8o;
        frame
    };

    for model in ["LW-C630", "LW-Z730", "LW-C650"] {
        // TS bit 0x20 (magnetic) forbids automatic cutting and allows manual CutMode::None;
        // TS bit 0x10 (non-die-cut big roll) stays blocked.
        let mag = epson::parse_status_22b(model, &base_22b(5, 0x20, 0)).unwrap();
        let mag_mc = mag.media_constraints().unwrap();
        assert!(mag_mc.magnetic && !mag_mc.full_cut_allowed && !mag_mc.half_cut_allowed);
        assert!(
            mag.validate_ready(24)
                .unwrap_err()
                .to_string()
                .contains("磁性标签带")
        );
        let mag_rec = mag.recommended_options().unwrap();
        assert_eq!(mag_rec.cut_mode, CutMode::None);
        mag.validate_ready_with_options(24, &mag_rec).unwrap();

        let big = epson::parse_status_22b(model, &base_22b(5, 0x10, 0)).unwrap();
        assert!(big.media_constraints().unwrap().big_roll);
        assert!(
            big.validate_ready(24)
                .unwrap_err()
                .to_string()
                .contains("大卷")
        );

        // T8O bit 0x20 forbids automatic full cut; CutMode::None remains allowed and recommended.
        let no_cut = epson::parse_status_22b(model, &base_22b(5, 0, 0x20)).unwrap();
        let mc = no_cut.media_constraints().unwrap();
        assert!(!mc.limits_readable);
        assert!(mc.raw_tape_options.is_none());
        assert!(!mc.full_cut_allowed);
        assert!(
            no_cut
                .validate_ready(24)
                .unwrap_err()
                .to_string()
                .contains("不支持全切")
        );
        let rec = no_cut.recommended_options().unwrap();
        assert_eq!(rec.cut_mode, CutMode::None);
        no_cut.validate_ready_with_options(24, &rec).unwrap();

        // T8O bit 0x80 (unreadable cartridge info) blocks printing.
        let unreadable = epson::parse_status_22b(model, &base_22b(5, 0, 0x80)).unwrap();
        assert!(
            unreadable
                .validate_ready(24)
                .unwrap_err()
                .to_string()
                .contains("无法识别")
        );

        // Speed/density/mirror suggestions stay unreadable on F5; Ribbon 12 mm requires CutMode::None;
        // closed unverified media (Braille TR=64, Cleaning TR=144) stay blocked.
        let suggest_bits = epson::parse_status_22b(model, &base_22b(5, 0, 0x0e)).unwrap();
        suggest_bits.validate_ready(24).unwrap();
        let mut ribbon_frame = base_22b(3, 0, 0);
        ribbon_frame[7] = 146; // Ribbon 12 mm
        let ribbon = epson::parse_status_22b(model, &ribbon_frame).unwrap();
        assert!(ribbon.validate_ready(12).is_err());
        ribbon
            .validate_ready_with_options(
                12,
                &EpsonOptions {
                    cut_mode: CutMode::None,
                    ..EpsonOptions::default()
                },
            )
            .unwrap();
        let mut braille_frame = base_22b(3, 0, 0);
        braille_frame[7] = 64;
        assert!(
            epson::parse_status_22b(model, &braille_frame)
                .unwrap()
                .validate_ready_with_options(
                    12,
                    &EpsonOptions {
                        cut_mode: CutMode::None,
                        ..EpsonOptions::default()
                    }
                )
                .is_err()
        );
    }
}

/// End-to-end verification of `decode -> evaluate -> validate_ready_with_options -> supplies`
/// across every supported Epson status layout (8B, 64B ASCII, 20B, 22B, 36B BLE, 92B BT2, 78B, 12B).
#[test]
fn end_to_end_decode_evaluate_validate_and_supplies_across_all_layouts() {
    let ascii64 = |body: &[u8]| -> Vec<u8> {
        let mut frame = Vec::from(body);
        frame.resize(63, b' ');
        frame.push(0xff);
        frame
    };

    // 1) 8-byte USB: CoverOpen via EI bit 0x80 stops device with a single ER:33 issue.
    let usb8_ok = epson::parse_status_for_model("LW-600P", &[8, 0, 0, 5, 0, 0, 0, 0]).unwrap();
    assert_eq!(epson::status::evaluate(&usb8_ok).category, "ready");
    usb8_ok
        .validate_ready_with_options(24, &EpsonOptions::default())
        .unwrap();
    let p_600 = synthetic_epson("LW-600P", 24, usb8_ok);
    assert!(supplies::look(&p_600)["tape"].is_null());
    assert!(supplies::normalized_colors(&p_600).is_none());

    let usb8_cover =
        epson::parse_status_for_model("LW-600P", &[8, 0, 1, 5, 0, 0x80, 0, 0]).unwrap();
    let eval_cover = epson::status::evaluate(&usb8_cover);
    assert_eq!(eval_cover.category, "stopped");
    assert_eq!(eval_cover.issues.len(), 1);
    assert_eq!(eval_cover.issues[0].code, "ER:33");
    assert!(
        usb8_cover
            .validate_ready_with_options(24, &EpsonOptions::default())
            .unwrap_err()
            .to_string()
            .contains("舱盖")
    );

    // 2) 64-byte ASCII @BDC ST: single ER issue (no duplicate ER2), no invented colours.
    let c410_ok = epson::parse_status_for_model(
        "LW-C410",
        &ascii64(b"@BDC ST\r\nST:00;ER:00;TW:04;TR:00;EI:00;TO:00;"),
    )
    .unwrap();
    assert_eq!(epson::status::evaluate(&c410_ok).category, "ready");
    c410_ok.validate_ready(18).unwrap();
    let p_c410 = synthetic_epson("LW-C410", 18, c410_ok);
    assert!(supplies::look(&p_c410)["tape"].is_null());

    let c410_err = epson::parse_status_for_model(
        "LW-C410",
        &ascii64(b"@BDC ST\r\nST:00;ER:21;TW:04;TR:00;EI:00;TO:00;"),
    )
    .unwrap();
    let eval_c410 = epson::status::evaluate(&c410_err);
    assert_eq!(eval_c410.category, "stopped");
    assert_eq!(eval_c410.issues.len(), 1);
    assert_eq!(eval_c410.issues[0].code, "ER:33");

    // 3) 20-byte binary: TO bit 0x80 blocks printing with width confirmation.
    let mut z900_to = [0u8; 20];
    z900_to[0] = 20;
    z900_to[3] = 5;
    z900_to[8] = 0x80;
    let st_z900 = epson::parse_status_for_model("LW-Z900", &z900_to).unwrap();
    assert_eq!(epson::status::evaluate(&st_z900).category, "ready");
    assert!(
        st_z900
            .validate_ready(24)
            .unwrap_err()
            .to_string()
            .contains("确认带宽")
    );

    // 4) 36-byte BLE @BDC ST2 -> 22-byte status: T8S=0 reports no colour; byte [3] ER2 stops device.
    let mut ble_inner = [0u8; 22];
    ble_inner[0] = 22;
    ble_inner[6] = 5;
    ble_inner[9] = 0x00; // T8S = 0 (no colour sensing on F5)
    let mut ble36 = Vec::with_capacity(36);
    ble36.extend_from_slice(b"@BDC ST2\r\n");
    ble36.extend_from_slice(&24_u16.to_le_bytes());
    ble36.push(b';');
    ble36.extend_from_slice(&ble_inner);
    ble36.push(0x00);
    assert_eq!(epson::bdc_st2_frame_len(&ble36).unwrap(), 36);
    let st_c650 = epson::parse_status_for_model("LW-C650", &ble36).unwrap();
    assert_eq!(epson::status::evaluate(&st_c650).category, "ready");
    st_c650.validate_ready(24).unwrap();
    let p_c650 = synthetic_epson("LW-C650", 24, st_c650);
    assert!(supplies::look(&p_c650)["tape"].is_null());
    assert!(supplies::look(&p_c650)["text"].is_null());
    assert!(supplies::normalized_colors(&p_c650).is_none());

    ble_inner[3] = 0x21; // Retained error ER2
    let st_c650_er2 = epson::parse_status_for_model("LW-C650", &ble_inner).unwrap();
    let eval_er2 = epson::status::evaluate(&st_c650_er2);
    assert_eq!(eval_er2.category, "stopped");
    assert_eq!(eval_er2.issues.len(), 1);
    assert_eq!(eval_er2.issues[0].code, "ER2:33");
    assert!(st_c650_er2.validate_ready(24).is_err());

    // 5) 92-byte BT2 @BDC ST2 -> 78-byte status on LW-C610 (no colour sensing) vs LW-Z5000 (colour sensing).
    let mut bin78 = [0u8; 78];
    bin78[0] = 78;
    bin78[3] = 5; // 24 mm
    bin78[21] = 0x00; // T8S = 0
    let mut bt2_92 = Vec::with_capacity(92);
    bt2_92.extend_from_slice(b"@BDC ST2\r\n");
    bt2_92.extend_from_slice(&80_u16.to_le_bytes());
    bt2_92.push(b';');
    bt2_92.extend_from_slice(&bin78);
    bt2_92.push(0x00);
    assert_eq!(epson::bdc_st2_frame_len(&bt2_92).unwrap(), 92);
    let st_c610 = epson::parse_status_for_model("LW-C610", &bt2_92).unwrap();
    assert_eq!(epson::status::evaluate(&st_c610).category, "ready");
    st_c610.validate_ready(24).unwrap();
    let p_c610 = synthetic_epson("LW-C610", 24, st_c610);
    assert!(supplies::look(&p_c610)["tape"].is_null());
    assert!(supplies::normalized_colors(&p_c610).is_none());

    bin78[21] = 0x09; // White tape, black text on LW-Z5000
    let st_z5000 = epson::parse_status_for_model("LW-Z5000", &bin78).unwrap();
    assert_eq!(epson::status::evaluate(&st_z5000).category, "ready");
    st_z5000.validate_ready(24).unwrap();
    let p_z5000 = synthetic_epson("LW-Z5000", 24, st_z5000);
    assert_eq!(supplies::look(&p_z5000)["tape"]["name"], "白色");
    assert_eq!(supplies::look(&p_z5000)["text"]["name"], "黑色");
    assert_eq!(
        supplies::normalized_colors(&p_z5000),
        Some(supplies::NormalizedMediaColors {
            tape: supplies::NormalizedColor::White,
            text: supplies::NormalizedColor::Black,
        })
    );

    // 6) 12-byte Pro100: 24 mm TW=0x22 passes end-to-end with IR; PRO_OPT=0x80 rejected as unsupported material.
    let pro24 =
        epson::parse_status_for_model("Pro100", &[12, 0, 0, 0x22, 0, 0, 0, 0, 0, 0x05, 0, 0])
            .unwrap();
    assert_eq!(epson::status::evaluate(&pro24).category, "ready");
    pro24.validate_ready(24).unwrap();
    let p_pro = synthetic_epson("Pro100", 24, pro24.clone());
    assert!(supplies::look(&p_pro)["tape"].is_null());
    let img24 = blank_gray_png(2, 188);
    let wire = epson::encode_pages_with_status(
        "Pro100",
        &[&img24],
        24,
        1,
        &EpsonOptions::default(),
        &pro24,
    )
    .unwrap();
    assert!(
        wire.groups[0]
            .data
            .windows(9)
            .any(|w| w == [0x1b, b'{', 6, b't', 0x22, 0x00, 0x05, 0x9b, b'}'])
    );

    let pro_precut =
        epson::parse_status_for_model("Pro100", &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x80, 0x05, 0, 0])
            .unwrap();
    pro_precut.validate_ready(100).unwrap();
    let pro_bad =
        epson::parse_status_for_model("Pro100", &[12, 0, 0, 0x21, 0, 0, 0, 0, 0x80, 0x05, 0, 0])
            .unwrap();
    let precut_err = pro_bad.validate_ready(50).unwrap_err().to_string();
    assert!(precut_err.contains("当前耗材暂不支持打印"), "{precut_err}");
    assert!(!precut_err.contains("确认带宽"), "{precut_err}");
}

/// Proves frozen `media_signature` digests remain byte-identical for all 5 original networked
/// Epson models and all Brother models, while newly added local-agent Epson models hash extended
/// media keys (`IR`, `PRO_OPT`, `TWS`, etc.) matching `same_media`.
#[test]
fn media_signature_preserves_legacy_digests_and_hashes_new_model_fields() {
    let legacy_epson_digest = |s: &epson::EpsonStatus| -> String {
        let fields = json!([
            "epson",
            s.model,
            s.media_type,
            s.media_width_code,
            s.tape_color,
            s.ribbon_color,
            s.is_big_roll,
            s.raw_fields.get("T8O"),
            s.raw_fields.get("TS"),
            s.raw_fields.get("TO"),
            s.raw_fields.get("T8S"),
            s.raw_fields.get("T8T"),
            s.raw_fields.get("T8B")
        ]);
        digest_hex(&serde_json::to_vec(&fields).unwrap())
    };

    // Original 5 networked Epson models must keep identical digests even with extra raw keys set.
    for (model, status_len) in [
        ("LW-Z5000", 78usize),
        ("LW-Z5010", 78),
        ("LW-1000P", 20),
        ("OK1000P", 20),
        ("LW-PX800", 20),
    ] {
        let mut raw = vec![0u8; status_len];
        raw[0] = status_len as u8;
        raw[3] = 5; // 24 mm
        raw[9] = 0x07; // IR
        raw[17] = 0x09; // TC
        raw[18] = 0x01; // RC
        if status_len == 78 {
            raw[21] = 0x09; // T8S
            raw[32] = 0x01; // TWS
            raw[58] = 24; // BTW
        }
        let st = epson::parse_status_20_78(model, &raw).unwrap();
        let expected = legacy_epson_digest(&st);
        let printer = synthetic_epson(model, 24, st);
        assert_eq!(
            print_profiles::media_signature(&printer)
                .unwrap()
                .as_deref(),
            Some(expected.as_str()),
            "legacy networked model {model} signature must remain frozen"
        );
    }

    // Brother models must keep identical digests.
    for (model, model_code) in [
        ("PT-P950NW", 0x72u8),
        ("PT-P900W", 0x71),
        ("PT-D800W", 0x74),
        ("PT-P750W", 0x68),
        ("PT-E550W", 0x67),
    ] {
        let mut frame = [0u8; 32];
        frame[0] = 0x80;
        frame[1] = 0x20;
        frame[2] = b'B';
        frame[3] = 0x30;
        frame[4] = model_code;
        frame[10] = 12; // 12 mm
        frame[11] = 1; // Laminated
        frame[24] = 1; // White tape
        frame[25] = 8; // Black text
        let bs = brother::parse_status_slice(&frame).unwrap();
        let expected = digest_hex(
            &serde_json::to_vec(&json!([
                "brother",
                bs.model_code,
                bs.media_type,
                bs.media_width_code,
                bs.media_length_mm,
                bs.tape_color,
                bs.text_color
            ]))
            .unwrap(),
        );
        let printer = Printer {
            id: format!("synthetic-{model}"),
            config: PrinterInput {
                name: format!("Synthetic {model}"),
                manufacturer: "Brother".into(),
                model: model.into(),
                location: String::new(),
                adapter: "brother_raster".into(),
                endpoint: "tcp://127.0.0.1:9100".into(),
                web_url: None,
                media_width_mm: Some(12),
                enabled: true,
            },
            capabilities: serde_json::to_value(&bs).unwrap(),
            status: "ready".into(),
            last_seen: Some(1),
            last_error: None,
            created_at: 1,
        };
        assert_eq!(
            print_profiles::media_signature(&printer)
                .unwrap()
                .as_deref(),
            Some(expected.as_str()),
            "Brother model {model} signature must remain frozen"
        );
    }

    // New local-agent Epson models include IR and PRO_OPT in media_signature.
    for model in ["Pro100", "PEARLabel 400iXL"] {
        let st_ir1 =
            epson::parse_status_12b(model, &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x00, 0x01, 0, 0])
                .unwrap();
        let st_ir2 =
            epson::parse_status_12b(model, &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x00, 0x02, 0, 0])
                .unwrap();
        let st_precut =
            epson::parse_status_12b(model, &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x80, 0x01, 0, 0])
                .unwrap();
        let sig1 = print_profiles::media_signature(&synthetic_epson(model, 100, st_ir1))
            .unwrap()
            .unwrap();
        let sig2 = print_profiles::media_signature(&synthetic_epson(model, 100, st_ir2))
            .unwrap()
            .unwrap();
        let sig_precut = print_profiles::media_signature(&synthetic_epson(model, 100, st_precut))
            .unwrap()
            .unwrap();
        assert_ne!(
            sig1, sig2,
            "{model} changing IR must change media_signature"
        );
        assert_ne!(
            sig1, sig_precut,
            "{model} changing PRO_OPT must change media_signature"
        );
    }

    // 22B models distinguish packed TO width-confirmation bit in media_signature.
    let mut c650_a = [0u8; 22];
    c650_a[0] = 22;
    c650_a[6] = 5;
    let mut c650_b = c650_a;
    c650_b[8] = 0x40; // TO = 0x80
    let sig_a = print_profiles::media_signature(&synthetic_epson(
        "LW-C650",
        24,
        epson::parse_status_22b("LW-C650", &c650_a).unwrap(),
    ))
    .unwrap()
    .unwrap();
    let sig_b = print_profiles::media_signature(&synthetic_epson(
        "LW-C650",
        24,
        epson::parse_status_22b("LW-C650", &c650_b).unwrap(),
    ))
    .unwrap()
    .unwrap();
    assert_ne!(sig_a, sig_b);
}
