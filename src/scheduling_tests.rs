use super::*;
use crate::{
    model::PrinterInput,
    print_settings::{CutMode, PrintMode, PrintSettings},
};
use serde_json::{Value, json};

const NOW: i64 = 1_700_000_000;

fn make_printer(id: &str, adapter: &str, model: &str, width: u8, capabilities: Value) -> Printer {
    Printer {
        id: id.into(),
        config: PrinterInput {
            name: id.into(),
            manufacturer: if adapter == "brother_raster" {
                "Brother".into()
            } else {
                "Epson".into()
            },
            model: model.into(),
            location: String::new(),
            adapter: adapter.into(),
            endpoint: format!("tcp://127.0.0.1:{}", 19000 + id.len()),
            web_url: None,
            media_width_mm: Some(width),
            enabled: true,
        },
        capabilities,
        status: "ready".into(),
        last_seen: Some(NOW - 5),
        last_error: None,
        created_at: NOW - 100,
    }
}

fn brother_cap(model_code: u8, width: u8, kind: u8, tape_color: u8, text_color: u8) -> Value {
    json!({
        "model_code": model_code, "media_width_mm": width, "media_type": kind,
        "error_1": 0, "error_2": 0, "state_type": 0, "phase_type": 0,
        "extended_error": 0, "country_code": 48, "battery_level": 4,
        "media_width_code": width, "media_length_mm": 0, "mode": 0,
        "phase_number": 0, "notification_number": 0,
        "tape_color": tape_color, "text_color": text_color,
        "raw_status_hex": "synthetic-scheduling-frame"
    })
}

fn epson_cap(model: &str, width: u8, kind: u8, t8s: Option<u8>, t8o: u8) -> Value {
    let width_code = match width {
        4 => 11,
        6 => 1,
        9 => 2,
        12 => 3,
        18 => 4,
        24 => 5,
        36 => 6,
        50 => 7,
        _ => 0,
    };
    let mut raw = json!({"TO": 0, "TS": 0, "T8O": t8o, "T8T": 0, "T8B": 0, "TWS": 0, "BR": 0});
    if let Some(shade) = t8s {
        raw["T8S"] = json!(shade);
    }
    json!({
        "model": model, "media_width_mm": width, "media_width_code": width_code,
        "media_type": kind, "media_type_name": if kind == 146 { "Ribbon" } else { "Normal" },
        "status": 0, "error": 0, "error_remain": 0, "completed_pages": 0,
        "printing_page": 0, "job_id": 0, "tape_color": 1, "ribbon_color": 10,
        "is_big_roll": false, "receive_buffer_bytes": 4096, "warning_code": 0,
        "raw_fields": raw, "warnings": []
    })
}

fn brother_settings() -> PrintSettings {
    PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: CutMode::EachLabel,
        expected_media_type: Some(1),
        ..Default::default()
    }
}

fn epson_settings() -> PrintSettings {
    PrintSettings {
        mode: PrintMode::Fast,
        density: Some(0),
        cut_mode: CutMode::EachLabel,
        expected_media_type: Some(0),
        ..Default::default()
    }
}

fn eval(
    reference: &Printer,
    settings: &PrintSettings,
    printers: &[Printer],
    strategy: SchedulingStrategy,
) -> PoolPlan {
    let sig = print_profiles::media_signature(reference)
        .unwrap()
        .unwrap_or_default();
    evaluate(EvaluationInput {
        reference,
        settings,
        confirmed_signature: &sig,
        printers,
        loads: &BTreeMap::new(),
        frozen: None,
        strategy,
        at: NOW,
    })
    .unwrap()
}

