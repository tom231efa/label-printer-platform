#[path = "print_settings_cases/brother_pvc_tube.rs"]
mod brother_pvc_tube;
#[path = "print_settings_cases/foreign_options.rs"]
mod foreign_options;
#[path = "print_settings_cases/models_and_media.rs"]
mod models_and_media;
#[path = "print_settings_cases/ql_fbpl_capabilities.rs"]
mod ql_fbpl_capabilities;
#[path = "print_settings_cases/tdrj_fbpl_media.rs"]
mod tdrj_fbpl_media;
#[path = "print_settings_cases/tiling_restrictions.rs"]
mod tiling_restrictions;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    model::{Job, Printer, PrinterInput},
    native_payload, print_profiles,
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings, output_order},
    protocol::{brother, epson},
};
use serde_json::json;
use std::io::Cursor;

pub(crate) fn printer(adapter: &str, width: u8, capabilities: serde_json::Value) -> Printer {
    Printer {
        id: "synthetic-profile-device".into(),
        config: PrinterInput {
            name: "Profile contract fixture".into(),
            manufacturer: "Fixture".into(),
            model: if adapter == "brother_raster" {
                "PT-P950NW"
            } else {
                "LW-Z5000"
            }
            .into(),
            location: "Test only".into(),
            adapter: adapter.into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(width),
            enabled: true,
        },
        capabilities,
        status: "ready".into(),
        last_seen: Some(1),
        last_error: None,
        created_at: 1,
    }
}

pub(crate) fn brother_printer(kind: u8, width: u8) -> Printer {
    printer(
        "brother_raster",
        width,
        json!({
            "model_code":112,"media_width_mm":width,"media_type":kind,"error_1":0,"error_2":0,
            "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
            "media_width_code":width,"media_length_mm":0,"mode":0,"phase_number":0,
            "notification_number":0,"tape_color":1,"text_color":8,"raw_status_hex":"synthetic-frame"
        }),
    )
}

pub(crate) fn epson_printer(kind: u8, tape_options: u8) -> Printer {
    printer(
        "epson_labelworks",
        12,
        json!({
            "model":"LW-Z5000","media_width_mm":12,"media_width_code":3,
            "media_type":kind,"media_type_name":"Synthetic material","status":0,"error":0,
            "error_remain":0,"completed_pages":0,"printing_page":0,"job_id":0,
            "tape_color":1,"ribbon_color":10,"is_big_roll":false,"receive_buffer_bytes":4096,
            "warning_code":0,"raw_fields":{"T8O":tape_options,"TS":0,"TO":0,"TWS":0},"warnings":[]
        }),
    )
}

#[test]
fn wide_epson_defaults_to_low_speed_before_its_first_observation() {
    let wide = printer("epson_labelworks", 36, json!({}));
    assert_eq!(
        print_profiles::defaults(&wide).unwrap().mode,
        PrintMode::Slow
    );
    let narrow = printer("epson_labelworks", 12, json!({}));
    assert_eq!(
        print_profiles::defaults(&narrow).unwrap().mode,
        PrintMode::Fast
    );
}

#[test]
fn epson_preview_rejects_width_codes_the_transport_cannot_print() {
    let mut printer = epson_printer(0, 0);
    printer.config.media_width_mm = Some(24);
    printer.capabilities["media_width_mm"] = json!(24);
    printer.capabilities["media_width_code"] = json!(0x11);
    let settings = print_profiles::defaults(&printer).unwrap();
    let status: epson::EpsonStatus = serde_json::from_value(printer.capabilities.clone()).unwrap();
    let options = print_profiles::epson_options(&printer.config.model, &settings).unwrap();
    assert!(status.validate_ready_with_options(24, &options).is_err());
    assert!(print_profiles::validate_media(&printer, &settings).is_err());
}

