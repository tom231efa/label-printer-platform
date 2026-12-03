//! Unit tests for Brother VC-500W `/config.xml` and `/status.xml` decoding, loaded-roll matching,
//! readiness evaluation, error mapping, and two-phase completion tracking.
use super::models::find_roll_by_width_mm;
use super::status::{
    Vc500wCompletionStep, Vc500wCompletionTracker, Vc500wJobError, Vc500wJobStage,
    Vc500wPrintPhase, Vc500wPrinterState, Vc500wRuntimeState, Vc500wStatus, Vc500wWireCutMode,
    Vc500wWirePrintMode, check_ready, check_ready_for, classify_runtime_state, decode_loaded_roll,
    evaluate, parse_config_response, parse_config_xml, parse_status_response, parse_status_xml,
    summarize,
};
use super::xml::Vc500wPrintMode;
use crate::protocol::device_state::StatusSeverity;

fn frame_read_xml(body: &str) -> Vec<u8> {
    let mut out = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    out.push(0x00);
    out.extend_from_slice(body.as_bytes());
    out
}

pub(crate) fn sample_config_xml(cassette_type: Option<&str>, crossweb_dpi: u32) -> String {
    let cassette_tag = cassette_type
        .map(|ct| format!("<cassette_type>{ct}</cassette_type>"))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <model_name>VC-500W</model_name>
  <serial_number>TESTSN0042</serial_number>
  <fw_version_number>2025060100</fw_version_number>
  <wlan0_mac_address>02:00:00:00:00:42</wlan0_mac_address>
  <crossweb_dpi>{crossweb_dpi}</crossweb_dpi>
  <maxprintsize>432</maxprintsize>
  <idle_off_timeout>60</idle_off_timeout>
  <user_speed>normal</user_speed>
  <tab_length_mm>10</tab_length_mm>
  <tracking_width_offset>0</tracking_width_offset>
  <fullcut_trim>-1</fullcut_trim>
  <kisscut_trim_lead>2</kisscut_trim_lead>
  <kisscut_trim_trail>-2</kisscut_trim_trail>
  <cutmode>full</cutmode>
  <brightness>0.17</brightness>
  <color_balance_red>-0.17</color_balance_red>
  <color_balance_green>0</color_balance_green>
  <color_balance_blue>0.33</color_balance_blue>
  <media_feature>
    {cassette_tag}
    <cassette_sn>CASS123456</cassette_sn>
    <width_inches>1.0</width_inches>
    <media_id>CZ1004001EXTRA</media_id>
    <media_length_initial>197</media_length_initial>
    <tape_lane_id>LANE1</tape_lane_id>
    <adhesive>standard</adhesive>
    <topcoat>gloss</topcoat>
  </media_feature>
  <media_modes>
    <media_mode><mode>vivid</mode><speed>0</speed><lpi>317</lpi></media_mode>
    <media_mode><mode>color</mode><speed>1</speed><lpi>264</lpi></media_mode>
    <media_mode><mode>bw</mode><speed>2</speed><lpi>300</lpi></media_mode>
  </media_modes>
</config>"#
    )
}

pub(crate) fn sample_status_xml(
    state: &str,
    stage: &str,
    error: &str,
    remain: Option<&str>,
) -> String {
    let remain_tag = remain
        .map(|r| format!("<remain>{r}</remain>"))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<status>
  <print_state>{state}</print_state>
  <print_job_stage>{stage}</print_job_stage>
  <print_job_error>{error}</print_job_error>
  {remain_tag}
  <print_line>120</print_line>
  <print_num>3</print_num>
</status>"#
    )
}

