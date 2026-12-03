use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use label_printer_platform::{
    model::{Job, Printer, PrinterInput},
    native_api, native_payload, print_automation, print_profiles,
    print_settings::{NativeJob, PrintMode, PrintSettings},
};
use serde_json::json;
use std::io::Cursor;

fn fixture_printer(
    adapter: &str,
    model: &str,
    width: u8,
    capabilities: serde_json::Value,
) -> Printer {
    Printer {
        id: "synthetic-page-profile-device".into(),
        config: PrinterInput {
            name: "Page profile contract fixture".into(),
            manufacturer: "Fixture".into(),
            model: model.into(),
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

fn brother_printer(kind: u8, width: u8, length_mm: u8) -> Printer {
    fixture_printer(
        "brother_raster",
        "PT-P950NW",
        width,
        json!({
            "model_code": 112, "media_width_mm": width, "media_type": kind,
            "error_1": 0, "error_2": 0, "state_type": 0, "phase_type": 0,
            "extended_error": 0, "country_code": 48, "battery_level": 4,
            "media_width_code": width, "media_length_mm": length_mm, "mode": 0,
            "phase_number": 0, "notification_number": 0, "tape_color": 1,
            "text_color": 8, "raw_status_hex": "synthetic-frame"
        }),
    )
}

fn epson_printer(width_mm: u8, width_code: u8) -> Printer {
    fixture_printer(
        "epson_labelworks",
        "LW-Z5000",
        width_mm,
        json!({
            "model": "LW-Z5000", "media_width_mm": width_mm, "media_width_code": width_code,
            "media_type": 0, "media_type_name": "Normal", "status": 0, "error": 0,
            "error_remain": 0, "completed_pages": 0, "printing_page": 0, "job_id": 0,
            "tape_color": 1, "ribbon_color": 10, "is_big_roll": false,
            "receive_buffer_bytes": 4096, "warning_code": 0,
            "raw_fields": {"T8O": 0, "TS": 0, "TO": 0, "TWS": 0}, "warnings": []
        }),
    )
}

#[test]
fn brother_continuous_modes_expose_margin_and_cross_width_bounds() {
    let p950 = brother_printer(1, 12, 0);
    let cap = print_profiles::capabilities(&p950).unwrap();
    let modes = cap["modes"].as_array().unwrap();
    let find_mode = |id: &str| modes.iter().find(|m| m["id"] == id).unwrap();

    let std_mode = find_mode("standard");
    assert_eq!(std_mode["feed_dpi"], 360);
    assert_eq!(std_mode["min_margin_dots"], 14);
    assert_eq!(std_mode["max_margin_dots"], 1800);
    assert_eq!(std_mode["total_max_length_dots"], 14_173);
    assert_eq!(std_mode["tape_width_mm"], 12.0);
    let expected_cross = (12.0 - 150.0 * 25.4 / 360.0) / 2.0;
    assert!((std_mode["cross_min_margin_mm"].as_f64().unwrap() - expected_cross).abs() < 1e-9);

    let hi_mode = find_mode("high_resolution");
    assert_eq!(hi_mode["feed_dpi"], 720);
    assert_eq!(hi_mode["min_margin_dots"], 28);
    assert_eq!(hi_mode["max_margin_dots"], 3600);
    assert_eq!(hi_mode["total_max_length_dots"], 28_346);

    let fast_mode = find_mode("fast");
    assert_eq!(fast_mode["feed_dpi"], 180);
    assert_eq!(fast_mode["min_margin_dots"], 7);
    assert_eq!(fast_mode["max_margin_dots"], 900);
    assert_eq!(fast_mode["total_max_length_dots"], 7_086);

    assert_eq!(cap["fields"]["margin_mm"]["supported"], true);
    assert_eq!(cap["fields"]["margin_mm"]["adjustable"], true);
    assert!(
        (cap["fields"]["margin_mm"]["min"].as_f64().unwrap() - 14.0 * 25.4 / 360.0).abs() < 1e-9
    );
    assert_eq!(cap["fields"]["margin_mm"]["max"], 127.0);
    assert!(
        (cap["fields"]["margin_mm"]["cross_min_mm"].as_f64().unwrap() - expected_cross).abs()
            < 1e-9
    );
}

#[test]
fn brother_tubes_2to1_and_3to1_expose_tube_width_and_margin_bounds() {
    // Brother HS 2:1 (code 12 -> 11.7 mm tube, 132 pins, 28-dot min margin, 7087 total max).
    let hs2 = brother_printer(0x11, 12, 0);
    let hs2_cap = print_profiles::capabilities(&hs2).unwrap();
    let hs2_mode = &hs2_cap["modes"][0];
    assert_eq!(hs2_mode["min_margin_dots"], 28);
    assert_eq!(hs2_mode["total_max_length_dots"], 7_087);
    assert!((hs2_mode["tape_width_mm"].as_f64().unwrap() - f64::from(11.7_f32)).abs() < 1e-6);
    let hs2_cross = (f64::from(11.7_f32) - 132.0 * 25.4 / 360.0) / 2.0;
    assert!((hs2_mode["cross_min_margin_mm"].as_f64().unwrap() - hs2_cross).abs() < 1e-9);
    assert_eq!(hs2_cap["fields"]["margin_mm"]["supported"], true);
    assert_eq!(hs2_cap["fields"]["margin_mm"]["adjustable"], true);
    assert!(
        (hs2_cap["fields"]["margin_mm"]["min"].as_f64().unwrap() - 28.0 * 25.4 / 360.0).abs()
            < 1e-9
    );

    // Brother HS 3:1 (code 5 -> 5.2 mm tube, 40 pins; code 21 -> 21.0 mm tube, 240 pins).
    for (width_code, expected_mm, expected_pins) in [(5_u8, 5.2_f32, 40_u32), (21, 21.0, 240)] {
        let hs3 = brother_printer(0x17, width_code, 0);
        let hs3_cap = print_profiles::capabilities(&hs3).unwrap();
        let hs3_mode = &hs3_cap["modes"][0];
        assert_eq!(hs3_mode["min_margin_dots"], 28);
        assert_eq!(hs3_mode["total_max_length_dots"], 7_087);
        assert!(
            (hs3_mode["tape_width_mm"].as_f64().unwrap() - f64::from(expected_mm)).abs() < 1e-6
        );
        let hs3_cross = (f64::from(expected_mm) - f64::from(expected_pins) * 25.4 / 360.0) / 2.0;
        assert!((hs3_mode["cross_min_margin_mm"].as_f64().unwrap() - hs3_cross).abs() < 1e-9);
        assert_eq!(hs3_cap["fields"]["margin_mm"]["adjustable"], true);
        assert!(
            (hs3_cap["fields"]["margin_mm"]["cross_min_mm"]
                .as_f64()
                .unwrap()
                - hs3_cross)
                .abs()
                < 1e-9
        );
    }
}

#[test]
fn brother_fle_exposes_fixed_length_and_fixed_margin_bounds() {
    let fle = brother_printer(0x13, 21, 45);
    let cap = print_profiles::capabilities(&fle).unwrap();
    let mode = &cap["modes"][0];
    assert_eq!(mode["printable_height_points"], 254);
    assert_eq!(mode["min_length_dots"], 496);
    assert_eq!(mode["max_length_dots"], 496);
    assert_eq!(mode["min_margin_dots"], 70);
    assert_eq!(mode["max_margin_dots"], 70);
    assert_eq!(mode["margin_dots"], 70);
    assert_eq!(mode["total_max_length_dots"], 636);
    assert_eq!(mode["tape_width_mm"], 21.0);

    let expected_fixed = 70.0 * 25.4 / 360.0;
    let expected_cross = (21.0 - 254.0 * 25.4 / 360.0) / 2.0;
    assert!((mode["cross_min_margin_mm"].as_f64().unwrap() - expected_cross).abs() < 1e-9);

    let margin_field = &cap["fields"]["margin_mm"];
    assert_eq!(margin_field["supported"], false);
    assert_eq!(margin_field["adjustable"], false);
    assert!((margin_field["fixed"].as_f64().unwrap() - expected_fixed).abs() < 1e-9);
    assert!((margin_field["cross_min_mm"].as_f64().unwrap() - expected_cross).abs() < 1e-9);
    assert!(
        margin_field["reason"]
            .as_str()
            .unwrap()
            .contains("边距固定")
    );
    assert_eq!(cap["fields"]["mirror"]["supported"], false);
}

fn mono_png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, Rgba([255, 255, 255, 255]));
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

#[test]
fn epson_lw_z5000_exposes_canvas_only_margin_and_cross_width_bounds() {
    let epson = epson_printer(24, 5);
    let cap = print_profiles::capabilities(&epson).unwrap();
    assert!(cap["default_settings"]["margin_mm"].is_null());
    for mode in cap["modes"].as_array().unwrap() {
        assert_eq!(mode["feed_dpi"], 300);
        assert_eq!(mode["margin_dots"], 0);
        assert_eq!(mode["min_margin_dots"], 0);
        assert_eq!(mode["max_margin_dots"], 0);
        assert_eq!(mode["actual_margin_mm"], 0.0);
        assert_eq!(mode["total_max_length_dots"], 11_811);
        assert_eq!(mode["tape_width_mm"], 24.0);
        let expected_cross = (24.0 - 240.0 * 25.4 / 300.0) / 2.0;
        assert!((mode["cross_min_margin_mm"].as_f64().unwrap() - expected_cross).abs() < 1e-9);
    }

    let margin_field = &cap["fields"]["margin_mm"];
    assert_eq!(margin_field["supported"], false);
    assert_eq!(margin_field["adjustable"], false);
    assert!(
        margin_field.get("fixed").is_none(),
        "Epson margin_mm must not carry fixed: {margin_field}"
    );
    assert_eq!(margin_field["min"], 0.0);
    assert_eq!(margin_field["max"], 0.0);
    assert!(margin_field["cross_min_mm"].as_f64().unwrap() > 0.0);
    assert!(margin_field["reason"].as_str().unwrap().contains("余白"));
    assert!(margin_field["note"].as_str().unwrap().contains("余白"));
}

#[test]
fn epson_margin_validation_accepts_null_and_zero_and_rejects_nonzero() {
    let epson = epson_printer(24, 5);
    for allowed in [None, Some(0.0)] {
        let settings = PrintSettings {
            mode: PrintMode::Fast,
            density: Some(0),
            margin_mm: allowed,
            ..Default::default()
        };
        let _ = print_profiles::epson_options("LW-Z5000", &settings).unwrap();
        let prof = print_profiles::profile(&epson, &settings).unwrap();
        assert_eq!(prof.margin_dots, 0);
        assert_eq!(prof.min_margin_dots, 0);
        assert_eq!(prof.max_margin_dots, 0);
        assert_eq!(prof.actual_margin_mm, 0.0);
        let (resolved, resolved_prof) = print_profiles::resolve(&epson, settings.clone()).unwrap();
        assert_eq!(resolved.margin_mm, None);
        assert_eq!(resolved_prof.margin_dots, 0);
        assert_eq!(resolved_prof.actual_margin_mm, 0.0);
        print_profiles::validate_media(&epson, &settings).unwrap();
    }

    for rejected in [0.01, 1.0, 5.0] {
        let settings = PrintSettings {
            mode: PrintMode::Fast,
            density: Some(0),
            margin_mm: Some(rejected),
            ..Default::default()
        };
        let err = print_profiles::epson_options("LW-Z5000", &settings)
            .unwrap_err()
            .to_string();
        assert!(err.contains("余白") && err.contains("布局"), "{err}");
        assert!(print_profiles::profile(&epson, &settings).is_err());
        assert!(print_profiles::resolve(&epson, settings.clone()).is_err());
        assert!(print_profiles::validate_media(&epson, &settings).is_err());
    }
}

#[test]
fn epson_automation_clears_legacy_nonzero_margin_across_sources() {
    let epson = epson_printer(24, 5);
    let legacy = PrintSettings {
        mode: PrintMode::Fast,
        density: Some(0),
        margin_mm: Some(5.0),
        expected_media_type: Some(0),
        ..Default::default()
    };

    for source in ["device", "last_used", "current"] {
        let out =
            print_automation::configure(&epson, source, Some(legacy.clone()), Some(legacy.clone()))
                .unwrap();
        assert_eq!(out["apply_allowed"], true, "{source}: {out}");
        let proposed: PrintSettings =
            serde_json::from_value(out["proposed_settings"].clone()).unwrap();
        assert_eq!(proposed.margin_mm, None, "{source}: {out}");
        let margin_change = out["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["field"] == "margin_mm")
            .unwrap_or_else(|| panic!("{source} should record margin_mm change: {out}"));
        assert_eq!(margin_change["from"], 5.0);
        assert!(margin_change["to"].is_null());
        assert!(margin_change["reason"].as_str().unwrap().contains("余白"));
        if source == "last_used" {
            assert!(out["warnings"].to_string().contains("余白已清除"));
        }
        print_profiles::validate_media(&epson, &proposed).unwrap();
    }

    // Even when `current` is None, `last_used` carrying a historic 5 mm margin repairs cleanly.
    let from_last = print_automation::configure(&epson, "last_used", None, Some(legacy)).unwrap();
    assert_eq!(from_last["apply_allowed"], true, "{from_last}");
    assert!(from_last["proposed_settings"]["margin_mm"].is_null());
}

#[test]
fn frozen_queued_epson_job_with_nonzero_margin_fails_preflight_without_mutation() {
    let epson = epson_printer(24, 5);
    let payload = native_payload::pack(&[mono_png(591, 240)]).unwrap();
    let media_signature = print_profiles::media_signature(&epson).unwrap();
    let make_job = |margin_mm: Option<f64>| Job {
        id: "frozen-epson-job".into(),
        printer_id: epson.id.clone(),
        name: "Frozen Epson".into(),
        document_format: native_payload::MIME.into(),
        copies: 1,
        status: "queued".into(),
        created_at: 1,
        updated_at: 1,
        remote_job_id: None,
        detail: None,
        payload_sha256: "synthetic".into(),
        payload_bytes: payload.len(),
        target_fingerprint: epson.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings: PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                margin_mm,
                expected_media_type: Some(0),
                ..Default::default()
            },
            source_pages: 1,
            output_pages: 1,
            codec_version: 1,
            media_signature: media_signature.clone(),
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority: 50,
        queue_order: 1,
        batch_id: None,
    };

    let bad_job = make_job(Some(5.0));
    let err = native_api::validate_queued(&epson, &bad_job, &payload)
        .unwrap_err()
        .to_string();
    assert!(err.contains("余白") && err.contains("布局"), "{err}");
    assert_eq!(
        bad_job.native.as_ref().unwrap().settings.margin_mm,
        Some(5.0)
    );

    native_api::validate_queued(&epson, &make_job(None), &payload).unwrap();
    native_api::validate_queued(&epson, &make_job(Some(0.0)), &payload).unwrap();
}