fn png(width: u32, height: u32, noise: bool) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    if noise {
        let mut state = 0x8765_4321u32;
        for p in image.pixels_mut() {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let c = state.to_le_bytes();
            *p = Rgba([c[0], c[1], c[2], 255]);
        }
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn controls(page: &[u8]) -> &[u8] {
    if page.starts_with(&[0; 200]) {
        &page[206..]
    } else {
        page
    }
}

#[test]
fn normalized_cut_modes_produce_the_promised_brother_page_boundaries() {
    let source = png(57, 150, false);
    let pages = vec![source.as_slice(); 5];
    let cases = [
        (CutMode::EachLabel, None, false, 0x40, 0x08, vec![true; 5]),
        (
            CutMode::AfterJob,
            None,
            false,
            0x00,
            0x08,
            vec![false, false, false, false, true],
        ),
        (
            CutMode::EveryN,
            Some(2),
            false,
            0x40,
            0x08,
            vec![false, true, false, true, true],
        ),
        (CutMode::None, None, false, 0x00, 0x18, vec![false; 5]),
        (CutMode::None, None, true, 0x00, 0x00, vec![false; 5]),
        (
            CutMode::EveryN,
            Some(2),
            true,
            0x40,
            0x00,
            vec![false, true, false, true, false],
        ),
    ];
    for (cut_mode, cut_every_n, chain_print, various, advanced, expected) in cases {
        let settings = PrintSettings {
            mode: PrintMode::Standard,
            cut_mode,
            cut_every_n,
            chain_print,
            ..Default::default()
        };
        let options = print_profiles::brother_options(&settings, &brother_printer(1, 12)).unwrap();
        let job = brother::encode_job(&pages, 12, &options).unwrap();
        assert_eq!(job.cut_after, expected);
        for page in &job.pages {
            assert_eq!(controls(page)[16], various);
            assert_eq!(controls(page)[24], advanced);
        }
    }
    let contradictory = PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: CutMode::AfterJob,
        chain_print: true,
        ..Default::default()
    };
    assert!(print_profiles::brother_options(&contradictory, &brother_printer(1, 12)).is_err());
}

#[test]
fn brother_profiles_use_two_axis_dpi_and_freeze_quantized_margin_without_drift() {
    let p = brother_printer(1, 12);
    for (mode, feed, valid, advanced) in [
        (PrintMode::Standard, 360, 0x84, 0x08),
        (PrintMode::HighResolution, 720, 0x86, 0x48),
        (PrintMode::Fast, 180, 0x86, 0x09),
        (PrintMode::HighQuality, 360, 0xc4, 0x08),
    ] {
        let request = PrintSettings {
            mode,
            margin_mm: Some(1.3),
            ..Default::default()
        };
        let (resolved, profile) = print_profiles::resolve(&p, request).unwrap();
        let (again, again_profile) = print_profiles::resolve(&p, resolved.clone()).unwrap();
        assert_eq!(profile.feed_dpi, feed);
        assert_eq!(profile.head_dpi, 360);
        assert_eq!(profile.printable_height_points, 150);
        assert_eq!(resolved, again);
        assert_eq!(profile.margin_dots, again_profile.margin_dots);
        assert!((profile.actual_margin_mm - 1.3).abs() <= 25.4 / f64::from(feed) / 2.0);
        let source = png(feed, profile.printable_height_points, false); // Exactly 25.4 mm of image.
        let options = print_profiles::brother_options(&resolved, &brother_printer(1, 12)).unwrap();
        let job = brother::encode_job(&[&source], 12, &options).unwrap();
        let data = controls(&job.pages[0]);
        assert_eq!(data[3], valid);
        assert_eq!(data[24], advanced);
        assert_eq!(u32::from_le_bytes(data[7..11].try_into().unwrap()), feed);
        assert_eq!(
            u16::from_le_bytes(data[28..30].try_into().unwrap()),
            profile.margin_dots
        );
        print_profiles::validate_media(&p, &resolved).unwrap();
    }
}