#[test]
fn config_xml_decodes_all_fields_modes_and_roll_widths() {
    let framed = frame_read_xml(&sample_config_xml(Some("1"), 320));
    let cfg = parse_config_response(&framed).unwrap();
    assert_eq!(cfg.model_name, "VC-500W");
    assert_eq!(cfg.serial_number, "TESTSN0042");
    assert_eq!(cfg.display_name(), "Brother VC-500W 0042");
    assert_eq!(cfg.fw_version_number, "2025060100");
    assert_eq!(cfg.wlan0_mac_address, "02:00:00:00:00:42");
    assert_eq!(cfg.crossweb_dpi, 320);
    assert_eq!(cfg.max_print_size, Some(432));
    assert_eq!(cfg.idle_off_timeout, Some(60));
    assert_eq!(cfg.user_speed, "normal");
    assert_eq!(cfg.tab_length_mm, Some(10));
    assert_eq!(cfg.tracking_width_offset, Some(0));
    assert_eq!(cfg.fullcut_trim, Some(-1));
    assert_eq!(cfg.kisscut_trim_lead, Some(2));
    assert_eq!(cfg.kisscut_trim_trail, Some(-2));
    assert_eq!(cfg.cut_mode, Some(Vc500wWireCutMode::Full));
    assert!((cfg.brightness.unwrap() - 0.17).abs() < 1e-5);
    assert!((cfg.color_balance_red.unwrap() + 0.17).abs() < 1e-5);
    assert_eq!(cfg.color_balance_green, Some(0.0));
    assert!((cfg.color_balance_blue.unwrap() - 0.33).abs() < 1e-5);

    assert_eq!(cfg.media_feature.cassette_type.as_deref(), Some("1"));
    assert_eq!(cfg.media_feature.cassette_sn.as_deref(), Some("CASS123456"));
    assert_eq!(cfg.media_feature.media_id, "CZ1004001EXTRA");
    assert_eq!(cfg.media_feature.media_length_initial, Some(197));
    assert_eq!(cfg.media_feature.tape_lane_id, "LANE1");
    assert_eq!(cfg.media_feature.adhesive, "standard");
    assert_eq!(cfg.media_feature.topcoat, "gloss");

    assert_eq!(cfg.media_modes.len(), 3);
    assert_eq!(cfg.media_modes[0].mode, Vc500wWirePrintMode::Vivid);
    assert_eq!(cfg.media_modes[0].speed, Some(0));
    assert_eq!(cfg.media_modes[0].lpi, Some(317));
    assert_eq!(cfg.media_modes[1].mode, Vc500wWirePrintMode::Standard);
    assert_eq!(cfg.media_modes[1].speed, Some(1));
    assert_eq!(cfg.media_modes[1].lpi, Some(264));
    assert_eq!(cfg.media_modes[2].mode, Vc500wWirePrintMode::Bw);

    let vivid = cfg.resolve_mode(Vc500wPrintMode::Vivid).unwrap();
    assert_eq!(
        (vivid.mode, vivid.speed, vivid.lpi),
        (Vc500wPrintMode::Vivid, 0, 317)
    );
    let fast = cfg.resolve_mode(Vc500wPrintMode::Standard).unwrap();
    assert_eq!(
        (fast.mode, fast.speed, fast.lpi),
        (Vc500wPrintMode::Standard, 1, 264)
    );

    let roll = decode_loaded_roll(Some(&cfg), None);
    assert!(roll.present && roll.supported);
    assert_eq!(roll.part_number.as_deref(), Some("CZ-1004"));
    assert_eq!(roll.nominal_width_mm, Some(25));
    assert_eq!(roll.media_id_prefix.as_deref(), Some("CZ1004001"));
}

#[test]
fn config_xml_tolerates_extra_firmware_tags_and_rejects_bad_root_or_values() {
    let with_extra =
        "<config><crossweb_dpi>320</crossweb_dpi><future_flag>enabled</future_flag></config>";
    let cfg = parse_config_xml(with_extra.as_bytes()).unwrap();
    assert_eq!(cfg.crossweb_dpi, 320);
    assert_eq!(cfg.unknown_elements, vec!["future_flag"]);

    // Wrong root rejected
    assert!(parse_config_xml(b"<status><crossweb_dpi>320</crossweb_dpi></status>").is_err());
    // Zero recognized fields rejected
    assert!(parse_config_xml(b"<config><only_unknown>1</only_unknown></config>").is_err());
    // Malformed integer rejected
    assert!(parse_config_xml(b"<config><crossweb_dpi>abc</crossweb_dpi></config>").is_err());
    // NaN float rejected
    assert!(parse_config_xml(b"<config><brightness>NaN</brightness></config>").is_err());
    // Negative width rejected
    assert!(parse_config_xml(b"<config><width_inches>-1.0</width_inches></config>").is_err());
}