#[test]
fn strict_strategy_requires_same_model_and_identical_media_signature() {
    let p950 = make_printer(
        "p950",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 1, 8),
    );
    let p900 = make_printer(
        "p900",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 1, 1, 8),
    );
    let non_laminated = make_printer(
        "p950-nonlam",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 3, 1, 8),
    );
    let matte_white = make_printer(
        "p950-matte",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 32, 8),
    );
    let plan = eval(
        &p950,
        &brother_settings(),
        &[
            p950.clone(),
            p900.clone(),
            non_laminated.clone(),
            matte_white.clone(),
        ],
        SchedulingStrategy::ModelAndMedia,
    );
    assert_eq!(plan.strategy, SchedulingStrategy::ModelAndMedia);
    assert_eq!(plan.targets.len(), 1);
    assert_eq!(plan.targets[0].printer_id, "p950");
    assert!(
        !plan
            .candidates
            .iter()
            .find(|c| c.printer_id == "p900")
            .unwrap()
            .eligible
    );
    assert!(
        !plan
            .candidates
            .iter()
            .find(|c| c.printer_id == "p950-nonlam")
            .unwrap()
            .eligible
    );
    assert!(
        !plan
            .candidates
            .iter()
            .find(|c| c.printer_id == "p950-matte")
            .unwrap()
            .eligible
    );
}

#[test]
fn loose_strategy_accepts_different_model_and_media_signature_when_width_color_and_profile_match() {
    let p950 = make_printer(
        "p950",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 1, 8),
    );
    let p900 = make_printer(
        "p900",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 3, 1, 8),
    );
    let d800 = make_printer(
        "d800",
        "brother_raster",
        "PT-D800W",
        12,
        brother_cap(0x6E, 12, 1, 32, 8),
    );
    let plan = eval(
        &p950,
        &brother_settings(),
        &[p950.clone(), p900.clone(), d800.clone()],
        SchedulingStrategy::WidthAndColor,
    );
    assert_eq!(plan.strategy, SchedulingStrategy::WidthAndColor);
    assert_eq!(plan.targets.len(), 3);
    assert!(plan.candidates.iter().all(|c| c.eligible));
    // Each target keeps its own frozen media signature.
    let p950_sig = print_profiles::media_signature(&p950).unwrap().unwrap();
    let p900_sig = print_profiles::media_signature(&p900).unwrap().unwrap();
    assert_ne!(p950_sig, p900_sig);
    assert_eq!(
        plan.targets
            .iter()
            .find(|t| t.printer_id == "p900")
            .unwrap()
            .media_signature,
        p900_sig
    );

    // Epson LW-Z5000 <-> LW-Z5010 share 300 dpi raster profile and match normalized White/Black.
    let z5000 = make_printer(
        "z5000",
        "epson_labelworks",
        "LW-Z5000",
        24,
        epson_cap("LW-Z5000", 24, 0, Some(9), 0),
    );
    let z5010 = make_printer(
        "z5010",
        "epson_labelworks",
        "LW-Z5010",
        24,
        epson_cap("LW-Z5010", 24, 0, Some(0x67), 0),
    );
    let epson_plan = eval(
        &z5000,
        &epson_settings(),
        &[z5000.clone(), z5010.clone()],
        SchedulingStrategy::WidthAndColor,
    );
    assert_eq!(epson_plan.targets.len(), 2);
}