#[test]
fn wide_tape_defaults_to_the_slow_careful_mode_of_each_vendor() {
    // Brother: high quality from 36 mm, only where the loaded tape allows the mode.
    assert_eq!(
        print_profiles::defaults(&brother_printer(1, 24))
            .unwrap()
            .mode,
        PrintMode::Standard
    );
    let wide = brother_printer(1, 36);
    let settings = print_profiles::defaults(&wide).unwrap();
    assert_eq!(settings.mode, PrintMode::HighQuality);
    print_profiles::validate_media(&wide, &settings).unwrap();
    let mut other_text = brother_printer(1, 36);
    other_text.capabilities["text_color"] = json!(1);
    assert_eq!(
        print_profiles::defaults(&other_text).unwrap().mode,
        PrintMode::Standard
    );
    assert_eq!(
        print_profiles::defaults(&brother_printer(3, 36))
            .unwrap()
            .mode,
        PrintMode::Standard
    );
    // Epson: low speed from 36 mm.
    let mut epson = epson_printer(0, 0);
    assert_eq!(
        print_profiles::defaults(&epson).unwrap().mode,
        PrintMode::Fast
    );
    epson.config.media_width_mm = Some(36);
    epson.capabilities["media_width_mm"] = json!(36);
    epson.capabilities["media_width_code"] = json!(6);
    assert_eq!(
        print_profiles::defaults(&epson).unwrap().mode,
        PrintMode::Slow
    );
}

#[test]
fn special_brother_material_defaults_allow_only_explicit_standard_no_cut_contract() {
    for (kind, width) in [(4, 12), (4, 18), (21, 12), (21, 24)] {
        let p = brother_printer(kind, width);
        let settings = print_profiles::defaults(&p).unwrap();
        assert_eq!(settings.expected_media_type, Some(kind));
        assert_eq!(settings.mode, PrintMode::Standard);
        assert_eq!(settings.cut_mode, CutMode::None);
        assert!(settings.special_tape_no_cut);
        assert!(!settings.half_cut);
        print_profiles::validate_media(&p, &settings).unwrap();
        let options = print_profiles::brother_options(&settings, &brother_printer(1, 12)).unwrap();
        let series = label_printer_platform::models::brother_series("PT-P950NW").unwrap();
        let source = png(57, series.tape(width).unwrap().0, false);
        let job = brother::encode_job(&[&source], width, &options).unwrap();
        assert_eq!(controls(&job.pages[0])[24], 0x18);
        assert_eq!(job.cut_after, vec![false]);
        let mut wrong = settings.clone();
        wrong.half_cut = true;
        assert!(print_profiles::validate_media(&p, &wrong).is_err());
        wrong = settings.clone();
        wrong.mode = PrintMode::HighQuality;
        assert!(print_profiles::validate_media(&p, &wrong).is_err());
        wrong = settings.clone();
        wrong.expected_media_type = None;
        assert!(print_profiles::validate_media(&p, &wrong).is_err());
    }
    let unsupported = brother_printer(4, 24);
    assert!(
        print_profiles::validate_media(
            &unsupported,
            &print_profiles::defaults(&unsupported).unwrap()
        )
        .is_err()
    );
}