#[test]
fn status_xml_covers_all_printer_states_stages_and_errors() {
    // 1. All PrinterState variants.
    for (raw, expected_state, expected_runtime) in [
        (
            "NO_INIT",
            Vc500wPrinterState::NoInit,
            Vc500wRuntimeState::NoInit,
        ),
        ("IDLE", Vc500wPrinterState::Idle, Vc500wRuntimeState::Idle),
        ("BUSY", Vc500wPrinterState::Busy, Vc500wRuntimeState::Busy),
        (
            "ERROR",
            Vc500wPrinterState::Error,
            Vc500wRuntimeState::OtherError,
        ),
        (
            "POWEROFF",
            Vc500wPrinterState::PowerOff,
            Vc500wRuntimeState::PowerOff,
        ),
        (
            "REBOOT",
            Vc500wPrinterState::Reboot,
            Vc500wRuntimeState::Reboot,
        ),
        (
            "UNKNOWN",
            Vc500wPrinterState::Unknown("UNKNOWN".to_owned()),
            Vc500wRuntimeState::Unknown,
        ),
    ] {
        let xml = sample_status_xml(raw, "READY FOR PRINT", "NONE", Some("50.0"));
        let st = parse_status_response(&frame_read_xml(&xml)).unwrap();
        assert_eq!(st.state, expected_state);
        assert_eq!(classify_runtime_state(&st), expected_runtime);
    }

    // 2. All PrintJobStage variants under IDLE.
    for (raw_stage, expected_stage, expected_runtime, ready) in [
        (
            "PREPARING PRINT",
            Vc500wJobStage::PreparingPrint,
            Vc500wRuntimeState::Idle,
            false,
        ),
        (
            "PRINTING",
            Vc500wJobStage::Printing,
            Vc500wRuntimeState::Printing,
            false,
        ),
        (
            "IDLE",
            Vc500wJobStage::Idle,
            Vc500wRuntimeState::NoMedia,
            false,
        ),
        (
            "READY FOR PRINT",
            Vc500wJobStage::ReadyForPrint,
            Vc500wRuntimeState::Idle,
            true,
        ),
        (
            "PREHEATING",
            Vc500wJobStage::Preheating,
            Vc500wRuntimeState::Preheating,
            false,
        ),
        (
            "COOLDOWN",
            Vc500wJobStage::Cooldown,
            Vc500wRuntimeState::Cooldown,
            false,
        ),
        (
            "READY_FOR_CUT",
            Vc500wJobStage::ReadyForCut,
            Vc500wRuntimeState::ReadyForCut,
            false,
        ),
        (
            "SUCCESS",
            Vc500wJobStage::Success,
            Vc500wRuntimeState::Success,
            true,
        ),
        (
            "CLEANING",
            Vc500wJobStage::Cleaning,
            Vc500wRuntimeState::Cleaning,
            false,
        ),
        (
            "UNKNOWN",
            Vc500wJobStage::Unknown("UNKNOWN".to_owned()),
            Vc500wRuntimeState::Idle,
            false,
        ),
    ] {
        let xml = sample_status_xml("IDLE", raw_stage, "NONE", Some("20.0"));
        let st = parse_status_xml(xml.as_bytes()).unwrap();
        assert_eq!(st.job_stage, expected_stage);
        assert_eq!(classify_runtime_state(&st), expected_runtime);
        assert_eq!(st.is_ready_to_print(), ready, "stage={raw_stage}");
    }

    // 3. All PrintJobError variants under ERROR.
    for (raw_err, expected_err, expected_runtime, expected_label, fatal) in [
        (
            "NONE",
            Vc500wJobError::None,
            Vc500wRuntimeState::OtherError,
            "设备报错，无法打印",
            true,
        ),
        (
            "UNKNOWN",
            Vc500wJobError::Unknown("UNKNOWN".to_owned()),
            Vc500wRuntimeState::OtherError,
            "设备报错，无法打印",
            true,
        ),
        (
            "NO MEDIA",
            Vc500wJobError::NoMedia,
            Vc500wRuntimeState::NoMedia,
            "未装标签卷",
            false,
        ),
        (
            "JAM",
            Vc500wJobError::Jam,
            Vc500wRuntimeState::Jam,
            "标签卡纸",
            false,
        ),
        (
            "EJECT JAM",
            Vc500wJobError::EjectJam,
            Vc500wRuntimeState::EjectJam,
            "出纸口卡纸",
            false,
        ),
        (
            "DOOR OPEN",
            Vc500wJobError::DoorOpen,
            Vc500wRuntimeState::DoorOpen,
            "舱盖未关",
            true,
        ),
        (
            "BAD CASSETTE",
            Vc500wJobError::BadCassette,
            Vc500wRuntimeState::BadCassette,
            "无法识别标签卷",
            false,
        ),
        (
            "SEQUENCE ERROR",
            Vc500wJobError::SequenceError,
            Vc500wRuntimeState::SequenceError,
            "请等待当前操作完成",
            false,
        ),
    ] {
        let xml = sample_status_xml("ERROR", "IDLE", raw_err, Some("10.0"));
        let st = parse_status_xml(xml.as_bytes()).unwrap();
        assert_eq!(st.job_error, expected_err);
        let rt = classify_runtime_state(&st);
        assert_eq!(rt, expected_runtime);
        assert_eq!(rt.is_fatal_error(), fatal);
        let eval = evaluate(&st, None);
        assert!(eval.blocking);
        assert_eq!(eval.short_error(), expected_label);
        assert!(eval.short_error().chars().count() <= 15);
    }
}

