use super::*;
use crate::RawStatusFormat;

#[test]
fn parses_brother_32b_status_and_detects_states() {
    let mut frame = [0u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = 0x30;
    frame[4] = 0x70;
    frame[10] = 24;
    frame[11] = 0x01;
    frame[24] = 0x01;
    frame[25] = 0x08;

    let st = parse_brother_status(&frame).unwrap();
    assert_eq!((st.series_code, st.model_code), (0x30, 0x70));
    assert!(st.is_ready_for_print());
    assert!(!st.has_error());

    frame[18] = 0x06;
    frame[19] = 0x01;
    let printing = parse_brother_status(&frame).unwrap();
    assert!(printing.is_printing_phase());
    assert!(printing.is_busy_phase());

    frame[18] = 0x01;
    frame[19] = 0x00;
    assert!(
        parse_brother_status(&frame)
            .unwrap()
            .is_printing_completed()
    );

    frame[18] = 0x02;
    frame[9] = 0x10;
    let err = parse_brother_status(&frame).unwrap();
    assert!(err.has_error());
    assert!(err.is_cover_open());

    assert_eq!(
        parse_brother_status(&frame[..31]),
        Err(StatusParseError::InvalidLength)
    );
    frame[0] = 0x00;
    assert_eq!(
        parse_brother_status(&frame),
        Err(StatusParseError::InvalidHeader)
    );
}

#[test]
fn parses_all_epson_binary_layouts() {
    // 8B
    let b8 = [8, 0, 0, 5, 0, 0, 0, 0];
    let s8 = parse_epson_status_by_len(8, &b8).unwrap();
    assert_eq!(s8.media_width_code, 5);
    assert_eq!(s8.completed_pages, None);
    assert!(s8.is_ready_for_print());

    // 12B with cover open flag bit 7 on byte 5
    let mut b12 = [0u8; 12];
    b12[0] = 12;
    b12[1] = 0;
    b12[2] = 1;
    b12[3] = 0x21;
    b12[5] = 0x80;
    let s12 = parse_epson_status_by_len(12, &b12).unwrap();
    assert_eq!(s12.error, 0x21);
    assert!(s12.has_error());

    // 22B (TW at offset 6, TR at offset 7, ER2 at 3, packed TO/TS at 8, PP at 12..13)
    let mut b22 = [0u8; 22];
    b22[0] = 22;
    b22[1] = 2;
    b22[3] = 0x21; // retained error (ER2)
    b22[6] = 5;
    b22[7] = 0;
    b22[8] = 0x43; // bit 0x40 -> TO = 0x80, low 6 bits -> TS = 0x03
    b22[12] = 0;
    b22[13] = 3;
    let s22 = parse_epson_status_by_len(22, &b22).unwrap();
    assert_eq!(s22.media_width_code, 5);
    assert_eq!(s22.completed_pages, Some(3));
    assert_eq!(s22.error, 0);
    assert_eq!(s22.error_remain, 0x21);
    assert_eq!(s22.raw_fields.get("ER2"), Some(&0x21));
    assert_eq!(s22.raw_fields.get("TS"), Some(&0x03));
    assert_eq!(s22.raw_fields.get("TO"), Some(&0x80));
    assert!(s22.is_moving());
    assert!(s22.has_error());

    // 78B
    let mut b78 = [0u8; 78];
    b78[0] = 78;
    b78[1] = 0;
    b78[3] = 5;
    b78[12] = 0;
    b78[13] = 7;
    b78[33] = 0;
    let s78 = parse_epson_status_by_len(78, &b78).unwrap();
    assert_eq!(s78.completed_pages, Some(7));
    assert!(s78.is_ready_for_print());

    b78[33] = 1;
    assert!(parse_epson_status_by_len(78, &b78).unwrap().has_error());
}

#[test]
fn parses_epson_ascii_bdc_st_64b_frame() {
    let mut frame = vec![b' '; 64];
    let text = b"@BDC ST\r\nST:00;ER:00;TW:05;TR:00;EI:00;TO:00;\r\n";
    frame[..text.len()].copy_from_slice(text);
    frame[63] = 0xFF;

    let st = parse_epson_ascii_bdc_st(&frame).unwrap();
    assert_eq!(st.layout, EpsonStatusLayoutKind::AsciiBdcSt);
    assert_eq!(st.layout.raw_format(), RawStatusFormat::EpsonAsciiBdcSt);
    assert_eq!(st.status, 0);
    assert_eq!(st.error, 0);
    assert_eq!(st.media_width_code, 5);
    assert_eq!(st.media_type, 0);
    assert_eq!(st.completed_pages, None);
    assert!(st.is_ready_for_print());

    // Also works via parse_epson_status(AsciiBdcSt, ...).
    assert_eq!(
        parse_epson_status(EpsonStatusLayoutKind::AsciiBdcSt, &frame).unwrap(),
        st
    );

    // Last occurrence wins and error flag is detected.
    let mut err_frame = vec![b' '; 64];
    let err_text = b"@BDC ST\r\nST:01;ER:00;ER:21;TW:03;TR:01;\r\n";
    err_frame[..err_text.len()].copy_from_slice(err_text);
    err_frame[63] = 0xFF;
    let err_st = parse_epson_ascii_bdc_st(&err_frame).unwrap();
    assert!(err_st.is_moving());
    assert_eq!(err_st.error, 0x21);
    assert!(err_st.has_error());

    // Invalid length / terminator / header rejected.
    assert_eq!(
        parse_epson_ascii_bdc_st(&frame[..63]),
        Err(StatusParseError::InvalidLength)
    );
    frame[63] = 0x00;
    assert_eq!(
        parse_epson_ascii_bdc_st(&frame),
        Err(StatusParseError::InvalidHeader)
    );
    assert_eq!(EpsonStatusLayoutKind::from_length(64), None);
}

#[test]
fn parses_epson_bdc_st2_dynamic_92b_91b_and_36b_frames() {
    let mut payload78 = [0u8; 78];
    payload78[0] = 78;
    payload78[1] = 0; // ST = idle
    payload78[3] = 5; // TW = 24 mm
    payload78[4] = 0; // TR = standard
    payload78[12] = 0;
    payload78[13] = 4; // PP = 4

    // 92-byte frame: declared = 80 (1B lead + 78B payload + 1B trailer)
    let mut frame92 = Vec::with_capacity(92);
    frame92.extend_from_slice(b"@BDC ST2\r\n");
    frame92.extend_from_slice(&80u16.to_le_bytes());
    frame92.push(0x00);
    frame92.extend_from_slice(&payload78);
    frame92.push(0x0C);
    assert_eq!(epson_bdc_st2_frame_len(&frame92).unwrap(), 92);
    let st92 = parse_epson_bdc_st2(&frame92).unwrap();
    assert_eq!(st92.layout, EpsonStatusLayoutKind::Binary78);
    assert_eq!(st92.media_width_code, 5);
    assert_eq!(st92.completed_pages, Some(4));
    assert!(st92.is_ready_for_print());

    // 91-byte frame: declared = 79 (1B lead + 78B payload, trailer omitted)
    let mut frame91 = Vec::with_capacity(91);
    frame91.extend_from_slice(b"@BDC ST2\r\n");
    frame91.extend_from_slice(&79u16.to_le_bytes());
    frame91.push(0x00);
    frame91.extend_from_slice(&payload78);
    assert_eq!(epson_bdc_st2_frame_len(&frame91).unwrap(), 91);
    assert_eq!(parse_epson_bdc_st2(&frame91).unwrap(), st92);

    // 36-byte BLE frame: declared = 24 (1B lead + 22B payload + 1B trailer)
    let mut payload22 = [0u8; 22];
    payload22[0] = 22;
    payload22[6] = 3;
    payload22[13] = 2;
    let mut frame36 = Vec::with_capacity(36);
    frame36.extend_from_slice(b"@BDC ST2\r\n");
    frame36.extend_from_slice(&24u16.to_le_bytes());
    frame36.push(0x00);
    frame36.extend_from_slice(&payload22);
    frame36.push(0x00);
    assert_eq!(epson_bdc_st2_frame_len(&frame36).unwrap(), 36);
    let st36 = parse_epson_bdc_st2(&frame36).unwrap();
    assert_eq!(st36.layout, EpsonStatusLayoutKind::Binary22);
    assert_eq!(st36.completed_pages, Some(2));

    // Malformed / truncated frames rejected.
    assert_eq!(
        epson_bdc_st2_frame_len(b"@BDC ST2\r\n\x01\x00"),
        Err(StatusParseError::InvalidLength)
    );
    assert_eq!(
        parse_epson_bdc_st2(&frame92[..91]),
        Err(StatusParseError::InvalidLength)
    );
}

#[test]
fn parses_ql_and_tdrj_helpers_on_brother_32b_status() {
    let mut ql = [0u8; 32];
    ql[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x34, 0x38, 0x30]);
    ql[10] = 62;
    ql[11] = 0x4A; // continuous (high-bit form)
    let st = parse_brother_status(&ql).unwrap();
    assert_eq!(st.ql_media_kind(), Some(BrotherQlMediaKind::Continuous));
    assert!(!st.has_ql_fatal_error());
    assert!(!st.is_ql_busy());
    assert!(!st.ql_is_two_color_roll());
    let exp_ql = ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x38,
        media_type: 0x0A, // normalized form matches 0x4A
        media_width_code: 62,
        media_length_code: 0,
        require_two_color_detected: false,
    };
    assert!(st.matches_expected_ql_media(&exp_ql));

    let exp_ql_bicolor = ExpectedBrotherQlMedia {
        require_two_color_detected: true,
        ..exp_ql.clone()
    };
    assert!(st.matches_expected_ql_roll(&exp_ql_bicolor));
    assert!(!st.matches_expected_ql_media(&exp_ql_bicolor));

    let mut ql_bicolor = ql;
    ql_bicolor[25] = 0x80; // hardware-detected black/red roll
    let st_bicolor = parse_brother_status(&ql_bicolor).unwrap();
    assert!(st_bicolor.ql_is_two_color_roll());
    assert!(st_bicolor.matches_expected_ql_media(&exp_ql_bicolor));

    ql[8] = 0x10; // printer in use -> recoverable busy
    let ql_busy = parse_brother_status(&ql).unwrap();
    assert!(!ql_busy.has_ql_fatal_error());
    assert!(ql_busy.is_ql_busy());

    ql[8] = 0x01; // no media -> fatal
    let ql_fatal = parse_brother_status(&ql).unwrap();
    assert!(ql_fatal.has_ql_fatal_error());
    assert!(!ql_fatal.is_ql_busy());

    let mut tdrj = [0u8; 32];
    tdrj[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x35, 0x42, 0x32]); // CHN country code
    tdrj[11] = 0x00; // unspecified media after power-on is ready on TD/RJ
    let td_st = parse_brother_status(&tdrj).unwrap();
    assert!(!td_st.has_tdrj_fatal_error());
    assert!(!td_st.is_tdrj_busy());
    assert!(td_st.matches_expected_tdrj(&ExpectedBrotherTdRjMedia {
        series_code: 0x35,
        model_code: 0x42,
    }));

    tdrj[22] = 0x05; // waiting for peel -> busy, not fatal
    let td_peel = parse_brother_status(&tdrj).unwrap();
    assert!(!td_peel.has_tdrj_fatal_error());
    assert!(td_peel.is_tdrj_busy());

    tdrj[22] = 0x01; // cover open notification -> fatal
    let td_cover = parse_brother_status(&tdrj).unwrap();
    assert!(td_cover.has_tdrj_fatal_error());
}

