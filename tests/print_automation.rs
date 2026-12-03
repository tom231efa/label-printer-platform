use label_printer_platform::{
    model::{Printer, PrinterInput},
    print_automation::configure,
    print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
};
use serde_json::{Value, json};

#[path = "print_automation_cases/brother_special_media.rs"]
mod brother_special_media;

fn printer(adapter: &str, width: u8, capabilities: Value) -> Printer {
    Printer {
        id: "automation-fixture".into(),
        config: PrinterInput {
            name: "Synthetic automation device".into(),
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
fn brother(kind: u8) -> Printer {
    printer(
        "brother_raster",
        12,
        json!({"model_code":112,"media_width_mm":12,"media_type":kind,
        "error_1":0,"error_2":0,"state_type":0,"phase_type":0,"extended_error":0,
        "country_code":48,"battery_level":4,"media_width_code":12,"media_length_mm":0,
        "mode":0,"phase_number":0,"notification_number":0,"tape_color":1,"text_color":8,
        "raw_status_hex":"synthetic-status"}),
    )
}
fn epson(kind: u8, tape_options: u8) -> Printer {
    printer(
        "epson_labelworks",
        12,
        json!({"model":"LW-Z5000","media_width_mm":12,"media_width_code":3,
        "media_type":kind,"media_type_name":"Synthetic","status":0,"error":0,"error_remain":0,
        "completed_pages":0,"printing_page":0,"job_id":0,"tape_color":1,"ribbon_color":10,
        "is_big_roll":false,"receive_buffer_bytes":4096,"warning_code":0,
        "raw_fields":{"T8O":tape_options,"TS":0,"TO":0,"TWS":0},"warnings":[]}),
    )
}
fn settings(result: &Value) -> PrintSettings {
    serde_json::from_value(result["proposed_settings"].clone()).unwrap()
}
fn change<'a>(result: &'a Value, field: &str) -> &'a Value {
    result["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["field"] == field)
        .unwrap_or_else(|| panic!("missing change reason for {field}: {result}"))
}

#[test]
fn content_rules_use_original_editor_precedence_and_remain_reviewable() {
    use label_printer_platform::print_configuration::{ContentHints, proposal};
    let p = epson(0, 0);
    let current = PrintSettings {
        mode: PrintMode::Fast,
        density: Some(0),
        ..Default::default()
    };
    let original = current.clone();
    let images = ContentHints {
        bitmap_images: 1,
        limited_barcodes: 1,
        ..Default::default()
    };
    let result = proposal(&p, "current", Some(current.clone()), None, &images).unwrap();
    assert_eq!(settings(&result).mode, PrintMode::Slow);
    assert_eq!(change(&result, "mode")["from"], "fast");
    assert!(
        change(&result, "mode")["reason"]
            .as_str()
            .unwrap()
            .contains("已改低速")
    );
    assert_eq!(current, original);
    let bars = ContentHints {
        limited_barcodes: 1,
        ..Default::default()
    };
    let result = proposal(&p, "current", Some(current.clone()), None, &bars).unwrap();
    assert_eq!(settings(&result).mode, PrintMode::Medium);
    let slow = PrintSettings {
        mode: PrintMode::Slow,
        ..current.clone()
    };
    assert_eq!(
        settings(&proposal(&p, "current", Some(slow), None, &bars).unwrap()).mode,
        PrintMode::Slow
    );
    let fills = ContentHints {
        solid_fills: 1,
        ..Default::default()
    };
    assert_eq!(
        settings(&proposal(&p, "current", Some(current), None, &fills).unwrap()).mode,
        PrintMode::Slow
    );
    let empty = ContentHints::default();
    assert_eq!(
        settings(&proposal(&p, "device", None, None, &empty).unwrap()).mode,
        PrintMode::Fast
    );
    assert!(
        proposal(
            &p,
            "device",
            None,
            None,
            &ContentHints {
                bitmap_images: 201,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(
        settings(&proposal(&brother(1), "device", None, None, &images).unwrap()).mode,
        PrintMode::Standard
    );
}

#[test]
fn driver_default_is_actual_initial_preset_and_every_change_has_provenance() {
    let p = brother(1);
    let before = serde_json::to_value(&p).unwrap();
    let current = PrintSettings {
        mode: PrintMode::Fast,
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(7),
        half_cut: false,
        chain_print: true,
        mirror: true,
        margin_mm: Some(5.0),
        reverse_order: true,
        acknowledge_media_recommendations: true,
        ..Default::default()
    };
    let out = configure(&p, "driver_default", Some(current), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true);
    assert_eq!(proposed.mode, PrintMode::Standard);
    assert_eq!(proposed.cut_mode, CutMode::EachLabel);
    assert_eq!(proposed.cut_every_n, None);
    assert!(proposed.half_cut);
    assert!(!proposed.chain_print);
    assert!(!proposed.mirror);
    assert!(!proposed.acknowledge_media_recommendations);
    assert!(!proposed.reverse_order);
    assert_eq!(proposed.expected_media_type, Some(1));
    assert_eq!(change(&out, "mode")["from"], "fast");
    assert_eq!(change(&out, "mode")["to"], "standard");
    assert!(
        change(&out, "half_cut")["evidence"]
            .as_str()
            .unwrap()
            .contains("默认设置")
    );
    for row in out["changes"].as_array().unwrap() {
        assert_ne!(row["from"], row["to"]);
        assert!(!row["reason"].as_str().unwrap().is_empty());
        assert!(!row["evidence"].as_str().unwrap().is_empty());
    }
    assert_eq!(serde_json::to_value(p).unwrap(), before); // No printer mutation.
    assert!(
        !out["warnings"]
            .to_string()
            .contains("不是已读取的Windows当前设置")
    );
}

#[test]
fn current_compatible_intent_is_preserved_and_ac_never_selects_high_speed() {
    let p = brother(1);
    let current = PrintSettings {
        mode: PrintMode::HighQuality,
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(3),
        mirror: true,
        reverse_order: true,
        collate: true,
        expected_media_type: Some(1),
        margin_mm: Some(1.3),
        acknowledge_media_recommendations: true,
        ..Default::default()
    };
    let out = configure(&p, "current", Some(current), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true);
    assert_eq!(proposed.mode, PrintMode::HighQuality);
    assert_eq!(proposed.cut_mode, CutMode::EveryN);
    assert_eq!(proposed.cut_every_n, Some(3));
    assert!(proposed.mirror && proposed.reverse_order && proposed.collate);
    assert!(!proposed.acknowledge_media_recommendations);
    let default = configure(&p, "device", None, None).unwrap();
    assert_eq!(settings(&default).mode, PrintMode::Standard);
    let repeat = configure(&p, "current", Some(proposed), None).unwrap();
    assert!(repeat["changes"].as_array().unwrap().is_empty());
}

#[test]
fn material_switch_rechecks_last_used_and_special_rules_override_driver_half_cut() {
    for kind in [4, 21] {
        let p = brother(kind);
        let old = PrintSettings {
            mode: PrintMode::HighResolution,
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(2),
            half_cut: true,
            chain_print: true,
            expected_media_type: Some(1),
            margin_mm: Some(1.0),
            ..Default::default()
        };
        for source in ["last_used", "driver_default"] {
            let out = configure(&p, source, Some(old.clone()), Some(old.clone())).unwrap();
            let proposed = settings(&out);
            assert_eq!(out["apply_allowed"], true, "{out}");
            assert_eq!(proposed.expected_media_type, Some(kind));
            assert_eq!(proposed.mode, PrintMode::Standard);
            assert_eq!(proposed.cut_mode, CutMode::None);
            assert_eq!(proposed.cut_every_n, None);
            assert!(proposed.special_tape_no_cut);
            assert!(!proposed.half_cut && !proposed.chain_print);
            assert!(
                change(&out, "cut_mode")["reason"]
                    .as_str()
                    .unwrap()
                    .contains("禁用切刀")
            );
            assert_eq!(change(&out, "expected_media_type")["from"], 1);
            print_profiles::validate_media(&p, &proposed).unwrap();
        }
    }
}

#[test]
fn no_cut_and_chain_conflicts_are_corrected_before_shape_validation() {
    let p = brother(1);
    let messy = PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: CutMode::AfterJob,
        cut_every_n: Some(2),
        chain_print: true,
        half_cut: true,
        ..Default::default()
    };
    let out = configure(&p, "current", Some(messy), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert_eq!(proposed.cut_every_n, None);
    assert!(proposed.chain_print);
    assert!(proposed.half_cut);
    assert!(!proposed.special_tape_no_cut); // Keep the documented chain/half-cut strip intent.
    let explicit = PrintSettings {
        mode: PrintMode::Standard,
        special_tape_no_cut: true,
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(9),
        half_cut: true,
        chain_print: true,
        ..Default::default()
    };
    let out = configure(&p, "current", Some(explicit), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true);
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert!(!proposed.half_cut && !proposed.chain_print);
    assert!(proposed.special_tape_no_cut);
    assert!(
        configure(
            &p,
            "current",
            Some(PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::EveryN,
                cut_every_n: None,
                ..Default::default()
            }),
            None
        )
        .unwrap()["apply_allowed"]
            == false
    );
}

#[test]
fn non_laminated_drops_half_cut_without_increasing_full_cut_frequency() {
    let p = brother(3);
    let out = configure(
        &p,
        "current",
        Some(PrintSettings {
            mode: PrintMode::Standard,
            half_cut: true,
            cut_mode: CutMode::AfterJob,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true);
    assert!(!proposed.half_cut);
    assert_eq!(proposed.cut_mode, CutMode::AfterJob);
    assert!(
        change(&out, "half_cut")["reason"]
            .as_str()
            .unwrap()
            .contains("非覆膜")
    );
}

#[test]
fn epson_device_source_applies_recommendations_but_current_source_does_not() {
    let p = epson(0, 2 | 4 | 8);
    let current = PrintSettings {
        mode: PrintMode::Fast,
        density: Some(-2),
        mirror: false,
        cut_mode: CutMode::AfterJob,
        acknowledge_media_recommendations: true,
        ..Default::default()
    };
    let kept = configure(&p, "current", Some(current.clone()), None).unwrap();
    let proposed = settings(&kept);
    assert_eq!(kept["apply_allowed"], true, "{kept}");
    assert_eq!(proposed.mode, PrintMode::Fast);
    assert_eq!(proposed.density, Some(-2));
    assert!(!proposed.mirror);
    assert!(!proposed.acknowledge_media_recommendations);
    assert!(kept["warnings"].to_string().contains("与耗材要求不同"));
    let device = configure(&p, "device", Some(current), None).unwrap();
    let proposed = settings(&device);
    assert_eq!(device["apply_allowed"], true, "{device}");
    assert_eq!(proposed.mode, PrintMode::Slow);
    assert_eq!(proposed.density, Some(3));
    assert!(proposed.mirror);
    assert_eq!(proposed.cut_mode, CutMode::EachLabel); // Device source is its own seed, not current.
    assert_eq!(change(&device, "density")["from"], -2);
    assert_eq!(change(&device, "density")["to"], 3);
    print_profiles::validate_media(&p, &proposed).unwrap();
}

#[test]
fn epson_hard_cutter_prohibitions_cannot_be_carried_over_by_ack_or_last_used() {
    let p = epson(150, 16 | 32);
    let old = PrintSettings {
        mode: PrintMode::Slow,
        density: Some(1),
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(2),
        half_cut: true,
        half_cut_continuous: true,
        acknowledge_media_recommendations: true,
        expected_media_type: Some(0),
        ..Default::default()
    };
    let out = configure(&p, "last_used", Some(old.clone()), Some(old)).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.expected_media_type, Some(150));
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert_eq!(proposed.cut_every_n, None);
    assert!(
        !proposed.half_cut
            && !proposed.half_cut_continuous
            && !proposed.acknowledge_media_recommendations
    );
    assert_eq!(proposed.mode, PrintMode::Slow);
    assert_eq!(proposed.density, Some(1));
    print_profiles::validate_media(&p, &proposed).unwrap();
}

#[test]
fn unknown_materials_and_unverified_windows_defaults_are_not_ordinary_tape() {
    // 0x77 unknown, 0x16 SL (closed), 0x17 at width 12 (not a valid HS 3:1 width).
    for p in [
        brother(0x77),
        brother(0x16),
        brother(0x17),
        epson(0x77, 0),
        epson(0, 0x80),
    ] {
        let out = configure(&p, "device", None, None).unwrap();
        assert_eq!(out["apply_allowed"], false, "{out}");
        assert!(!out["unresolved"].as_array().unwrap().is_empty());
    }
    assert!(
        configure(&epson(0, 0), "driver_default", None, None)
            .unwrap_err()
            .to_string()
            .contains("无默认设置")
    );
    assert!(configure(&brother(1), "last_used", None, None).is_err());
    assert!(configure(&brother(1), "current", None, None).is_err());
    assert!(configure(&brother(1), "invented_source", None, None).is_err());
}

#[test]
fn web_only_state_requires_manual_material_and_preserves_unknown_pattern_fields() {
    let p = printer(
        "brother_raster",
        12,
        json!({"source":"brother_web","model_name":"PT-P950NW",
        "device_status":"READY","command_mode":"P-touch Template","width_mm":12.0}),
    );
    assert_eq!(
        configure(&p, "device", None, None).unwrap()["apply_allowed"],
        false
    );
    assert_eq!(
        configure(&p, "driver_default", None, None).unwrap()["apply_allowed"],
        false
    );
    let manual = PrintSettings {
        mode: PrintMode::Standard,
        expected_media_type: Some(21),
        ..Default::default()
    };
    let out = configure(&p, "current", Some(manual), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert!(proposed.special_tape_no_cut);
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert!(!out["unresolved"].to_string().contains("Hello Kitty"));
    assert!(out["unresolved"].to_string().contains("耗材状态不完整"));
}

#[test]
fn current_material_selection_mismatch_remains_explicit_and_busy_does_not_block_editing() {
    let p = brother(1);
    let chosen = PrintSettings {
        mode: PrintMode::Standard,
        expected_media_type: Some(21),
        ..Default::default()
    };
    let out = configure(&p, "current", Some(chosen), None).unwrap();
    assert_eq!(out["apply_allowed"], false);
    assert_eq!(settings(&out).expected_media_type, Some(21));
    assert!(out["unresolved"].to_string().contains("所选耗材与装载不符"));
    let mut busy = brother(1);
    busy.capabilities["phase_type"] = json!(1);
    busy.capabilities["phase_number"] = json!(1);
    let out = configure(&busy, "device", None, None).unwrap();
    assert_eq!(out["apply_allowed"], true);
    assert!(out["warnings"].to_string().contains("未就绪"));
    let mut battery = brother(1);
    battery.capabilities["battery_level"] = json!(0);
    let out = configure(
        &battery,
        "current",
        Some(PrintSettings {
            mode: PrintMode::HighResolution,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(settings(&out).mode, PrintMode::Standard);
    assert!(change(&out, "mode")["reason"].to_string().contains("交流"));
}

#[test]
fn epson_half_cut_error_detection_is_distinct_from_continuous_half_cut() {
    let current = PrintSettings {
        mode: PrintMode::Standard,
        half_cut_error_detection: true,
        ..Default::default()
    };
    for source in ["current", "driver_default"] {
        let out = configure(&brother(1), source, Some(current.clone()), None).unwrap();
        assert_eq!(out["apply_allowed"], true);
        assert!(!settings(&out).half_cut_error_detection);
        assert!(
            change(&out, "half_cut_error_detection")["reason"]
                .to_string()
                .contains("Brother 不支持")
        );
    }
    let current = PrintSettings {
        mode: PrintMode::Fast,
        half_cut_error_detection: true,
        half_cut: false,
        half_cut_continuous: false,
        ..Default::default()
    };
    let out = configure(&epson(0, 0), "current", Some(current), None).unwrap();
    assert_eq!(out["apply_allowed"], true);
    assert!(settings(&out).half_cut_error_detection);
    assert!(!settings(&out).half_cut_continuous);
}

#[test]
fn manual_web_material_cannot_bypass_known_special_width_limits() {
    let p = printer(
        "brother_raster",
        24,
        json!({"source":"brother_web","model_name":"PT-P950NW",
        "device_status":"READY","command_mode":"P-touch Template","width_mm":24.0}),
    );
    let out = configure(
        &p,
        "current",
        Some(PrintSettings {
            mode: PrintMode::Standard,
            expected_media_type: Some(4),
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(out["apply_allowed"], false);
    assert!(out["unresolved"].to_string().contains("与配置带宽不符"));
}

#[test]
fn legal_shape_small_margin_is_raised_to_known_minimum_but_invalid_density_is_not_guessed() {
    for mode in [
        PrintMode::Standard,
        PrintMode::Fast,
        PrintMode::HighResolution,
    ] {
        let out = configure(
            &brother(1),
            "current",
            Some(PrintSettings {
                mode,
                margin_mm: Some(0.1),
                ..Default::default()
            }),
            None,
        )
        .unwrap();
        assert_eq!(out["apply_allowed"], true, "{out}");
        assert!((settings(&out).margin_mm.unwrap() - 14.0 * 25.4 / 360.0).abs() < 1e-12);
        assert!(
            change(&out, "margin_mm")["reason"]
                .to_string()
                .contains("低于设备下限")
        );
    }
    let out = configure(
        &epson(0, 0),
        "current",
        Some(PrintSettings {
            mode: PrintMode::Fast,
            density: Some(99),
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(out["apply_allowed"], false);
    assert_eq!(settings(&out).density, Some(99));
}

#[test]
fn epson_drop_stop_and_36mm_to_0x80_rules_generate_clear_repair_proposals() {
    // Brother drops drop_stop.
    let out = configure(
        &brother(1),
        "current",
        Some(PrintSettings {
            mode: PrintMode::Standard,
            drop_stop: true,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert_eq!(out["apply_allowed"], true);
    assert!(!settings(&out).drop_stop);
    assert!(
        change(&out, "drop_stop")["reason"]
            .as_str()
            .unwrap()
            .contains("Brother 不支持")
    );

    // Epson keeps drop_stop on EachLabel + !half_cut, clears it on AfterJob / half_cut / TWS=1.
    let valid = PrintSettings {
        mode: PrintMode::Fast,
        cut_mode: CutMode::EachLabel,
        half_cut: false,
        drop_stop: true,
        ..Default::default()
    };
    let kept = configure(&epson(0, 0), "current", Some(valid.clone()), None).unwrap();
    assert_eq!(kept["apply_allowed"], true);
    assert!(settings(&kept).drop_stop);

    for bad in [
        PrintSettings {
            cut_mode: CutMode::AfterJob,
            ..valid.clone()
        },
        PrintSettings {
            half_cut: true,
            ..valid.clone()
        },
    ] {
        let fixed = configure(&epson(0, 0), "current", Some(bad), None).unwrap();
        assert_eq!(fixed["apply_allowed"], true);
        assert!(!settings(&fixed).drop_stop);
        assert!(
            change(&fixed, "drop_stop")["reason"]
                .as_str()
                .unwrap()
                .contains("仅限全切")
        );
    }

    let mut winder = epson(0, 0);
    winder.capabilities["raw_fields"]["TWS"] = json!(1);
    let winder_out = configure(&winder, "current", Some(valid), None).unwrap();
    assert!(!settings(&winder_out).drop_stop);
    assert!(
        change(&winder_out, "drop_stop")["reason"]
            .as_str()
            .unwrap()
            .contains("复卷机")
    );

    // 36 mm tape with TO bit 0x80 proposes turning off half_cut with the 36 mm rule.
    let mut wide = epson(0, 0);
    wide.config.media_width_mm = Some(36);
    wide.capabilities["media_width_mm"] = json!(36);
    wide.capabilities["media_width_code"] = json!(6);
    wide.capabilities["raw_fields"]["TO"] = json!(0x80);
    let wide_out = configure(
        &wide,
        "current",
        Some(PrintSettings {
            mode: PrintMode::Fast,
            half_cut: true,
            half_cut_continuous: true,
            ..Default::default()
        }),
        None,
    )
    .unwrap();
    assert!(!settings(&wide_out).half_cut);
    assert!(!settings(&wide_out).half_cut_continuous);
    assert!(
        change(&wide_out, "half_cut")["reason"]
            .as_str()
            .unwrap()
            .contains("36 mm 标签带不支持半切")
    );
}

#[test]
fn heat_shrink_3_to_1_and_fle_generate_valid_repair_and_driver_proposals() {
    // HS 3:1 (width 11 -> 11.2 mm): repairs cuts/mode/margin to conservative no-cut + 28-dot floor.
    let mut hs3 = brother(0x17);
    hs3.config.media_width_mm = Some(11);
    hs3.capabilities["media_width_mm"] = json!(11);
    hs3.capabilities["media_width_code"] = json!(11);
    let messy = PrintSettings {
        mode: PrintMode::HighResolution,
        cut_mode: CutMode::EveryN,
        cut_every_n: Some(2),
        half_cut: true,
        chain_print: true,
        margin_mm: Some(1.0),
        expected_media_type: Some(0x17),
        ..Default::default()
    };
    for source in ["current", "driver_default"] {
        let out = configure(&hs3, source, Some(messy.clone()), None).unwrap();
        let proposed = settings(&out);
        assert_eq!(out["apply_allowed"], true, "{out}");
        assert_eq!(proposed.expected_media_type, Some(0x17));
        assert_eq!(proposed.mode, PrintMode::Standard);
        assert_eq!(proposed.cut_mode, CutMode::None);
        assert_eq!(proposed.cut_every_n, None);
        assert!(proposed.special_tape_no_cut);
        assert!(!proposed.half_cut && !proposed.chain_print);
        assert!((proposed.margin_mm.unwrap() - 28.0 * 25.4 / 360.0).abs() < 1e-12);
        print_profiles::validate_media(&hs3, &proposed).unwrap();
    }

    // FLe 21 × 45 mm: repairs to standard mode, auto-cut each label, fixed 70-dot margin, no mirror.
    let mut fle = brother(0x13);
    fle.config.media_width_mm = Some(21);
    fle.capabilities["media_width_mm"] = json!(21);
    fle.capabilities["media_width_code"] = json!(21);
    fle.capabilities["media_length_mm"] = json!(45);
    let messy_fle = PrintSettings {
        mode: PrintMode::HighQuality,
        cut_mode: CutMode::AfterJob,
        half_cut: true,
        chain_print: true,
        special_tape_no_cut: true,
        mirror: true,
        margin_mm: Some(1.0),
        expected_media_type: Some(0x13),
        ..Default::default()
    };
    for source in ["current", "driver_default", "device"] {
        let out = configure(&fle, source, Some(messy_fle.clone()), None).unwrap();
        let proposed = settings(&out);
        assert_eq!(out["apply_allowed"], true, "{source}: {out}");
        assert_eq!(proposed.expected_media_type, Some(0x13));
        assert_eq!(proposed.mode, PrintMode::Standard);
        assert_eq!(proposed.cut_mode, CutMode::EachLabel);
        assert_eq!(proposed.cut_every_n, None);
        assert!(
            !proposed.half_cut
                && !proposed.chain_print
                && !proposed.special_tape_no_cut
                && !proposed.mirror
        );
        assert!((proposed.margin_mm.unwrap() - 70.0 * 25.4 / 360.0).abs() < 1e-12);
        print_profiles::validate_media(&fle, &proposed).unwrap();
    }

    // Wrong FLe length or other series (PT-D800W) stay blocked.
    let mut bad_len = fle.clone();
    bad_len.capabilities["media_length_mm"] = json!(44);
    assert_eq!(
        configure(&bad_len, "device", None, None).unwrap()["apply_allowed"],
        false
    );
    let mut e800t = hs3.clone();
    e800t.config.model = "PT-E800T".into();
    e800t.capabilities["model_code"] = json!(0x6b);
    assert_eq!(
        configure(&e800t, "device", None, None).unwrap()["apply_allowed"],
        true
    );
    let mut p910bt = hs3.clone();
    p910bt.config.model = "PT-P910BT".into();
    p910bt.capabilities["model_code"] = json!(0x78);
    assert_eq!(
        configure(&p910bt, "device", None, None).unwrap()["apply_allowed"],
        false
    );
}