#[test]
fn readiness_summary_and_remain_soft_warning_follow_official_rules() {
    let cfg = parse_config_xml(sample_config_xml(Some("1"), 320).as_bytes()).unwrap();
    let cfg_no_roll = parse_config_xml(sample_config_xml(None, 320).as_bytes()).unwrap();
    let cfg_bad_roll = parse_config_xml(sample_config_xml(Some("99"), 320).as_bytes()).unwrap();

    // Ready with plenty of tape.
    let st_ok = parse_status_xml(
        sample_status_xml("IDLE", "READY FOR PRINT", "NONE", Some("120.5")).as_bytes(),
    )
    .unwrap();
    let summary = summarize(&st_ok, Some(&cfg));
    assert!(summary.can_print);
    assert!(!summary.low_media_warning);
    assert_eq!(summary.device_state.category, "ready");
    assert_eq!(summary.loaded_roll.nominal_width_mm, Some(25));
    assert!(check_ready_for(&st_ok, &cfg, find_roll_by_width_mm(25).unwrap()).is_ok());
    assert!(check_ready_for(&st_ok, &cfg, find_roll_by_width_mm(50).unwrap()).is_err());

    // Low remain (<= 1.0 in) emits warning ONLY, does NOT block printing.
    let st_low =
        parse_status_xml(sample_status_xml("IDLE", "SUCCESS", "NONE", Some("0.8")).as_bytes())
            .unwrap();
    let summary_low = summarize(&st_low, Some(&cfg));
    assert!(summary_low.can_print);
    assert!(summary_low.low_media_warning);
    assert!(!summary_low.device_state.blocking);
    assert_eq!(summary_low.device_state.severity, StatusSeverity::Warn);
    assert!(check_ready(&st_low, Some(&cfg)).is_ok());

    // Empty cassette in /config.xml blocks printing.
    let summary_empty = summarize(&st_ok, Some(&cfg_no_roll));
    assert!(!summary_empty.can_print);
    assert!(!summary_empty.loaded_roll.present);
    assert_eq!(summary_empty.device_state.short_error(), "未装标签卷");

    // Unknown cassette_type blocks printing.
    let summary_bad = summarize(&st_ok, Some(&cfg_bad_roll));
    assert!(!summary_bad.can_print);
    assert!(summary_bad.loaded_roll.present && !summary_bad.loaded_roll.supported);
    assert_eq!(summary_bad.device_state.short_error(), "不支持的标签卷规格");

    // Extra firmware field like <power> is tolerated without failing status parsing.
    let with_power = "<status><print_state>IDLE</print_state><print_job_stage>SUCCESS</print_job_stage><print_job_error>NONE</print_job_error><power>AC</power></status>";
    let st_power = parse_status_xml(with_power.as_bytes()).unwrap();
    assert!(st_power.is_ready_to_print());
    assert_eq!(st_power.unknown_elements, vec!["power"]);
}