#[test]
fn parses_fbpl_8b_extended_status_and_model_reply() {
    let normal = [0x02, 0x40, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A];
    let st = parse_fbpl_extended_status(&normal).unwrap();
    assert_eq!(st.message, FbplMessageState::Normal);
    assert!(st.can_print());
    assert!(!st.has_error());
    assert!(!st.is_active());
    assert!(!st.is_recoverable_busy());

    // Non-blocking warning (paper low + ribbon low) still allows printing.
    let warn = [0x02, 0x40, 0x43, 0x40, 0x40, 0x03, 0x0D, 0x0A];
    let st_warn = parse_fbpl_extended_status(&warn).unwrap();
    assert!(st_warn.paper_low && st_warn.ribbon_low);
    assert!(st_warn.can_print());
    assert!(!st_warn.is_mid_print_fault());

    // Active printing batch -> recoverable busy before start, active during poll.
    let printing = [0x02, 0x50, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A];
    let st_print = parse_fbpl_extended_status(&printing).unwrap();
    assert_eq!(st_print.message, FbplMessageState::PrintingBatch);
    assert!(st_print.is_active());
    assert!(st_print.is_recoverable_busy());
    assert!(!st_print.can_print());
    assert!(!st_print.is_mid_print_fault());

    // Paper jam + head open (0x42 | 0x60 = 0x62 in byte 4).
    let fault = [0x02, 0x45, 0x40, 0x40, 0x62, 0x03, 0x0D, 0x0A];
    let st_fault = parse_fbpl_extended_status(&fault).unwrap();
    assert!(st_fault.paper_jam && st_fault.head_open);
    assert!(st_fault.has_error());
    assert!(st_fault.is_mid_print_fault());
    assert!(!st_fault.is_recoverable_busy());
    assert_eq!(st_fault.short_error(), "打印头舱盖未关");

    // Pause is a mid-print fault and not recoverable busy.
    let paused = [0x02, 0x60, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A];
    let st_pause = parse_fbpl_extended_status(&paused).unwrap();
    assert!(!st_pause.can_print());
    assert!(!st_pause.is_recoverable_busy());
    assert!(st_pause.is_mid_print_fault());

    // Bad framing rejected.
    assert_eq!(
        parse_fbpl_extended_status(&normal[..7]),
        Err(StatusParseError::InvalidLength)
    );
    let mut bad_hdr = normal;
    bad_hdr[0] = 0x00;
    assert_eq!(
        parse_fbpl_extended_status(&bad_hdr),
        Err(StatusParseError::InvalidHeader)
    );

    // Model reply parsing.
    assert_eq!(
        parse_fbpl_model_reply(b"TD-4650TNWBR\r\n").as_deref(),
        Some("TD-4650TNWBR")
    );
    assert_eq!(parse_fbpl_model_reply(b"\r\n\0"), None);
    assert_eq!(parse_fbpl_model_reply(&[0xFF, 0xFE]), None);
}