#[test]
fn loose_strategy_rejects_unknown_colors_width_mismatch_and_incompatible_raster_profiles() {
    let p950 = make_printer(
        "p950",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 1, 8),
    );
    let p750_180dpi = make_printer(
        "p750",
        "brother_raster",
        "PT-P750W",
        12,
        brother_cap(0x68, 12, 1, 1, 8),
    );
    let epson_300dpi = make_printer(
        "z5000",
        "epson_labelworks",
        "LW-Z5000",
        12,
        epson_cap("LW-Z5000", 12, 0, Some(9), 0),
    );
    let wide_24 = make_printer(
        "p900-24",
        "brother_raster",
        "PT-P900W",
        24,
        brother_cap(0x6F, 24, 1, 1, 8),
    );
    let yellow = make_printer(
        "p900-yellow",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 1, 6, 8),
    );
    let unknown_color = make_printer(
        "p900-unknown",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 1, 2, 8),
    );
    let epson_no_color = make_printer(
        "lw1000p",
        "epson_labelworks",
        "LW-1000P",
        12,
        epson_cap("LW-1000P", 12, 0, None, 0),
    );
    let plan = eval(
        &p950,
        &brother_settings(),
        &[
            p950.clone(),
            p750_180dpi,
            epson_300dpi,
            wide_24,
            yellow,
            unknown_color,
            epson_no_color,
        ],
        SchedulingStrategy::WidthAndColor,
    );
    assert_eq!(plan.targets.len(), 1);
    assert_eq!(plan.targets[0].printer_id, "p950");

    let reasons_of = |id: &str| {
        let c = plan.candidates.iter().find(|c| c.printer_id == id).unwrap();
        assert!(!c.eligible, "{id} should be ineligible");
        c.reasons.clone()
    };
    assert!(reasons_of("p750").contains(&"分辨率不同".to_owned()));
    assert!(reasons_of("z5000").contains(&"分辨率不同".to_owned()));
    assert!(reasons_of("p900-24").contains(&"标签带宽不同".to_owned()));
    assert!(reasons_of("p900-yellow").contains(&"颜色不同".to_owned()));
    assert!(reasons_of("p900-unknown").contains(&"颜色未知".to_owned()));
    let lw1000p = reasons_of("lw1000p");
    assert!(lw1000p.contains(&"颜色未知".to_owned()));
    assert!(lw1000p.contains(&"可打印高度不同".to_owned()));

    // Reference with unknown colour cannot use loose strategy at all.
    let ref_unknown = make_printer(
        "ref-unknown",
        "epson_labelworks",
        "LW-Z5000",
        12,
        epson_cap("LW-Z5000", 12, 0, Some(0x19), 0),
    );
    let unknown_plan = eval(
        &ref_unknown,
        &epson_settings(),
        std::slice::from_ref(&ref_unknown),
        SchedulingStrategy::WidthAndColor,
    );
    assert!(unknown_plan.targets.is_empty());
    assert!(unknown_plan.selected_printer_id.is_none());
    assert!(
        unknown_plan.candidates[0]
            .reasons
            .contains(&"基准耗材颜色未知".to_owned())
    );
}

#[test]
fn loose_strategy_keeps_cutter_prohibitions_and_half_cut_safety_rules() {
    let p950 = make_printer(
        "p950",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 1, 8),
    );
    // Candidate has satin ribbon (0x15) in same 12 mm white/black; auto-cut must be rejected!
    let ribbon = make_printer(
        "p900-ribbon",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 0x15, 1, 8),
    );
    let plan = eval(
        &p950,
        &brother_settings(),
        &[p950.clone(), ribbon.clone()],
        SchedulingStrategy::WidthAndColor,
    );
    assert!(
        !plan
            .candidates
            .iter()
            .find(|c| c.printer_id == "p900-ribbon")
            .unwrap()
            .eligible
    );

    // Candidate has non-laminated tape (0x03); half-cut must still be rejected!
    let non_lam = make_printer(
        "p900-nonlam",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 3, 1, 8),
    );
    let mut half_cut = brother_settings();
    half_cut.half_cut = true;
    let hc_plan = eval(
        &p950,
        &half_cut,
        &[p950.clone(), non_lam],
        SchedulingStrategy::WidthAndColor,
    );
    assert!(
        !hc_plan
            .candidates
            .iter()
            .find(|c| c.printer_id == "p900-nonlam")
            .unwrap()
            .eligible
    );

    // Epson candidate with T8O=32 (no full cut) must still be rejected for EachLabel cutting!
    let z5000 = make_printer(
        "z5000",
        "epson_labelworks",
        "LW-Z5000",
        12,
        epson_cap("LW-Z5000", 12, 0, Some(9), 0),
    );
    let z5010_nocut = make_printer(
        "z5010-nocut",
        "epson_labelworks",
        "LW-Z5010",
        12,
        epson_cap("LW-Z5010", 12, 0, Some(9), 32),
    );
    let epson_plan = eval(
        &z5000,
        &epson_settings(),
        &[z5000.clone(), z5010_nocut],
        SchedulingStrategy::WidthAndColor,
    );
    assert!(
        !epson_plan
            .candidates
            .iter()
            .find(|c| c.printer_id == "z5010-nocut")
            .unwrap()
            .eligible
    );
}