#[test]
fn completion_tracker_ignores_stale_success_until_active_stage_observed() {
    let stale_success = Vc500wStatus {
        state: Vc500wPrinterState::Idle,
        job_stage: Vc500wJobStage::Success,
        job_error: Vc500wJobError::None,
        ..Vc500wStatus::default()
    };
    let preparing = Vc500wStatus {
        state: Vc500wPrinterState::Busy,
        job_stage: Vc500wJobStage::PreparingPrint,
        job_error: Vc500wJobError::None,
        ..Vc500wStatus::default()
    };
    let printing = Vc500wStatus {
        state: Vc500wPrinterState::Busy,
        job_stage: Vc500wJobStage::Printing,
        job_error: Vc500wJobError::None,
        ..Vc500wStatus::default()
    };
    let ready_for_cut = Vc500wStatus {
        state: Vc500wPrinterState::Idle,
        job_stage: Vc500wJobStage::ReadyForCut,
        job_error: Vc500wJobError::None,
        ..Vc500wStatus::default()
    };
    let ready_for_print = Vc500wStatus {
        state: Vc500wPrinterState::Idle,
        job_stage: Vc500wJobStage::ReadyForPrint,
        job_error: Vc500wJobError::None,
        ..Vc500wStatus::default()
    };
    let door_open = Vc500wStatus {
        state: Vc500wPrinterState::Error,
        job_stage: Vc500wJobStage::Idle,
        job_error: Vc500wJobError::DoorOpen,
        ..Vc500wStatus::default()
    };

    // 1. Stale SUCCESS before PREPARING PRINT / PRINTING is ignored.
    let mut tracker = Vc500wCompletionTracker::new();
    tracker.mark_data_sent();
    assert_eq!(tracker.phase, Vc500wPrintPhase::DataSent);
    assert_eq!(
        tracker.observe(&stale_success, false),
        Vc500wCompletionStep::Continue
    );
    assert_eq!(
        tracker.observe(&ready_for_cut, false),
        Vc500wCompletionStep::Continue
    );

    // 2. PREPARING PRINT advances phase DataSent -> Printing.
    assert_eq!(
        tracker.observe(&preparing, false),
        Vc500wCompletionStep::Continue
    );
    assert_eq!(tracker.phase, Vc500wPrintPhase::Printing);

    // 3. PRINTING stays in Printing, then SUCCESS completes.
    assert_eq!(
        tracker.observe(&printing, false),
        Vc500wCompletionStep::Continue
    );
    assert_eq!(
        tracker.observe(&stale_success, false),
        Vc500wCompletionStep::Completed
    );

    // 4. READY_FOR_CUT also completes once Printing phase reached.
    assert_eq!(
        tracker.observe(&ready_for_cut, false),
        Vc500wCompletionStep::Completed
    );

    // 5. from_error_resolve allows SUCCESS/READY_FOR_CUT even if printing ended during recovery.
    let mut after_err = Vc500wCompletionTracker::new();
    after_err.mark_data_sent();
    assert_eq!(
        after_err.observe(&stale_success, true),
        Vc500wCompletionStep::Completed
    );

    // 6. Returning to READY FOR PRINT reports ReturnedToReadyForPrint.
    assert_eq!(
        after_err.observe(&ready_for_print, false),
        Vc500wCompletionStep::ReturnedToReadyForPrint
    );

    // 7. DOOR OPEN reports FatalError(DoorOpen).
    assert_eq!(
        after_err.observe(&door_open, false),
        Vc500wCompletionStep::FatalError(Vc500wRuntimeState::DoorOpen)
    );
}