#[test]
fn brother_dual_bay_pvc_tube_status_bytes_and_precheck_rules() {
    let mut frame = [0u8; 32];
    frame[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x6D, 0x30]);
    frame[10] = 0; // empty tape slot
    frame[11] = 0x00;
    frame[26] = 0x08; // black tube ink
    frame[27] = 0x01; // tube present
    frame[28] = 0x01; // ribbon present
    frame[29] = 0x00; // ribbon healthy

    for model_code in [0x6Bu8, 0x6C, 0x6D] {
        frame[4] = model_code;
        let st = parse_brother_status(&frame).unwrap();
        assert!(st.is_dual_bay_pvc_model());
        assert!(st.is_pvc_tube_bay_ready());
        assert_eq!(st.pt_media_precheck_error(true), None);
        assert_eq!(st.pt_media_precheck_error(false), Some("未装标签带"));
    }

    frame[4] = 0x6D;
    frame[27] = 0x00;
    assert_eq!(
        parse_brother_status(&frame)
            .unwrap()
            .pt_media_precheck_error(true),
        Some("未装标签带")
    );
    frame[11] = 0x01;
    frame[10] = 24;
    assert_eq!(
        parse_brother_status(&frame)
            .unwrap()
            .pt_media_precheck_error(true),
        Some("未装 PVC 套管")
    );
    assert_eq!(
        parse_brother_status(&frame)
            .unwrap()
            .pt_media_precheck_error(false),
        None
    );

    frame[11] = 0x00;
    frame[10] = 0;
    frame[27] = 0x01;
    frame[28] = 0x00;
    assert_eq!(
        parse_brother_status(&frame)
            .unwrap()
            .pt_media_precheck_error(true),
        Some("未装套管碳带")
    );
    frame[28] = 0x01;
    for level in [3u8, 4] {
        frame[29] = level;
        assert_eq!(
            parse_brother_status(&frame)
                .unwrap()
                .pt_media_precheck_error(true),
            Some("套管碳带已用完")
        );
    }

    // Non-dual-bay models never treat empty tape slot as ready for PVC tube.
    frame[4] = 0x70; // PT-P950NW
    frame[29] = 0x00;
    let p950 = parse_brother_status(&frame).unwrap();
    assert!(!p950.is_dual_bay_pvc_model());
    assert!(!p950.is_pvc_tube_bay_ready());
    assert_eq!(p950.pt_media_precheck_error(true), Some("未装标签带"));
}