#[test]
fn loose_strategy_binds_cross_vendor_and_cross_resolution_variants_and_keeps_safety_rules() {
    let p950 = make_printer(
        "p950",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 1, 8),
    );
    let p900 = make_printer(
        "p900",
        "brother_raster",
        "PT-P900W",
        12,
        brother_cap(0x6F, 12, 1, 32, 8),
    );
    let p750 = make_printer(
        "p750",
        "brother_raster",
        "PT-P750W",
        12,
        brother_cap(0x68, 12, 1, 1, 8),
    );
    let z5000 = make_printer(
        "z5000",
        "epson_labelworks",
        "LW-Z5000",
        12,
        epson_cap("LW-Z5000", 12, 0, Some(9), 0),
    );
    let z5010_yellow = make_printer(
        "z5010-yellow",
        "epson_labelworks",
        "LW-Z5010",
        12,
        epson_cap("LW-Z5010", 12, 0, Some(8), 0),
    );
    let z5010_nocut = make_printer(
        "z5010-nocut",
        "epson_labelworks",
        "LW-Z5010",
        12,
        epson_cap("LW-Z5010", 12, 0, Some(9), 32),
    );
    let z5010_rejected = make_printer(
        "z5010-rej",
        "epson_labelworks",
        "LW-Z5010",
        12,
        epson_cap("LW-Z5010", 12, 0, Some(9), 0),
    );

    let p750_settings = brother_settings();
    let p750_profile = print_profiles::profile(&p750, &p750_settings).unwrap();
    let epson_set = epson_settings();
    let epson_profile = print_profiles::profile(&z5000, &epson_set).unwrap();

    let variants = vec![
        VariantSpec {
            variant_id: "v1".into(),
            profile: epson_profile,
            settings: epson_set,
        },
        VariantSpec {
            variant_id: "v2".into(),
            profile: p750_profile,
            settings: p750_settings,
        },
    ];
    let mut group_rej = BTreeMap::new();
    group_rej.insert("z5010-rej".into(), "不支持当前切割方式".into());

    let sig = print_profiles::media_signature(&p950).unwrap().unwrap();
    let printers = vec![
        p950.clone(),
        p900.clone(),
        p750.clone(),
        z5000.clone(),
        z5010_yellow,
        z5010_nocut,
        z5010_rejected,
    ];
    let plan = evaluate_with_options(
        EvaluationInput {
            reference: &p950,
            settings: &brother_settings(),
            confirmed_signature: &sig,
            printers: &printers,
            loads: &BTreeMap::new(),
            frozen: None,
            strategy: SchedulingStrategy::WidthAndColor,
            at: NOW,
        },
        &VariantEvaluation {
            variants: &variants,
            group_rejections: Some(&group_rej),
            copies: Some(1),
        },
    )
    .unwrap();

    assert_eq!(plan.targets.len(), 4);
    let target_of = |id: &str| plan.targets.iter().find(|t| t.printer_id == id).unwrap();
    assert_eq!(target_of("p950").variant_id.as_deref(), Some("primary"));
    assert_eq!(target_of("p900").variant_id.as_deref(), Some("primary"));
    assert_eq!(target_of("z5000").variant_id.as_deref(), Some("v1"));
    assert_eq!(target_of("p750").variant_id.as_deref(), Some("v2"));

    let cand_of = |id: &str| plan.candidates.iter().find(|c| c.printer_id == id).unwrap();
    assert!(!cand_of("z5010-yellow").eligible);
    assert!(
        cand_of("z5010-yellow")
            .reasons
            .contains(&"颜色不同".to_owned())
    );
    assert!(!cand_of("z5010-nocut").eligible);
    assert!(!cand_of("z5010-rej").eligible);
    assert!(
        cand_of("z5010-rej")
            .reasons
            .contains(&"不支持当前切割方式".to_owned())
    );

    // Strict strategy must reject extra variants outright.
    assert!(
        evaluate_with_options(
            EvaluationInput {
                reference: &p950,
                settings: &brother_settings(),
                confirmed_signature: &sig,
                printers: &[p950.clone(), z5000],
                loads: &BTreeMap::new(),
                frozen: None,
                strategy: SchedulingStrategy::ModelAndMedia,
                at: NOW,
            },
            &VariantEvaluation {
                variants: &variants,
                group_rejections: None,
                copies: Some(1),
            },
        )
        .is_err()
    );
}

