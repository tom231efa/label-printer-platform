//! Pre-edit and post-edit byte-for-byte wire-identity proof across all 7 native protocol families,
//! including all 30 Epson models across their legal setting matrices (with default pre-print cut
//! enabled), plus Epson `pre_print_cut=false` and special media, all 10 Brother PT sub-families,
//! Brother QL, Brother QL2, all 4 Brother TD/RJ sub-families, Brother FBPL, and Brother VC-500W.
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    imaging::BicolorSeparationMode,
    models::{self, EpsonFamily},
    protocol::{
        brother::{self, options::PrintOptions as PtOptions},
        brother_fbpl::{
            self, FbplCutSchedule, FbplDirection, FbplLabelSize, FbplLength, FbplMediaMode,
            FbplOptions, FbplPostPrint,
        },
        brother_ql::{self, QlCompression, QlPrintOptions},
        brother_ql2::{self, Ql2Compression, Ql2PrintOptions},
        brother_tdrj::{self, CompressionMode, MediaBlockParams, MediaInfoInput, MediaSensorMode},
        brother_vc500w::{
            self, Vc500wConfig, Vc500wCutMode, Vc500wImageInput, Vc500wMediaModeInfo,
            Vc500wOrientation, Vc500wPageInput, Vc500wPrintMode, Vc500wPrintOptions,
            Vc500wWirePrintMode,
        },
        epson::{
            self,
            options::{CutMode as EpsonCutMode, EpsonOptions, Speed as EpsonSpeed},
        },
    },
};
use sha2::{Digest, Sha256};
use std::io::Cursor;

fn sha256_bytes(hasher: Sha256) -> [u8; 32] {
    hasher.finalize().into()
}

fn feed_bytes(h: &mut Sha256, tag: &str, data: &[u8]) {
    h.update(tag.as_bytes());
    h.update(b":");
    h.update((data.len() as u64).to_le_bytes());
    h.update(data);
    h.update(b"\n");
}