#[test]
fn brother_ql_dt_rolls_are_recognized_and_isolated_from_dk_and_other_models() {
    let make_ql = |model_code: u8, media_type: u8, width: u8, length: u8| {
        let mut frame = [0u8; 32];
        frame[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x34, model_code, 0x30]);
        frame[10] = width;
        frame[11] = media_type;
        frame[17] = length;
        parse_brother_status(&frame).unwrap()
    };

    // QL-1115NWB (0x34, 0x45) supports all four DT rolls: dt90, dt102, dt102x51, dt102x152.
    let dt90 = make_ql(0x45, 0x8A, 90, 0);
    let dt102 = make_ql(0x45, 0x8A, 102, 0);
    let dt102x51 = make_ql(0x45, 0x8B, 102, 51);
    let dt102x152 = make_ql(0x45, 0x8B, 102, 152);
    let dk102 = make_ql(0x45, 0x0A, 102, 0);
    let dk102_hi = make_ql(0x45, 0x4A, 102, 0);
    let dk102x51 = make_ql(0x45, 0x0B, 102, 51);
    let dk102x51_hi = make_ql(0x45, 0x4B, 102, 51);
    let dk102x152 = make_ql(0x45, 0x0B, 102, 152);

    assert_eq!(dt90.ql_media_kind(), Some(BrotherQlMediaKind::DtContinuous));
    assert_eq!(
        dt102.ql_media_kind(),
        Some(BrotherQlMediaKind::DtContinuous)
    );
    assert_eq!(dt102x51.ql_media_kind(), Some(BrotherQlMediaKind::DtDieCut));
    assert_eq!(
        dt102x152.ql_media_kind(),
        Some(BrotherQlMediaKind::DtDieCut)
    );
    assert!(BrotherQlMediaKind::DtContinuous.is_dt());
    assert!(BrotherQlMediaKind::DtDieCut.is_dt());
    assert!(!BrotherQlMediaKind::Continuous.is_dt());
    assert!(!BrotherQlMediaKind::DieCut.is_dt());
    assert!(dt90.ql_supports_dt_media());
    assert_ne!(dt102.ql_media_kind(), dk102.ql_media_kind());
    assert_ne!(dt102x51.ql_media_kind(), dk102x51.ql_media_kind());

    // Exact expected matching succeeds for each DT roll.
    for (st, mt, w, l) in [
        (dt90, 0x8Au8, 90u8, 0u8),
        (dt102, 0x8A, 102, 0),
        (dt102x51, 0x8B, 102, 51),
        (dt102x152, 0x8B, 102, 152),
    ] {
        let exp = ExpectedBrotherQlMedia {
            series_code: 0x34,
            model_code: 0x45,
            media_type: mt,
            media_width_code: w,
            media_length_code: l,
            require_two_color_detected: false,
        };
        assert!(st.matches_expected_ql_roll(&exp));
        assert!(st.matches_expected_ql_media(&exp));
        assert!(st.same_ql_media(&st));
    }

    // Same-dimension DK vs DT must never match in pre-check or mid-print same_ql_media.
    let exp_dt102 = ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x45,
        media_type: 0x8A,
        media_width_code: 102,
        media_length_code: 0,
        require_two_color_detected: false,
    };
    let exp_dk102 = ExpectedBrotherQlMedia {
        media_type: 0x0A,
        ..exp_dt102.clone()
    };
    assert!(!dk102.matches_expected_ql_roll(&exp_dt102));
    assert!(!dk102_hi.matches_expected_ql_roll(&exp_dt102));
    assert!(!dt102.matches_expected_ql_roll(&exp_dk102));
    assert!(!dt102.same_ql_media(&dk102));
    assert!(!dk102.same_ql_media(&dt102));
    assert!(!dt102.same_ql_media(&dk102_hi));

    let exp_dt102x51 = ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x45,
        media_type: 0x8B,
        media_width_code: 102,
        media_length_code: 51,
        require_two_color_detected: false,
    };
    let exp_dk102x51 = ExpectedBrotherQlMedia {
        media_type: 0x0B,
        ..exp_dt102x51.clone()
    };
    assert!(!dk102x51.matches_expected_ql_roll(&exp_dt102x51));
    assert!(!dk102x51_hi.matches_expected_ql_roll(&exp_dt102x51));
    assert!(!dt102x51.matches_expected_ql_roll(&exp_dk102x51));
    assert!(!dt102x51.same_ql_media(&dk102x51));
    assert!(!dk102x51.same_ql_media(&dt102x51));
    assert!(!dt102x152.same_ql_media(&dk102x152));

    // Non-QL-1115NWB models (e.g. QL-1110NWB 0x44) must reject DT rolls.
    let ql1110_dt102 = make_ql(0x44, 0x8A, 102, 0);
    let exp_ql1110_dt = ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x44,
        media_type: 0x8A,
        media_width_code: 102,
        media_length_code: 0,
        require_two_color_detected: false,
    };
    assert!(!ql1110_dt102.matches_expected_ql_roll(&exp_ql1110_dt));
    assert!(!ql1110_dt102.same_ql_media(&ql1110_dt102));

    // Wire compatibility: ExpectedBrotherQlMedia serializes media_type as a raw u8 byte (no enum).
    let wire = serde_json::to_value(&exp_dt102).unwrap();
    assert_eq!(wire["media_type"], serde_json::json!(0x8A));
    let decoded: ExpectedBrotherQlMedia = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded, exp_dt102);
}
