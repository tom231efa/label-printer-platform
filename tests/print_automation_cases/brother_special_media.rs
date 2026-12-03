use super::{brother, change, settings};
use label_printer_platform::{
    model::Printer,
    print_automation::configure,
    print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
};
use serde_json::json;

fn brother_model(model: &str, code: u8, kind: u8, width: u8) -> Printer {
    let mut p = brother(kind);
    p.config.model = model.into();
    p.config.media_width_mm = Some(width);
    p.capabilities["model_code"] = json!(code);
    p.capabilities["media_width_mm"] = json!(width);
    p.capabilities["media_width_code"] = json!(width);
    p
}

fn raw_frame_hex(
    model_code: u8,
    media_type: u8,
    width_code: u8,
    tube: u8,
    ribbon: u8,
    ribbon_level: u8,
) -> String {
    let mut f = [0u8; 32];
    f[..4].copy_from_slice(&[0x80, 0x20, 0x42, 0x30]);
    f[4] = model_code;
    f[5] = 0x30;
    f[6] = 4;
    f[10] = width_code;
    f[11] = media_type;
    f[24] = if media_type == 0x01 { 1 } else { 0x70 };
    f[25] = 8;
    f[26] = 8;
    f[27] = tube;
    f[28] = ribbon;
    f[29] = ribbon_level;
    f.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn fabric_18mm_is_accepted_on_wide_models_and_rejected_on_12mm_only_models() {
    let p950_18 = brother_model("PT-P950NW", 0x70, 0x04, 18);
    let out = configure(&p950_18, "device", None, None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.expected_media_type, Some(0x04));
    assert_eq!(proposed.mode, PrintMode::Standard);
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert!(proposed.special_tape_no_cut);
    print_profiles::validate_media(&p950_18, &proposed).unwrap();

    // 12 mm-max PT-P300BT must reject 18 mm fabric.
    let p300_18 = brother_model("PT-P300BT", 0x72, 0x04, 18);
    assert_eq!(
        configure(&p300_18, "device", None, None).unwrap()["apply_allowed"],
        false
    );

    // 24 mm fabric stays rejected even on 36 mm models.
    let p950_24 = brother_model("PT-P950NW", 0x70, 0x04, 24);
    assert_eq!(
        configure(&p950_24, "device", None, None).unwrap()["apply_allowed"],
        false
    );
}

#[test]
fn self_laminating_and_model_scoped_tubes_enforce_model_and_width_rules() {
    // SL 24 mm on PT-E550W: accepted, repairs non-standard mode to Standard while preserving half_cut.
    let e550_sl = brother_model("PT-E550W", 0x66, 0x16, 24);
    let current = PrintSettings {
        mode: PrintMode::HighResolution,
        cut_mode: CutMode::EachLabel,
        half_cut: true,
        expected_media_type: Some(0x16),
        ..Default::default()
    };
    let out = configure(&e550_sl, "current", Some(current), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.mode, PrintMode::Standard);
    assert!(proposed.half_cut);
    assert!(
        change(&out, "mode")["reason"]
            .as_str()
            .unwrap()
            .contains("自覆膜带")
    );
    print_profiles::validate_media(&e550_sl, &proposed).unwrap();

    // SL 36 mm on PT-P950NW: accepted; SL 36 mm on 24 mm PT-E550W: rejected.
    let p950_sl36 = brother_model("PT-P950NW", 0x70, 0x16, 36);
    assert_eq!(
        configure(&p950_sl36, "device", None, None).unwrap()["apply_allowed"],
        true
    );
    let e550_sl36 = brother_model("PT-E550W", 0x66, 0x16, 36);
    assert_eq!(
        configure(&e550_sl36, "device", None, None).unwrap()["apply_allowed"],
        false
    );

    // Non-SL models (PT-P750W on shared E550 series, PT-P710BT) reject SL 24 mm.
    for (model, code) in [("PT-P750W", 0x68u8), ("PT-P710BT", 0x76)] {
        let p = brother_model(model, code, 0x16, 24);
        assert_eq!(
            configure(&p, "device", None, None).unwrap()["apply_allowed"],
            false,
            "{model} must reject SL"
        );
    }

    // Model-scoped tubes: PT-E720BT rejects HS 2:1, PT-H500 rejects HS 3:1, PT-P700 accepts HS 3:1.
    let e720_hs2 = brother_model("PT-E720BT", 0x81, 0x11, 12);
    assert_eq!(
        configure(&e720_hs2, "device", None, None).unwrap()["apply_allowed"],
        false
    );
    let h500_hs3 = brother_model("PT-H500", 0x64, 0x17, 11);
    assert_eq!(
        configure(&h500_hs3, "device", None, None).unwrap()["apply_allowed"],
        false
    );
    let p700_hs3 = brother_model("PT-P700", 0x67, 0x17, 11);
    let out = configure(&p700_hs3, "device", None, None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert!(proposed.special_tape_no_cut);
    print_profiles::validate_media(&p700_hs3, &proposed).unwrap();
}

#[test]
fn pvc_tube_automation_enforces_e800t_rules_preserves_half_cut_and_handles_dual_bay() {
    // Explicit PVC 3.5 mm (code 35) on PT-E850TKW with messy settings: repairs to Standard + CutMode::None
    // + no chain/mirror/special_no_cut + 28-dot margin, while preserving half_cut = true.
    let mut pvc = brother_model("PT-E850TKW", 0x6d, 0x12, 35);
    pvc.capabilities["raw_status_hex"] = json!(raw_frame_hex(0x6d, 0x12, 35, 1, 1, 0));
    let messy = PrintSettings {
        mode: PrintMode::HighResolution,
        cut_mode: CutMode::EachLabel,
        half_cut: true,
        chain_print: true,
        special_tape_no_cut: true,
        mirror: true,
        margin_mm: Some(1.0),
        expected_media_type: Some(0x12),
        ..Default::default()
    };
    let out = configure(&pvc, "current", Some(messy.clone()), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.expected_media_type, Some(0x12));
    assert_eq!(proposed.mode, PrintMode::Standard);
    assert_eq!(proposed.cut_mode, CutMode::None);
    assert_eq!(proposed.cut_every_n, None);
    assert!(proposed.half_cut);
    assert!(!proposed.chain_print && !proposed.special_tape_no_cut && !proposed.mirror);
    assert!((proposed.margin_mm.unwrap() - 28.0 * 25.4 / 360.0).abs() < 1e-12);
    print_profiles::validate_media(&pvc, &proposed).unwrap();

    // Dual-bay: tape bay empty (media_type=0x00) + tube bay ready => device source succeeds!
    let mut dual_empty = brother_model("PT-E800T", 0x6b, 0x00, 35);
    dual_empty.capabilities["media_width_mm"] = json!(0);
    dual_empty.capabilities["media_width_code"] = json!(0);
    dual_empty.capabilities["raw_status_hex"] = json!(raw_frame_hex(0x6b, 0x00, 0, 1, 1, 0));
    let out = configure(&dual_empty, "device", None, None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.expected_media_type, Some(0x12));
    print_profiles::validate_media(&dual_empty, &proposed).unwrap();

    // Dual-bay: tape bay holds TZe (0x01) + tube bay ready => explicit PVC selection succeeds!
    let mut dual_tze = brother_model("PT-E800TK", 0x6c, 0x01, 50);
    dual_tze.capabilities["media_width_mm"] = json!(24);
    dual_tze.capabilities["media_width_code"] = json!(24);
    dual_tze.capabilities["raw_status_hex"] = json!(raw_frame_hex(0x6c, 0x01, 24, 1, 1, 0));
    let out = configure(&dual_tze, "current", Some(messy), None).unwrap();
    let proposed = settings(&out);
    assert_eq!(out["apply_allowed"], true, "{out}");
    assert_eq!(proposed.expected_media_type, Some(0x12));
    assert!(proposed.half_cut);
    print_profiles::validate_media(&dual_tze, &proposed).unwrap();

    // Non-PVC model (PT-D800W) or invalid PVC width (24) stays rejected.
    let d800_pvc = brother_model("PT-D800W", 0x6e, 0x12, 35);
    assert_eq!(
        configure(&d800_pvc, "device", None, None).unwrap()["apply_allowed"],
        false
    );
    let bad_width = brother_model("PT-E850TKW", 0x6d, 0x12, 24);
    assert_eq!(
        configure(&bad_width, "device", None, None).unwrap()["apply_allowed"],
        false
    );
}