/// Asymmetric directional PNG (contains a distinct top-left L-shape, a mid-right red block,
/// semi-transparent accent, and a bottom-right dot) so any mirror/rotation/mask/bit change shifts
/// wire bytes immediately.
fn directional_png(width: u32, height: u32) -> Vec<u8> {
    let mut img = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    for dx in 0..8.min(width) {
        if 2 < height {
            img.put_pixel(dx, 2, Rgba([0, 0, 0, 255]));
        }
    }
    for dy in 0..12.min(height) {
        if 1 < width {
            img.put_pixel(1, dy, Rgba([0, 0, 0, 255]));
        }
    }
    let rx0 = (width * 2 / 3).min(width.saturating_sub(1));
    let ry0 = (height / 2).min(height.saturating_sub(1));
    for dx in 0..6 {
        for dy in 0..6 {
            if rx0 + dx < width && ry0 + dy < height {
                img.put_pixel(rx0 + dx, ry0 + dy, Rgba([220, 20, 20, 255]));
            }
        }
    }
    if width > 5 && height > 5 {
        img.put_pixel(width - 4, height - 3, Rgba([10, 40, 180, 180]));
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn epson_status_for(model: &str, width_mm: u8, tr: u8) -> epson::EpsonStatus {
    let prof = epson::profile(model).unwrap();
    let tw = match prof.family {
        EpsonFamily::L2Pro100_12b => match width_mm {
            24 => 0x22,
            50 => 0x21,
            100 => 0x23,
            _ => unreachable!(),
        },
        _ => match width_mm {
            4 => 1,
            6 => 2,
            9 => 3,
            12 => 3,
            18 => 4,
            24 => 5,
            36 => 6,
            50 => 0x57,
            _ => 5,
        },
    };
    match prof.status_layout {
        models::EpsonStatusLayout::Binary78 => {
            let mut raw = [0u8; 78];
            raw[0] = 78;
            raw[3] = tw;
            raw[4] = tr;
            epson::parse_status_20_78(model, &raw).unwrap()
        }
        models::EpsonStatusLayout::Binary20 => {
            let mut raw = [0u8; 20];
            raw[0] = 20;
            raw[3] = tw;
            raw[4] = tr;
            epson::parse_status_20_78(model, &raw).unwrap()
        }
        models::EpsonStatusLayout::Binary12 => {
            epson::parse_status_12b(model, &[12, 0, 0, tw, tr, 0, 0, 0, 0, 5, 0, 0]).unwrap()
        }
        models::EpsonStatusLayout::Binary22 => {
            let mut raw = [0u8; 22];
            raw[0] = 22;
            raw[6] = tw;
            raw[7] = tr;
            epson::parse_status_22b(model, &raw).unwrap()
        }
        models::EpsonStatusLayout::Binary8 => {
            epson::parse_status_8b(model, &[8, 0, 0, tw, tr, 0, 0, 0]).unwrap()
        }
        models::EpsonStatusLayout::AsciiBdcSt => epson::parse_status_ascii_bdc_st(
            model,
            b"@BDC ST\r\nST:00;ER:00;TW:04;TR:00;EI:00;TO:00;                  \xff",
        )
        .unwrap(),
    }
}

#[test]
fn wire_identity_all_30_epson_models_and_legal_combinations() {
    assert_eq!(models::epson::MODELS.len(), 30);
    let mut hasher = Sha256::new();
    let mut legal_count = 0usize;

    for m in models::epson::MODELS {
        let prof = epson::profile(m.name).unwrap();
        let width_mm = m.default_width;
        let height = epson::printable_height(prof, width_mm).unwrap();
        let st = epson_status_for(m.name, width_mm, 0);
        let p0 = directional_png(24, height);
        let p1 = directional_png(30, height);
        let pages: [&[u8]; 2] = [&p0, &p1];

        for speed in [EpsonSpeed::High, EpsonSpeed::Middle, EpsonSpeed::Low] {
            for cut_mode in [
                EpsonCutMode::EachLabel,
                EpsonCutMode::AfterJob,
                EpsonCutMode::None,
                EpsonCutMode::EveryN,
            ] {
                for half_cut in [false, true] {
                    for half_cut_continuous in [false, true] {
                        for half_cut_error_detection in [false, true] {
                            for drop_stop in [false, true] {
                                for mirror in [false, true] {
                                    let opts = EpsonOptions {
                                        speed,
                                        density: if mirror { 2 } else { 0 },
                                        cut_mode,
                                        cut_every_n: (cut_mode == EpsonCutMode::EveryN)
                                            .then_some(2),
                                        half_cut,
                                        half_cut_continuous,
                                        half_cut_error_detection,
                                        drop_stop,
                                        pre_print_cut: true,
                                        mirror,
                                        ..EpsonOptions::default()
                                    };
                                    if opts.validate(1, pages.len()).is_err()
                                        || opts.validate_model(prof).is_err()
                                    {
                                        continue;
                                    }
                                    let encoded = epson::encode_pages_with_status(
                                        m.name, &pages, width_mm, 1, &opts, &st,
                                    )
                                    .unwrap();
                                    legal_count += 1;
                                    for (gi, g) in encoded.groups.iter().enumerate() {
                                        feed_bytes(
                                            &mut hasher,
                                            &format!("{}:{legal_count}:{gi}", m.name),
                                            &g.data,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Extra Epson special cases: pre_print_cut=false, TR=16 self-lam, TR=151/BTK=102 big roll,
    // Z900 TR=96/97/98 die-cut, Pro100 pre-cut & die-cut.
    {
        let st_z5 = epson_status_for("LW-Z5000", 24, 0);
        let p = directional_png(40, 240);
        let off = epson::encode_pages_with_status(
            "LW-Z5000",
            &[&p, &p],
            24,
            1,
            &EpsonOptions {
                pre_print_cut: false,
                ..EpsonOptions::default()
            },
            &st_z5,
        )
        .unwrap();
        feed_bytes(&mut hasher, "z5000:precut_off", &off.groups[0].data);

        let st_sl = epson_status_for("LW-Z5000", 24, 16);
        let sl = epson::encode_pages_with_status(
            "LW-Z5000",
            &[&p],
            24,
            1,
            &EpsonOptions::default(),
            &st_sl,
        )
        .unwrap();
        feed_bytes(&mut hasher, "z5000:tr16", &sl.groups[0].data);

        let mut br_raw = [0u8; 78];
        br_raw[0] = 78;
        br_raw[3] = 0x57;
        br_raw[4] = 151;
        br_raw[20] = 0x10;
        br_raw[33] = 1;
        br_raw[59..61].copy_from_slice(&102u16.to_be_bytes());
        br_raw[61] = 2;
        let st_br = epson::parse_status_20_78("LW-Z5000", &br_raw).unwrap();
        let p_br = directional_png(273, 126);
        let br = epson::encode_pages_with_status(
            "LW-Z5000",
            &[&p_br],
            50,
            1,
            &EpsonOptions::default(),
            &st_br,
        )
        .unwrap();
        feed_bytes(&mut hasher, "z5000:bigroll102", &br.groups[0].data);

        let st_z9 = epson_status_for("LW-Z900", 36, 96);
        let p_z9 = directional_png(354, 354);
        let z9 = epson::encode_pages_with_status(
            "LW-Z900",
            &[&p_z9],
            36,
            1,
            &EpsonOptions::default(),
            &st_z9,
        )
        .unwrap();
        feed_bytes(&mut hasher, "z900:tr96", &z9.groups[0].data);

        let st_pro =
            epson::parse_status_12b("Pro100", &[12, 0, 0, 0x23, 0, 0, 0, 0, 0x80, 5, 0, 0])
                .unwrap();
        let p_pro = directional_png(413, 968);
        let pro = epson::encode_pages_with_status(
            "Pro100",
            &[&p_pro],
            100,
            1,
            &EpsonOptions::default(),
            &st_pro,
        )
        .unwrap();
        feed_bytes(&mut hasher, "pro100:precut", &pro.groups[0].data);
    }

    assert_eq!(legal_count, 524);
    let digest = sha256_bytes(hasher);
    assert_eq!(
        digest,
        [
            0x24, 0xf0, 0x6f, 0x40, 0x69, 0xef, 0xa9, 0x11, 0xaf, 0xad, 0x5d, 0xd0, 0x1c, 0x9b,
            0x1b, 0x02, 0x40, 0x11, 0x5f, 0x33, 0x62, 0x7c, 0xa9, 0xd3, 0x8a, 0x8c, 0x25, 0x1c,
            0x39, 0x34, 0xd2, 0x1f,
        ],
        "Epson wire bytes MUST remain byte-for-byte identical to pre-edit baseline"
    );
}

#[test]
fn wire_identity_all_six_brother_protocol_families() {
    let mut hasher = Sha256::new();

    // 1. brother_raster (all 10 sub-families)
    let pt_models = [
        ("PT-P950NW", 24u8),
        ("PT-9800PCN", 24),
        ("PT-E550W", 24),
        ("PT-P910BT", 24),
        ("PT-P710BT", 24),
        ("PT-E560BT", 24),
        ("PT-D410", 18),
        ("PT-D450", 18),
        ("PT-H500", 24),
        ("PT-P300BT", 12),
        ("PT-P320BT", 12),
        ("PT-N25BT", 12),
    ];
    for (model_name, width_mm) in pt_models {
        let series = models::brother_series(model_name).unwrap();
        let opts_base = PtOptions {
            series,
            auto_cut: series.auto_cut,
            half_cut: false,
            cut_every: u8::from(series.auto_cut),
            margin_dots: series.standard.margin.0,
            ..PtOptions::default()
        };
        let (h, _) = opts_base.area(width_mm).unwrap();
        let w = opts_base.raster_limits().unwrap().0.max(60);
        let p = directional_png(w, h);
        for mirror in [false, true] {
            let opts = PtOptions {
                mirror,
                half_cut: series.half_cut && mirror,
                ..opts_base
            };
            let enc = brother::encode_job(&[&p, &p], width_mm, &opts).unwrap();
            for (pi, page) in enc.pages.iter().enumerate() {
                feed_bytes(
                    &mut hasher,
                    &format!("pt:{model_name}:m{mirror}:{pi}"),
                    page,
                );
            }
        }
    }

    // 2. brother_ql
    for (model, media_code, two_color, comp, mirror) in [
        (
            &brother_ql::QL_820NWB,
            "62",
            false,
            QlCompression::None,
            false,
        ),
        (
            &brother_ql::QL_820NWB,
            "62",
            false,
            QlCompression::Tiff,
            true,
        ),
        (
            &brother_ql::QL_820NWB,
            "62",
            true,
            QlCompression::Tiff,
            false,
        ),
        (
            &brother_ql::QL_820NWB,
            "24dia",
            false,
            QlCompression::Tiff,
            false,
        ),
        (
            &brother_ql::QL_820NWB,
            "58dia",
            false,
            QlCompression::Tiff,
            true,
        ),
        (&brother_ql::QL_600, "62", false, QlCompression::None, false),
        (
            &brother_ql::QL_1110NWB,
            "102",
            false,
            QlCompression::Tiff,
            false,
        ),
    ] {
        let media = brother_ql::find_media(model, media_code).unwrap();
        let opts = QlPrintOptions {
            two_color,
            bicolor_mode: BicolorSeparationMode::Threshold,
            compression: comp,
            mirror,
            auto_cut: true,
            cut_every: 2,
            cut_at_end: true,
            copies: 2,
            ..QlPrintOptions::default()
        };
        let (min_w, _) = opts.raster_limits(model, media).unwrap();
        let p = directional_png(min_w.max(200), media.printable_pins);
        let enc = brother_ql::encode_job(model, &[&p], media, &opts).unwrap();
        for (pi, page) in enc.pages.iter().enumerate() {
            feed_bytes(
                &mut hasher,
                &format!("ql:{}:{media_code}:{two_color}:{mirror}:{pi}", model.name),
                page,
            );
        }
    }

    // 3. brother_ql2
    for (model, media_code, two_color, comp, mirror) in [
        (
            &brother_ql2::QL_2150NWB,
            "62",
            false,
            Ql2Compression::Tiff,
            false,
        ),
        (
            &brother_ql2::QL_2150NWB,
            "62",
            false,
            Ql2Compression::Mode9,
            true,
        ),
        (
            &brother_ql2::QL_2150NWB,
            "62",
            true,
            Ql2Compression::Tiff,
            false,
        ),
        (
            &brother_ql2::QL_2150NWB,
            "24dia",
            false,
            Ql2Compression::Tiff,
            true,
        ),
        (
            &brother_ql2::QL_4150NWB,
            "103.6",
            false,
            Ql2Compression::Tiff,
            false,
        ),
    ] {
        let media = *brother_ql2::find_media(model, media_code).unwrap();
        let mut opts = Ql2PrintOptions::default_for(model);
        opts.two_color = two_color;
        opts.compression = comp;
        opts.mirror = mirror;
        opts.density = Some(2);
        opts.custom_record = Some("R4".into());
        let (min_w, _) = opts.raster_limits(model, &media).unwrap();
        let p = directional_png(min_w.max(200), media.printable_pins);
        let enc = brother_ql2::encode_job(model, &[&p], &media, &opts).unwrap();
        for (pi, page) in enc.pages.iter().enumerate() {
            feed_bytes(
                &mut hasher,
                &format!("ql2:{}:{media_code}:{two_color}:{mirror}:{pi}", model.name),
                page,
            );
        }
    }

    // 4. brother_tdrj (all 4 sub-families)
    let tdrj_cases: &[(&str, MediaInfoInput, bool, bool, bool)] = &[
        (
            "TD-2135NWB",
            MediaInfoInput::Custom(MediaBlockParams {
                sensor_mode: MediaSensorMode::Continuous,
                width_mm: 50.0,
                length_mm: 0.0,
                top_margin_mm: 0.0,
                bottom_margin_mm: 0.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 0.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 0.0,
            }),
            false,
            true,
            true,
        ),
        (
            "TD-4100N",
            MediaInfoInput::Custom(MediaBlockParams {
                sensor_mode: MediaSensorMode::Continuous,
                width_mm: 50.0,
                length_mm: 0.0,
                top_margin_mm: 0.0,
                bottom_margin_mm: 0.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 0.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 0.0,
            }),
            true,
            false,
            false,
        ),
        (
            "TD-4550DNWB",
            MediaInfoInput::Custom(MediaBlockParams {
                sensor_mode: MediaSensorMode::DieCut,
                width_mm: 50.0,
                length_mm: 30.0,
                top_margin_mm: 1.5,
                bottom_margin_mm: 1.5,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 3.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 0.0,
            }),
            true,
            false,
            true,
        ),
        (
            "RJ-4250WB",
            MediaInfoInput::Custom(MediaBlockParams {
                sensor_mode: MediaSensorMode::Continuous,
                width_mm: 50.0,
                length_mm: 0.0,
                top_margin_mm: 0.0,
                bottom_margin_mm: 0.0,
                left_margin_mm: 1.5,
                right_margin_mm: 1.5,
                gap_mm: 0.0,
                mark_offset_mm: 0.0,
                mark_height_mm: 0.0,
            }),
            false,
            true,
            true,
        ),
    ];
    for (model_name, media_input, auto_cut, rotate_180, mirror) in tdrj_cases {
        let model = brother_tdrj::find_model(model_name).unwrap();
        let resolved = brother_tdrj::resolve_media(model, media_input).unwrap();
        let mut opts = brother_tdrj::TdRjPrintOptions::with_media(media_input.clone());
        opts.compression = if model.capabilities.supports_tiff_compression {
            CompressionMode::TiffPackBits
        } else {
            CompressionMode::Uncompressed
        };
        opts.margin_dots = if resolved.sensor_mode == MediaSensorMode::Continuous {
            model.limits.min_continuous_margin_dots
        } else {
            0
        };
        opts.auto_cut = *auto_cut;
        opts.cut_every = if *auto_cut { 2 } else { 1 };
        opts.rotate_180 = *rotate_180;
        opts.mirror = *mirror;
        opts.copies = 2;
        let w = resolved
            .die_cut_max_lines
            .unwrap_or(model.limits.min_raster_lines.max(200));
        let p = directional_png(w, u32::from(resolved.printable_pins));
        let enc = brother_tdrj::encode_job(model, &[&p], &opts).unwrap();
        for (pi, page) in enc.pages.iter().enumerate() {
            feed_bytes(&mut hasher, &format!("tdrj:{model_name}:{pi}"), page);
        }
        feed_bytes(
            &mut hasher,
            &format!("tdrj:{model_name}:trailer"),
            &enc.job_trailer,
        );
    }

    // 5. brother_fbpl
    for (mode, dir, mirror, post_print) in [
        (
            FbplMediaMode::Gap {
                gap: FbplLength::mm(3),
                offset: FbplLength::mm(0),
            },
            FbplDirection::Normal,
            false,
            FbplPostPrint::TearOn,
        ),
        (
            FbplMediaMode::Continuous,
            FbplDirection::Rotated180,
            true,
            FbplPostPrint::FullCutter {
                schedule: FbplCutSchedule::EveryN(2),
                backfeed_after_cut: Some(true),
            },
        ),
    ] {
        let mut opts = FbplOptions::new(FbplLabelSize::mm(50, 30), mode);
        opts.direction = dir;
        opts.mirror = mirror;
        opts.post_print = post_print;
        opts.copies = 2;
        opts.collate = true;
        let p = directional_png(200, 120);
        let enc = brother_fbpl::encode_job("TD-4420TN", &[&p], &opts).unwrap();
        feed_bytes(&mut hasher, &format!("fbpl:{dir:?}:{mirror}"), &enc.bytes);
    }

    // 6. brother_vc500w
    let mut vc_cfg = Vc500wConfig {
        model_name: "VC-500W".to_owned(),
        serial_number: "SIM001".to_owned(),
        crossweb_dpi: 320,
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
    vc_cfg.media_feature.cassette_type = Some("2".to_owned());
    let vc_portrait = directional_png(640, 800);
    let vc_landscape = directional_png(800, 640);
    for (tag, png, ori, mode, cut) in [
        (
            "portrait",
            &vc_portrait,
            Vc500wOrientation::Portrait,
            Vc500wPrintMode::Vivid,
            Vc500wCutMode::Full,
        ),
        (
            "landscape",
            &vc_landscape,
            Vc500wOrientation::Landscape,
            Vc500wPrintMode::Standard,
            Vc500wCutMode::Half,
        ),
    ] {
        let opts = Vc500wPrintOptions {
            mode,
            brightness_step: 1,
            red_step: -1,
            green_step: 0,
            blue_step: 2,
            cut_mode: cut,
            copies: 2,
        };
        let enc = brother_vc500w::encode_job(
            &vc_cfg,
            &[Vc500wPageInput::new(Vc500wImageInput::Encoded(png), ori)],
            &opts,
        )
        .unwrap();
        for i in 0..enc.total_dispatches() {
            let (xml, rgb) = enc.dispatch_payload(i).unwrap();
            feed_bytes(&mut hasher, &format!("vc:{tag}:{i}:xml"), xml.as_bytes());
            feed_bytes(&mut hasher, &format!("vc:{tag}:{i}:rgb"), rgb);
        }
    }

    let digest = sha256_bytes(hasher);
    assert_eq!(
        digest,
        [
            0xd7, 0x86, 0x5b, 0xba, 0x38, 0xaa, 0xd7, 0x6c, 0x8a, 0x07, 0x38, 0xe6, 0x01, 0xc9,
            0x34, 0x51, 0x70, 0x9f, 0x2e, 0x84, 0x1e, 0xa4, 0xb0, 0xe2, 0xbe, 0xbc, 0xa5, 0xed,
            0xd5, 0x25, 0x3f, 0x6e,
        ],
        "Brother 6-family wire bytes MUST remain byte-for-byte identical to pre-edit baseline"
    );
}