#[test]
fn printer_pool_status_matches_evaluate_runtime_gates() {
    let base = make_printer(
        "p950-ok",
        "brother_raster",
        "PT-P950NW",
        12,
        brother_cap(0x70, 12, 1, 1, 8),
    );
    let ok = printer_pool_status(&base, None, NOW);
    assert!(ok.ready && ok.reason.is_none() && ok.media_signature.is_some());

    let mut offline = base.clone();
    offline.id = "p950-offline".into();
    offline.status = "offline".into();
    let st = printer_pool_status(&offline, None, NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("离线"));

    let mut cover = base.clone();
    cover.id = "p950-cover".into();
    cover.status = "stopped".into();
    cover.capabilities["device_state"] = json!({"blocking": true, "label": "舱盖未关"});
    let st = printer_pool_status(&cover, None, NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("舱盖未关"));

    let mut sync_err = base.clone();
    sync_err.id = "p950-err".into();
    sync_err.last_error = Some("connection refused".into());
    let st = printer_pool_status(&sync_err, None, NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("同步失败"));

    let mut stale = base.clone();
    stale.id = "p950-stale".into();
    stale.last_seen = Some(NOW - MAX_STATUS_AGE_SECONDS - 10);
    let st = printer_pool_status(&stale, None, NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("状态已过期"));

    let mut unprobed = base.clone();
    unprobed.id = "p950-unprobed".into();
    unprobed.status = "unknown".into();
    unprobed.last_seen = None;
    unprobed.capabilities = json!({});
    let st = printer_pool_status(&unprobed, None, NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("请先同步"));

    let mut unknown_color = base.clone();
    unknown_color.id = "p950-color".into();
    unknown_color.capabilities = brother_cap(0x70, 12, 1, 2, 8);
    let st = printer_pool_status(&unknown_color, None, NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("颜色未知"));

    let mut unsettled_loads = BTreeMap::new();
    let mut unsettled = base.clone();
    unsettled.id = "p950-unsettled".into();
    unsettled_loads.insert(
        unsettled.id.clone(),
        QueueLoad {
            queued_jobs: 0,
            queue_pages: 0,
            unsettled_jobs: 1,
            oldest_queued_at: None,
        },
    );
    let st = printer_pool_status(&unsettled, unsettled_loads.get(&unsettled.id), NOW);
    assert!(!st.ready && st.reason.as_deref() == Some("存在未决任务") && st.unsettled_jobs == 1);

    let sig = print_profiles::media_signature(&base).unwrap().unwrap();
    let all = vec![
        base.clone(),
        offline,
        cover,
        sync_err,
        stale,
        unprobed,
        unknown_color,
        unsettled,
    ];
    let plan = evaluate(EvaluationInput {
        reference: &base,
        settings: &brother_settings(),
        confirmed_signature: &sig,
        printers: &all,
        loads: &unsettled_loads,
        frozen: None,
        strategy: SchedulingStrategy::ModelAndMedia,
        at: NOW,
    })
    .unwrap();
    for p in &all {
        let cand = plan
            .candidates
            .iter()
            .find(|c| c.printer_id == p.id)
            .unwrap();
        let st = printer_pool_status(p, unsettled_loads.get(&p.id), NOW);
        assert_eq!(
            cand.eligible, st.ready,
            "mismatch between evaluate and printer_pool_status for {}: reasons={:?}, status={st:?}",
            p.id, cand.reasons
        );
    }
}