#[test]
fn epson_media_suggestions_can_be_acknowledged_but_cutter_prohibitions_cannot() {
    // Synthetic T8O: low speed, increased density, mirror, no full/half cut.
    let p = epson_printer(150, 2 | 4 | 8 | 16 | 32);
    let suggested = print_profiles::defaults(&p).unwrap();
    assert_eq!(suggested.mode, PrintMode::Slow);
    assert_eq!(suggested.density, Some(3));
    assert!(suggested.mirror);
    assert_eq!(suggested.cut_mode, CutMode::None);
    print_profiles::validate_media(&p, &suggested).unwrap();
    let mut changed = suggested;
    changed.mode = PrintMode::Fast;
    changed.density = Some(0);
    changed.mirror = false;
    assert!(print_profiles::validate_media(&p, &changed).is_err());
    changed.acknowledge_media_recommendations = true;
    print_profiles::validate_media(&p, &changed).unwrap();
    changed.cut_mode = CutMode::EachLabel;
    assert!(print_profiles::validate_media(&p, &changed).is_err());
    changed.cut_mode = CutMode::None;
    changed.half_cut = true;
    assert!(print_profiles::validate_media(&p, &changed).is_err());
    let epson = print_profiles::epson_options(
        &p.config.model,
        &PrintSettings {
            mode: PrintMode::Medium,
            density: Some(-5),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(epson.speed, epson::options::Speed::Middle);
    assert_eq!(epson.density, -5);
}

#[test]
fn material_capabilities_remain_readable_when_native_output_is_unsupported() {
    // Unsupported media (none, SL 16h, unknown, incompatible) keep capabilities readable and
    // refuse plain-tape output; supported special media also refuse plain-tape output.
    for (kind, width, length) in [
        (0, 12, 0),
        (0x16, 12, 0),
        (0x77, 12, 0),
        (0xff, 12, 0),
        (0x11, 12, 0),
        (0x17, 11, 0),
        (0x13, 21, 45),
    ] {
        let mut p = brother_printer(kind, width);
        p.capabilities["media_length_mm"] = json!(length);
        let capabilities = print_profiles::capabilities(&p).unwrap_or_else(|e| {
            panic!("recognized/unknown material {kind:#04x} must not hide capabilities: {e}")
        });
        assert_eq!(capabilities["native"], true);
        assert!(capabilities["loaded_media"].is_object());
        let safe = PrintSettings {
            mode: PrintMode::Standard,
            ..Default::default()
        };
        assert!(print_profiles::validate_media(&p, &safe).is_err());
    }
}

#[test]
fn flexible_id_tape_and_heat_shrink_tube_get_their_own_settings() {
    // Flexible ID tape prints as tape, without half cut.
    let flexible = brother_printer(0x14, 12);
    let defaults = print_profiles::defaults(&flexible).unwrap();
    assert_eq!(defaults.expected_media_type, Some(0x14));
    assert_eq!(defaults.cut_mode, CutMode::EachLabel);
    print_profiles::validate_media(&flexible, &defaults).unwrap();
    let capabilities = print_profiles::capabilities(&flexible).unwrap();
    assert_eq!(capabilities["fields"]["half_cut"]["supported"], false);
    let half = PrintSettings {
        half_cut: true,
        ..defaults
    };
    assert!(print_profiles::validate_media(&flexible, &half).is_err());

    // A tube 2:1 is cut with scissors and has the print area of its size: HS 11.7 mm, 132 pins.
    let tube = brother_printer(0x11, 12);
    let defaults = print_profiles::defaults(&tube).unwrap();
    assert_eq!(defaults.expected_media_type, Some(0x11));
    assert_eq!(defaults.cut_mode, CutMode::None);
    assert!(defaults.special_tape_no_cut);
    let (resolved, profile) = print_profiles::resolve(&tube, defaults).unwrap();
    assert_eq!(profile.printable_height_points, 132);
    // 4.2 mm to 500 mm with the tube's 28-dot margins.
    assert_eq!(profile.margin_dots, 28);
    assert_eq!(
        (profile.min_length_dots, profile.max_length_dots),
        (60, 7_087 - 56)
    );
    print_profiles::validate_media(&tube, &resolved).unwrap();
    let capabilities = print_profiles::capabilities(&tube).unwrap();
    assert_eq!(
        capabilities["fields"]["cut_mode"]["values"],
        json!(["none"])
    );
    assert_eq!(capabilities["fields"]["half_cut"]["supported"], false);
    assert_eq!(capabilities["modes"][0]["printable_height_points"], 132);
    // Width code 36 is no tube of the reference.
    assert!(print_profiles::defaults(&brother_printer(0x11, 36)).is_err());
}

#[test]
fn stopped_status_or_unverified_web_model_cannot_pass_media_preflight() {
    let settings = PrintSettings {
        mode: PrintMode::Standard,
        ..Default::default()
    };
    for state in [2, 4] {
        let mut p = brother_printer(1, 12);
        p.capabilities["state_type"] = json!(state);
        assert!(print_profiles::validate_media(&p, &settings).is_err());
    }
    let p = printer(
        "brother_raster",
        12,
        json!({"source":"brother_web","device_status":"READY",
        "command_mode":"P-touch Template","width_mm":12.0,"model_name":"Synthetic other model"}),
    );
    assert!(print_profiles::validate_media(&p, &settings).is_err());
}

#[test]
fn source_envelope_and_output_order_preserve_shared_bytes_and_physical_limits() {
    let sources = vec![png(570, 150, true)];
    assert!(sources[0].len() * 99 > native_payload::MAX_SOURCE_BYTES);
    let envelope = native_payload::pack(&sources).unwrap();
    let borrowed = native_payload::unpack(&envelope).unwrap();
    let settings = PrintSettings {
        mode: PrintMode::Standard,
        ..Default::default()
    };
    let indices = output_order(1, 99, &settings).unwrap();
    let ordered: Vec<&[u8]> = indices.iter().map(|&i| borrowed[i]).collect();
    assert!(ordered.iter().all(|p| p.as_ptr() == ordered[0].as_ptr()));
    let job = brother::encode_job(
        &ordered,
        12,
        &print_profiles::brother_options(&settings, &brother_printer(1, 12)).unwrap(),
    )
    .unwrap();
    assert_eq!(job.pages.len(), 99);
    assert_eq!(job.encoded_bytes, 206 + 99 * (33 + 570 * 73));
    assert_eq!(controls(&job.pages[0])[11], 0);
    assert_eq!(controls(&job.pages[98])[11], 2);
    assert_eq!(job.pages[97].last(), Some(&0x0c));
    assert_eq!(job.pages[98].last(), Some(&0x1a));
    assert!(output_order(100, 10, &settings).is_ok());
    assert!(output_order(100, 11, &settings).is_err());
    assert_eq!(output_order(1, 1000, &settings).unwrap().len(), 1000);
    assert!(output_order(1, 1001, &settings).is_err());
    let different = PrintSettings {
        collate: true,
        reverse_order: true,
        ..settings
    };
    assert_eq!(
        output_order(3, 2, &different).unwrap(),
        vec![2, 1, 0, 2, 1, 0]
    );
}

#[test]
fn legacy_jobs_keep_absent_native_options_and_new_jobs_preserve_frozen_settings() {
    let old = json!({"id":"legacy-fixture","printer_id":"synthetic-profile-device","name":"Legacy",
        "document_format":"image/png","copies":1,"status":"queued","created_at":1,"updated_at":1,
        "remote_job_id":null,"detail":null,"payload_sha256":"synthetic-digest","payload_bytes":123});
    let mut job: Job = serde_json::from_value(old).unwrap();
    assert!(job.native.is_none());
    assert!(job.target_fingerprint.is_empty());
    assert!(serde_json::to_value(&job).unwrap().get("native").is_none());
    let p = brother_printer(1, 12);
    let (settings, _) = print_profiles::resolve(
        &p,
        PrintSettings {
            mode: PrintMode::HighResolution,
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(3),
            margin_mm: Some(1.3),
            expected_media_type: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    job.native = Some(NativeJob {
        settings: settings.clone(),
        source_pages: 2,
        output_pages: 6,
        codec_version: 1,
        media_signature: print_profiles::media_signature(&p).unwrap(),
        assignment: None,
        batch: None,
        confirmed_pages: None,
        recovery: None,
        source_ref: None,
        tiled: false,
    });
    let restored: Job = serde_json::from_value(serde_json::to_value(job).unwrap()).unwrap();
    assert_eq!(restored.native.unwrap().settings, settings);
}
