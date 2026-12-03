//! Pure unit tests for Brother QL (`ql-g`) 32-byte status decoding, error bits, media matching,
//! and multi-page progress tracking.
use super::*;
use crate::protocol::device_state::StatusSeverity;

pub(super) fn ql_frame(model: &QlModel, media_type: u8, width: u8, length: u8) -> [u8; 32] {
    let mut frame = [0_u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = model.series_code;
    frame[4] = model.model_code;
    frame[5] = 0x30;
    frame[6] = model.protocol.status_byte6_reserved;
    frame[10] = width;
    frame[11] = media_type;
    frame[14] = model.protocol.status_byte14_sensor.unwrap_or(0x00);
    frame[17] = length;
    frame
}

#[test]
fn parses_valid_ql_headers_and_rejects_malformed_or_other_series() {
    let raw = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    let parsed = parse_status(&raw).unwrap();
    assert_eq!(parsed.series_code, 0x34);
    assert_eq!(parsed.model_code, 0x41);
    assert_eq!(parsed.raw_status_hex.len(), 64);
    assert_eq!(parse_status_slice(&raw).unwrap(), parsed);
    assert!(parse_status_slice(&raw[..31]).is_err());

    // Wrong print head mark, size, series code (0x30 P-touch), country byte, or expansion byte 23.
    for (idx, bad) in [
        (0, 0x00),
        (1, 0x10),
        (2, 0x41),
        (3, 0x30),
        (5, 0x00),
        (23, 0x01),
    ] {
        let mut invalid = raw;
        invalid[idx] = bad;
        assert!(parse_status(&invalid).is_err(), "index {idx} = {bad:#x}");
    }

    // Unknown model code parses structurally but evaluate() marks it blocking and not printable.
    let mut unknown_model = raw;
    unknown_model[4] = 0x7F;
    let st = parse_status(&unknown_model).unwrap();
    let summary = summarize(&st);
    assert!(summary.model_name.is_none());
    assert!(!summary.can_print);
    assert!(summary.device_state.blocking);
}

#[test]
fn decodes_every_error_1_and_error_2_bit_respecting_model_masks() {
    // Error information 1 on QL-820NWB: bits 0,1,2,4,5 documented; 3,6,7 unknown.
    let err1_cases = [
        (0, true, false, "未装标签卷"),
        (1, true, false, "标签已用完"),
        (2, true, false, "切刀故障"),
        (3, false, false, "设备状态异常"),
        (4, true, true, "设备使用中"),
        (5, true, false, "设备已关机"),
        (6, false, false, "设备状态异常"),
        (7, false, false, "设备状态异常"),
    ];
    for (bit, known, busy, label) in err1_cases {
        let mut raw = ql_frame(&QL_820NWB, 0x4A, 62, 0);
        raw[8] = 1_u8 << bit;
        let st = parse_status(&raw).unwrap();
        let errs = decode_errors(&st);
        assert_eq!(errs.len(), 1, "error_1 bit {bit}");
        assert_eq!(errs[0].field, "error_1");
        assert_eq!(errs[0].mask, 1_u8 << bit);
        assert_eq!(errs[0].known, known, "error_1 bit {bit}");
        assert_eq!(errs[0].recoverable_busy, busy, "error_1 bit {bit}");
        assert_eq!(errs[0].label, label, "error_1 bit {bit}");
        assert!(errs[0].label.chars().count() <= 15);
        let summary = summarize(&st);
        assert!(!summary.can_print);
        assert!(summary.device_state.blocking);
        assert_eq!(summary.device_state.recoverable_busy, busy);
    }

    // On QL-1110NWB, error_1 bits 1 and 4 are "(Not used)" per QL-1100 v1.00 p.24.
    for bit in [1_u8, 4_u8] {
        let mut raw = ql_frame(&QL_1110NWB, 0x0A, 102, 0);
        raw[8] = 1_u8 << bit;
        let errs = decode_errors(&parse_status(&raw).unwrap());
        assert_eq!(errs.len(), 1);
        assert!(
            !errs[0].known,
            "QL-11xx error_1 bit {bit} should be unknown"
        );
        assert!(!errs[0].recoverable_busy);
    }
    for (bit, label) in [(0_u8, "未装标签卷"), (2, "切刀故障"), (5, "设备已关机")] {
        let mut raw = ql_frame(&QL_1110NWB, 0x0A, 102, 0);
        raw[8] = 1_u8 << bit;
        let errs = decode_errors(&parse_status(&raw).unwrap());
        assert!(errs[0].known && errs[0].label == label);
    }

    // QL-1060N reports error_1 bit 7 as fan motor fault; QL-580N/700 leave bit 7 undefined.
    let mut raw1060 = ql_frame(&QL_1060N, 0x0A, 102, 0);
    raw1060[8] = 0x80;
    let errs1060 = decode_errors(&parse_status(&raw1060).unwrap());
    assert_eq!(errs1060.len(), 1);
    assert!(errs1060[0].known && errs1060[0].label == "风扇故障");
    let mut raw700 = ql_frame(&QL_700, 0x0A, 62, 0);
    raw700[8] = 0x80;
    assert!(!decode_errors(&parse_status(&raw700).unwrap())[0].known);

    // Error information 2 across all QL models: bits 0,1,2,4,6,7 documented; 3,5 unknown.
    let err2_cases = [
        (0, true, false, "请更换标签卷"),
        (1, true, true, "打印缓冲已满"),
        (2, true, false, "通信错误"),
        (3, false, false, "设备状态异常"),
        (4, true, false, "舱盖未关"),
        (5, false, false, "设备状态异常"),
        (6, true, false, "无法进纸或无纸"),
        (7, true, false, "系统错误"),
    ];
    for model in [&QL_600, &QL_820NWB, &QL_1110NWB] {
        for (bit, known, busy, label) in err2_cases {
            let mut raw = ql_frame(model, 0x0A, 62, 0);
            raw[9] = 1_u8 << bit;
            let st = parse_status(&raw).unwrap();
            let errs = decode_errors(&st);
            assert_eq!(errs.len(), 1, "{} error_2 bit {bit}", model.name);
            assert_eq!(errs[0].known, known);
            assert_eq!(errs[0].recoverable_busy, busy);
            assert_eq!(errs[0].label, label);
            assert!(errs[0].label.chars().count() <= 15);
            let eval = evaluate(&st);
            assert!(eval.blocking);
            assert_eq!(eval.recoverable_busy, busy);
        }
    }
}

#[test]
fn decodes_all_media_types_sizes_and_model_specific_codes() {
    // 1. No media (0x00)
    let no_media = parse_status(&ql_frame(&QL_820NWB, 0x00, 0, 0)).unwrap();
    let s = summarize(&no_media);
    assert_eq!(s.loaded_media.kind, QlLoadedMediaKind::NoMedia);
    assert_eq!(s.loaded_media.display_name, "未装标签卷");
    assert!(!s.can_print);
    assert!(check_ready(&no_media).is_err());

    // 2. Continuous tape reported as either 0x0A or 0x4A (manual difference across QL-8xx vs QL-11xx)
    for raw_kind in [0x0A_u8, 0x4A_u8] {
        let st = parse_status(&ql_frame(&QL_820NWB, raw_kind, 62, 0)).unwrap();
        let s = summarize(&st);
        assert_eq!(s.model_name, Some("QL-820NWB"));
        assert_eq!(s.loaded_media.kind, QlLoadedMediaKind::Continuous);
        assert_eq!(s.loaded_media.matched_code.as_deref(), Some("62"));
        assert_eq!(s.loaded_media.width_mm, Some(62.0));
        assert_eq!(s.loaded_media.length_mm, None);
        assert!(s.can_print);
        assert_eq!(s.device_state.category, "ready");
        assert_eq!(s.device_state.severity, StatusSeverity::Ok);
        let m62 = find_media(&QL_820NWB, "62").unwrap();
        check_ready_for(&st, &QL_820NWB, m62).unwrap();
    }

    // 3. Die-cut labels reported as either 0x0B or 0x4B, including 60x86 (86 vs 87) and round labels.
    let st_60_800 = parse_status(&ql_frame(&QL_800, 0x4B, 60, 86)).unwrap();
    assert_eq!(
        summarize(&st_60_800).loaded_media.matched_code.as_deref(),
        Some("60x86")
    );
    let st_60_600 = parse_status(&ql_frame(&QL_600, 0x4B, 60, 87)).unwrap();
    assert_eq!(
        summarize(&st_60_600).loaded_media.matched_code.as_deref(),
        Some("60x86")
    );
    let st_round = parse_status(&ql_frame(&QL_820NWB, 0x4B, 58, 58)).unwrap();
    assert_eq!(
        summarize(&st_round).loaded_media.matched_code.as_deref(),
        Some("58dia")
    );

    // 4. QL-1100 103 mm continuous (width code 104) & 103x164 die-cut (104, 164).
    let st_103 = parse_status(&ql_frame(&QL_1100, 0x0A, 104, 0)).unwrap();
    let s103 = summarize(&st_103);
    assert!(s103.can_print);
    assert_eq!(s103.loaded_media.matched_code.as_deref(), Some("103"));
    assert_eq!(s103.loaded_media.width_mm, Some(103.6));

    let st_103_die = parse_status(&ql_frame(&QL_1110NWB, 0x0B, 104, 164)).unwrap();
    let s103_die = summarize(&st_103_die);
    assert!(s103_die.can_print);
    assert_eq!(
        s103_die.loaded_media.matched_code.as_deref(),
        Some("103x164")
    );
    assert_eq!(s103_die.loaded_media.length_mm, Some(164.3));

    // 5. QL-1115NWB does NOT support 103 mm (code 104) -> unmatched & blocked.
    let st_1115_103 = parse_status(&ql_frame(&QL_1115NWB, 0x0A, 104, 0)).unwrap();
    let s1115 = summarize(&st_1115_103);
    assert!(!s1115.can_print);
    assert!(s1115.loaded_media.matched_code.is_none());
    assert!(s1115.device_state.blocking);

    // 6. Unknown media type byte (e.g. 0x01 P-touch TZe) -> blocked.
    let st_unknown = parse_status(&ql_frame(&QL_820NWB, 0x01, 24, 0)).unwrap();
    let su = summarize(&st_unknown);
    assert_eq!(su.loaded_media.kind, QlLoadedMediaKind::Unknown(0x01));
    assert!(!su.can_print);
}

#[test]
fn decodes_status_types_phases_notifications_and_tracks_page_progress() {
    // Status type, phase, and notification labels.
    assert_eq!(QlStatusType::from_byte(0x00).label(), "状态查询响应");
    assert_eq!(QlStatusType::from_byte(0x01).label(), "打印完成");
    assert_eq!(QlStatusType::from_byte(0x02).label(), "设备报错");
    assert_eq!(QlStatusType::from_byte(0x04).label(), "设备已关机");
    assert_eq!(QlStatusType::from_byte(0x05).label(), "状态通知");
    assert_eq!(QlStatusType::from_byte(0x06).label(), "阶段变化");
    assert_eq!(QlStatusType::from_byte(0x10).label(), "未知状态");
    assert_eq!(QlPhase::from_bytes(0, 0).label(), "就绪");
    assert_eq!(QlPhase::from_bytes(1, 0).label(), "打印中");
    assert_eq!(QlPhase::from_bytes(2, 0).label(), "未知阶段");
    assert_eq!(QlNotification::from_byte(0x00).label(), "无通知");
    assert_eq!(QlNotification::from_byte(0x03).label(), "冷却中");
    assert_eq!(QlNotification::from_byte(0x04).label(), "冷却完成");
    assert_eq!(QlNotification::from_byte(0x09).label(), "未知通知");

    // Bidirectional 3-frame notification tracking across 2 pages with cooling cycle.
    let mut progress = QlPageProgress::new(2);
    progress.begin_page(1);
    assert_eq!(progress.current_page, Some(1));

    let mut printing = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    printing[18] = 0x06;
    printing[19] = 0x01;
    assert_eq!(
        progress.observe_notification(&parse_status(&printing).unwrap()),
        QlPageEvent::InProgress
    );
    assert!(progress.phase_printing_seen);

    let mut cool_start = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    cool_start[18] = 0x05;
    cool_start[22] = 0x03;
    assert_eq!(
        progress.observe_notification(&parse_status(&cool_start).unwrap()),
        QlPageEvent::CoolingStarted
    );
    assert!(progress.cooling);

    let mut cool_end = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    cool_end[18] = 0x05;
    cool_end[22] = 0x04;
    assert_eq!(
        progress.observe_notification(&parse_status(&cool_end).unwrap()),
        QlPageEvent::CoolingFinished
    );
    assert!(!progress.cooling);

    let mut completed = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    completed[18] = 0x01;
    assert_eq!(
        progress.observe_notification(&parse_status(&completed).unwrap()),
        QlPageEvent::InProgress
    );
    assert!(progress.completed_frame_seen);

    let mut waiting = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    waiting[18] = 0x06;
    waiting[19] = 0x00;
    assert_eq!(
        progress.observe_notification(&parse_status(&waiting).unwrap()),
        QlPageEvent::PageCompleted
    );
    assert_eq!(progress.completed_pages, 1);
    assert_eq!(progress.current_page, None);

    // Page 2 fails mid-print with cutter jam.
    progress.begin_page(2);
    let mut jam = ql_frame(&QL_820NWB, 0x4A, 62, 0);
    jam[18] = 0x02;
    jam[8] = 0x04;
    match progress.observe_notification(&parse_status(&jam).unwrap()) {
        QlPageEvent::Fault(state) => {
            assert_eq!(state.label, "切刀故障");
            assert_eq!(progress.completed_pages, 1);
            assert_eq!(progress.current_page, Some(2));
        }
        other => panic!("expected fault, got {other:?}"),
    }

    // SNMP polled progress requires activity then idle.
    let mut polled = QlPageProgress::new(1);
    polled.begin_page(1);
    let idle = parse_status(&ql_frame(&QL_1110NWB, 0x0A, 102, 0)).unwrap();
    assert_eq!(polled.observe_polled(&idle), QlPageEvent::InProgress);
    let mut busy = ql_frame(&QL_1110NWB, 0x0A, 102, 0);
    busy[19] = 0x01;
    assert_eq!(
        polled.observe_polled(&parse_status(&busy).unwrap()),
        QlPageEvent::InProgress
    );
    assert_eq!(polled.observe_polled(&idle), QlPageEvent::PageCompleted);
    assert_eq!(polled.completed_pages, 1);
}

#[test]
fn dt_thermal_and_standard_dk_rolls_with_same_dimensions_never_substitute_for_each_other() {
    let pairs = [
        ("102", "dt102", 0x0A_u8, 0x8A_u8, 102_u8, 0_u8),
        ("102x51", "dt102x51", 0x0B_u8, 0x8B_u8, 102_u8, 51_u8),
        ("102x152", "dt102x152", 0x0B_u8, 0x8B_u8, 102_u8, 152_u8),
    ];
    for (dk_code, dt_code, dk_mt, dt_mt, w, l) in pairs {
        let dk_media = find_media(&QL_1115NWB, dk_code).unwrap();
        let dt_media = find_media(&QL_1115NWB, dt_code).unwrap();
        let dk_status = parse_status(&ql_frame(&QL_1115NWB, dk_mt, w, l)).unwrap();
        let dt_status = parse_status(&ql_frame(&QL_1115NWB, dt_mt, w, l)).unwrap();
        let dk_alt_status = parse_status(&ql_frame(&QL_1115NWB, dk_mt | 0x40, w, l)).unwrap();

        assert_eq!(
            summarize(&dk_status).loaded_media.matched_code.as_deref(),
            Some(dk_code)
        );
        assert_eq!(
            summarize(&dt_status).loaded_media.matched_code.as_deref(),
            Some(dt_code)
        );

        // Matching roll + spec passes.
        check_ready_for(&dk_status, &QL_1115NWB, dk_media).unwrap();
        check_ready_for(&dk_alt_status, &QL_1115NWB, dk_media).unwrap();
        check_ready_for(&dt_status, &QL_1115NWB, dt_media).unwrap();

        // Cross-matching same width/length between DK and DT MUST fail in both directions.
        assert!(
            check_ready_for(&dt_status, &QL_1115NWB, dk_media).is_err(),
            "loaded {dt_code} must not match {dk_code}"
        );
        assert!(
            check_ready_for(&dk_status, &QL_1115NWB, dt_media).is_err(),
            "loaded {dk_code} must not match {dt_code}"
        );
        assert!(
            check_ready_for(&dk_alt_status, &QL_1115NWB, dt_media).is_err(),
            "loaded {dk_code} (0x4x) must not match {dt_code}"
        );
    }

    // 90 mm continuous DT roll (0x8A) matches dt90, while 0x0A 90 mm is unsupported.
    let dt90 = find_media(&QL_1115NWB, "dt90").unwrap();
    let st_dt90 = parse_status(&ql_frame(&QL_1115NWB, 0x8A, 90, 0)).unwrap();
    let st_dk90 = parse_status(&ql_frame(&QL_1115NWB, 0x0A, 90, 0)).unwrap();
    check_ready_for(&st_dt90, &QL_1115NWB, dt90).unwrap();
    assert!(check_ready_for(&st_dk90, &QL_1115NWB, dt90).is_err());

    // Non-QL-1115NWB models reject DT rolls even when width/length coincide.
    let st_1110_dt = parse_status(&ql_frame(&QL_1110NWB, 0x8A, 102, 0)).unwrap();
    let dk102_1110 = find_media(&QL_1110NWB, "102").unwrap();
    assert!(check_ready_for(&st_1110_dt, &QL_1110NWB, dk102_1110).is_err());
    assert!(
        check_ready_for(
            &st_1110_dt,
            &QL_1110NWB,
            find_media(&QL_1115NWB, "dt102").unwrap()
        )
        .is_err()
    );
}
