//! Unit tests for all documented Epson LabelWorks binary and ASCII status layouts.
use super::*;

fn ascii_bdc_st_frame(payload: &[u8]) -> Vec<u8> {
    assert!(payload.len() <= 63);
    let mut frame = Vec::with_capacity(64);
    frame.extend_from_slice(payload);
    frame.resize(63, b' ');
    frame.push(0xff);
    frame
}

#[test]
fn decodes_8_byte_binary_usb_status_with_ei_translation_and_rejects_malformed_frames() {
    // Documented 8-byte layout: [0]=0x08, [1]=ST, [2]=ER, [3]=TW, [4]=TR, [5]=EI, [6..7]=reserved.
    let idle = [0x08, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00];
    let st = parse_status_8b("LW-600P", &idle).unwrap();
    assert_eq!(st.model, "LW-600P");
    assert_eq!(st.status, 0);
    assert_eq!(st.error, 0);
    assert_eq!(st.media_width_code, 5);
    assert_eq!(st.media_width_mm, Some(24));
    assert_eq!(st.media_type, 0);
    assert_eq!(st.media_type_name, "常规标签带");
    assert_eq!(st.completed_pages, 0);
    assert_eq!(st.classification(), "ready");
    assert!(st.warnings.is_empty());
    assert!(!st.raw_fields.contains_key("PP"));
    assert!(!st.raw_fields.contains_key("TO"));

    // Official desktop driver EI bitmask priority translation when byte [2] is nonzero.
    for (tw, ei, expected_er) in [
        (0x05, 0x02, 0x01), // CutterError
        (0x05, 0x80, 0x21), // CoverOpen
        (0x00, 0x00, 0x06), // NoTapeCartridge (TW == 0)
        (0x05, 0x20, 0x23), // PowerOffCancel
        (0x05, 0x10, 0x20), // PrinterCancel
        (0x05, 0x08, 0x22), // LowVoltage
        (0x05, 0x01, 0x30), // TapeFeedError
        (0x05, 0x04, 0x15), // HeadOverheated
    ] {
        let frame = [0x08, 0x00, 0x01, tw, 0x00, ei, 0x00, 0x00];
        let st_err = parse_status_8b("LW-900P", &frame).unwrap();
        assert_eq!(st_err.error, expected_er, "tw={tw:#x} ei={ei:#x}");
        assert_eq!(st_err.raw_fields["EI"], u32::from(ei));
        assert_eq!(st_err.classification(), "stopped");
        let eval = status::evaluate(&st_err);
        assert_eq!(eval.issues[0].code, format!("ER:{expected_er}"));
        if expected_er != 0x01 {
            assert_eq!(st_err.raw_fields.get("ER_RAW"), Some(&1));
        } else {
            assert!(!st_err.raw_fields.contains_key("ER_RAW"));
        }
    }

    // Priority: CutterError (0x02) beats CoverOpen (0x80), and CoverOpen beats TW == 0.
    assert_eq!(
        parse_status_8b("LW-600P", &[8, 0, 1, 0, 0, 0x82, 0, 0])
            .unwrap()
            .error,
        0x01
    );
    assert_eq!(
        parse_status_8b("LW-600P", &[8, 0, 1, 0, 0, 0x80, 0, 0])
            .unwrap()
            .error,
        0x21
    );

    // Fallback when ER != 0 and no EI bit / TW==0 matches: keep raw ER, never clear to 0.
    let direct_er = parse_status_8b("LW-600P", &[8, 0, 0x21, 5, 0, 0, 0, 0]).unwrap();
    assert_eq!(direct_er.error, 0x21);
    assert!(!direct_er.raw_fields.contains_key("ER_RAW"));

    // When ER == 0, stale EI bits do not synthesize an error.
    let no_err = parse_status_8b("LW-600P", &[8, 0, 0, 5, 0, 0x80, 0, 0]).unwrap();
    assert_eq!(no_err.error, 0);
    assert_eq!(no_err.classification(), "ready");

    // Nonzero reserved byte warns.
    let reserved = [0x08, 0x00, 0x00, 0x04, 0x00, 0x00, 0x01, 0x00];
    assert!(
        parse_status_8b("PEARLabel 270", &reserved)
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("状态异常"))
    );

    // Wrong length, wrong header byte, or non-8B/BT-only model rejected.
    assert!(parse_status_8b("LW-600P", &idle[..7]).is_err());
    assert!(parse_status_8b("LW-600P", &[0x09, 0, 0, 5, 0, 0, 0, 0]).is_err());
    assert!(parse_status_8b("LW-C410", &idle).is_err());
    assert!(parse_status_8b("LW-C610", &idle).is_err());
    assert!(parse_status_8b("Pro100", &idle).is_err());
}

#[test]
fn decodes_64_byte_ascii_bdc_st_bluetooth_status() {
    // Documented 64-byte Bluetooth Classic Q-command reply: "@BDC ST\r\n" + key:hex pairs + 0xFF.
    let frame =
        ascii_bdc_st_frame(b"@BDC ST\r\nST:00;ER:00;TW:04;TR:00;EI:00;TO:00;IR:01;RR:02;EJ:00;");
    assert_eq!(frame.len(), 64);

    let st = parse_status_ascii_bdc_st("LW-C410", &frame).unwrap();
    assert_eq!(st.status, 0);
    assert_eq!(st.error, 0);
    assert_eq!(st.error_remain, 0);
    assert_eq!(st.media_width_code, 4);
    assert_eq!(st.media_width_mm, Some(18));
    assert_eq!(st.media_type, 0);
    assert_eq!(st.raw_fields["IR"], 1);
    assert_eq!(st.raw_fields["RR"], 2);
    assert_eq!(st.raw_fields["TO"], 0);
    assert!(!st.raw_fields.contains_key("ER2"));
    assert_eq!(st.completed_pages, 0);
    assert_eq!(st.classification(), "ready");

    // Error byte sets error only (no synthetic ER2), so evaluate() reports a single fatal issue.
    let err_frame = ascii_bdc_st_frame(b"@BDC ST\r\nST:00;ER:21;TW:03;TR:00;EI:00;");
    let st_err = parse_status_ascii_bdc_st("LW-600P", &err_frame).unwrap();
    assert_eq!((st_err.error, st_err.error_remain), (0x21, 0));
    assert!(!st_err.raw_fields.contains_key("ER2"));
    let eval = status::evaluate(&st_err);
    assert_eq!(eval.category, "stopped");
    assert_eq!(eval.issues.len(), 1);
    assert_eq!(eval.issues[0].code, "ER:33");

    // Truncated frames, missing 0xFF terminator, missing fields, wrong prefix, or USB-only model rejected.
    assert!(
        parse_status_ascii_bdc_st("LW-600P", b"@BDC ST\r\nST:00;ER:00;TW:03;TR:00;\xff").is_err()
    );
    let mut no_ff = frame.clone();
    no_ff[63] = b' ';
    assert!(parse_status_ascii_bdc_st("LW-C410", &no_ff).is_err());
    assert!(
        parse_status_ascii_bdc_st("LW-600P", &ascii_bdc_st_frame(b"@BDC ST\r\nST:00;ER:00;"))
            .is_err()
    );
    assert!(
        parse_status_ascii_bdc_st(
            "LW-600P",
            &ascii_bdc_st_frame(b"INVALID\r\nST:00;ER:00;TW:05;TR:00;")
        )
        .is_err()
    );
    assert!(parse_status_ascii_bdc_st("LW-700", &frame).is_err());
    assert!(parse_status_ascii_bdc_st("Pro100", &frame).is_err());
}

#[test]
fn decodes_22_byte_ble_status_with_er2_packed_to_ts_and_tw_at_offset_6() {
    // Documented 22-byte BLE/USB layout (official driver & LW-Print SDK):
    // [0]=22, [1]=ST, [2]=ER, [3]=ER2, [4]=EI2, [5]=EJ2, [6]=TW, [7]=TR, [8]=packed TO/TS,
    // [9]=T8S, [10]=T8O, [11]=T8T, [12..13]=PP(BE), [14..17]=RB(BE), [18]=WA, [19]=VER, [20..21]=RES(BE).
    let mut frame = [0u8; 22];
    frame[0] = 22;
    frame[1] = 2; // Printing
    frame[2] = 0; // ER
    frame[3] = 0; // ER2
    frame[4] = 0x01; // EI2
    frame[5] = 0x02; // EJ2
    frame[6] = 0x05; // TW = 24 mm (NOT offset 3!)
    frame[7] = 0x00; // TR = Normal (NOT offset 4!)
    frame[8] = 0x01; // TS = 0x01, TO = 0x00
    frame[9] = 0x09; // T8S
    frame[10] = 0x00; // T8O
    frame[11] = 0x03; // T8T
    frame[12..14].copy_from_slice(&0x0007_u16.to_be_bytes()); // PP = 7
    frame[14..18].copy_from_slice(&0x0000_4000_u32.to_be_bytes()); // RB = 16384
    frame[18] = 0x00; // WA
    frame[19] = 0x02; // VER
    frame[20..22].copy_from_slice(&360_u16.to_be_bytes()); // RES = 360

    let st = parse_status_22b("LW-C650", &frame).unwrap();
    assert_eq!(st.status, 2);
    assert_eq!((st.error, st.error_remain), (0, 0));
    assert_eq!(st.media_width_code, 5);
    assert_eq!(st.media_width_mm, Some(24));
    assert_eq!(st.media_type, 0);
    assert_eq!(st.completed_pages, 7);
    assert_eq!(st.receive_buffer_bytes, 16_384);
    assert_eq!(st.raw_fields["TO"], 0x00);
    assert_eq!(st.raw_fields["TS"], 0x01);
    assert_eq!(st.raw_fields["T8S"], 0x09);
    assert_eq!(st.raw_fields["T8O"], 0x00);
    assert_eq!(st.raw_fields["T8T"], 0x03);
    assert_eq!(st.raw_fields["VER"], 0x02);
    assert_eq!(st.raw_fields["RES"], 360);
    assert_eq!(st.classification(), "busy");
    assert!(st.warnings.is_empty());

    // ER alone reports a single ER issue (no duplicated ER2).
    let mut er_only = frame;
    er_only[1] = 0;
    er_only[2] = 0x21;
    er_only[3] = 0x00;
    let st_er = parse_status_22b("LW-C650", &er_only).unwrap();
    assert_eq!((st_er.error, st_er.error_remain), (0x21, 0));
    let eval_er = status::evaluate(&st_er);
    assert_eq!(eval_er.category, "stopped");
    assert_eq!(eval_er.issues.len(), 1);
    assert_eq!(eval_er.issues[0].code, "ER:33");

    // Byte [3] is ER2 (retained error), NOT TW and NOT reserved: stops the device even when ER == 0.
    let mut er2_only = frame;
    er2_only[1] = 0;
    er2_only[2] = 0;
    er2_only[3] = 0x21; // CoverOpen retained error
    er2_only[6] = 0x04; // Actual TW = 18 mm
    let st_er2 = parse_status_22b("LW-C630", &er2_only).unwrap();
    assert_eq!(st_er2.media_width_code, 4);
    assert_eq!(st_er2.media_width_mm, Some(18));
    assert_eq!((st_er2.error, st_er2.error_remain), (0, 0x21));
    let eval_er2 = status::evaluate(&st_er2);
    assert_eq!(eval_er2.category, "stopped");
    assert_eq!(eval_er2.issues.len(), 1);
    assert_eq!(eval_er2.issues[0].code, "ER2:33");
    assert!(st_er2.validate_ready(18).is_err());

    // Byte [8] bit 0x40 unpacks to TO bit 0x80 (width confirmation required) and masks TS with 0x3F.
    let mut width_unconfirmed = frame;
    width_unconfirmed[1] = 0;
    width_unconfirmed[8] = 0x41; // bit 0x40 -> TO=0x80, low bits -> TS=0x01
    let st_to = parse_status_22b("LW-C650", &width_unconfirmed).unwrap();
    assert_eq!(st_to.raw_fields["TS"], 0x01);
    assert_eq!(st_to.raw_fields["TO"], 0x80);
    assert!(
        st_to
            .validate_ready(24)
            .unwrap_err()
            .to_string()
            .contains("确认带宽")
    );

    assert!(parse_status_22b("LW-C650", &frame[..21]).is_err());
    let mut bad_len = frame;
    bad_len[0] = 20;
    assert!(parse_status_22b("LW-C650", &bad_len).is_err());
    assert!(parse_status_22b("LW-Z5000", &frame).is_err());
}

#[test]
fn unwraps_bdc_st2_frames_dynamically_and_rejects_mismatched_lengths_or_models() {
    // 36-byte BLE @BDC ST2 frame: 10B prefix + LE u16(24) + 1B lead + 22B status + 1B trailer.
    let mut inner22 = [0u8; 22];
    inner22[0] = 22;
    inner22[6] = 0x03; // TW = 12 mm
    inner22[12..14].copy_from_slice(&4_u16.to_be_bytes());
    let mut ble_frame = Vec::with_capacity(36);
    ble_frame.extend_from_slice(b"@BDC ST2\r\n");
    ble_frame.extend_from_slice(&24_u16.to_le_bytes());
    ble_frame.push(b';');
    ble_frame.extend_from_slice(&inner22);
    ble_frame.push(0x00);
    assert_eq!(ble_frame.len(), 36);
    assert_eq!(bdc_st2_frame_len(&ble_frame[..12]).unwrap(), 36);

    let st_ble = parse_status_bdc_st2("LW-Z730", &ble_frame).unwrap();
    assert_eq!(st_ble.media_width_mm, Some(12));
    assert_eq!(st_ble.completed_pages, 4);
    assert_eq!(st_ble.classification(), "ready");

    // 92-byte BT2 @BDC ST2 frame (standard wire length): 10B prefix + LE u16(80) + 1B ';' + 78B + 1B.
    let mut inner78 = [0u8; 78];
    inner78[0] = 78;
    inner78[3] = 0x05; // TW = 24 mm
    inner78[12..14].copy_from_slice(&9_u16.to_be_bytes());
    inner78[21] = 0x09; // T8S
    let mut bt2_92 = Vec::with_capacity(92);
    bt2_92.extend_from_slice(b"@BDC ST2\r\n");
    bt2_92.extend_from_slice(&80_u16.to_le_bytes());
    bt2_92.push(b';');
    bt2_92.extend_from_slice(&inner78);
    bt2_92.push(0x00);
    assert_eq!(bt2_92.len(), 92);
    assert_eq!(bdc_st2_frame_len(&bt2_92[..12]).unwrap(), 92);

    let st_bt2 = parse_status_bdc_st2("LW-C610", &bt2_92).unwrap();
    assert_eq!(st_bt2.media_width_mm, Some(24));
    assert_eq!(st_bt2.completed_pages, 9);
    assert_eq!(st_bt2.raw_fields["T8S"], 0x09);

    // 91-byte BT2 frame (trailer omitted) accepted ONLY when declared == 79.
    let mut bt2_91 = Vec::with_capacity(91);
    bt2_91.extend_from_slice(b"@BDC ST2\r\n");
    bt2_91.extend_from_slice(&79_u16.to_le_bytes());
    bt2_91.push(b';');
    bt2_91.extend_from_slice(&inner78);
    assert_eq!(bt2_91.len(), 91);
    assert_eq!(bdc_st2_frame_len(&bt2_91[..12]).unwrap(), 91);
    assert_eq!(
        parse_status_bdc_st2("LW-C610", &bt2_91)
            .unwrap()
            .completed_pages,
        9
    );

    // Declared length mismatch MUST be rejected (91B claiming declared=80, or 92B claiming 79).
    let truncated_91_claiming_80 = &bt2_92[..91];
    assert!(parse_status_bdc_st2("LW-C610", truncated_91_claiming_80).is_err());
    let mut padded_92_claiming_79 = bt2_91.clone();
    padded_92_claiming_79.push(0x00);
    assert!(parse_status_bdc_st2("LW-C610", &padded_92_claiming_79).is_err());
    assert!(parse_status_bdc_st2("LW-Z730", &ble_frame[..35]).is_err());

    // Cross-model / cross-transport rejection.
    assert!(parse_status_bdc_st2("LW-C630", &bt2_92).is_err());
    assert!(parse_status_bdc_st2("LW-C610", &ble_frame).is_err());
    assert!(parse_status_bdc_st2("LW-Z5000", &bt2_92).is_err());
    assert!(parse_status_bdc_st2("Pro100", &ble_frame).is_err());
}

#[test]
fn decodes_12_byte_pro100_status_widths_precut_flag_and_error_translation() {
    // 12-byte Pro100 layout: [0]=12, [1]=ST, [2]=ER, [3]=TW, [4]=TR, [5]=flags_lo,
    // [6..7]=reserved, [8]=PRO_OPT, [9]=IR, [10]=reserved, [11]=flags_hi.
    for (tw_code, expected_mm) in [(0x22, 24), (0x21, 50), (0x23, 100)] {
        let frame = [12, 0, 0, tw_code, 0, 0, 0, 0, 0, 0x07, 0, 0];
        let st = parse_status_12b("Pro100", &frame).unwrap();
        assert_eq!(st.media_width_code, tw_code);
        assert_eq!(st.media_width_mm, Some(expected_mm));
        assert_eq!(st.raw_fields["IR"], 0x07);
        assert_eq!(st.raw_fields["PRO_OPT"], 0x00);
        assert!(!st.raw_fields.contains_key("TO"));
        assert_eq!(st.classification(), "ready");
        assert!(st.warnings.is_empty());
        st.validate_ready(expected_mm).unwrap();
    }

    // Byte [8] bit 0x80 is 100 mm pre-cut label (NOT width confirmation): allowed on 100 mm,
    // rejected on unsupported widths (e.g., 50 mm).
    let precut = [12, 0, 0, 0x23, 0, 0, 0, 0, 0x80, 0x01, 0, 0];
    let st_precut = parse_status_12b("Pro100", &precut).unwrap();
    assert_eq!(st_precut.raw_fields["PRO_OPT"], 0x80);
    assert!(!st_precut.raw_fields.contains_key("TO"));
    st_precut.validate_ready(100).unwrap();
    assert!(!st_precut.media_constraints().unwrap().half_cut_allowed);
    let bad_precut =
        parse_status_12b("Pro100", &[12, 0, 0, 0x21, 0, 0, 0, 0, 0x80, 0x01, 0, 0]).unwrap();
    let err_msg = bad_precut.validate_ready(50).unwrap_err().to_string();
    assert!(err_msg.contains("当前耗材暂不支持打印"), "got: {err_msg}");
    assert!(!err_msg.contains("确认带宽"), "got: {err_msg}");

    // Pro100 rejects standard 24 mm code 0x05, and non-Pro100 models reject wide 24 mm code 0x22.
    let pro_bad_tw = parse_status_12b("Pro100", &[12, 0, 0, 0x05, 0, 0, 0, 0, 0, 1, 0, 0]).unwrap();
    assert!(pro_bad_tw.validate_width(24).is_err());
    let mut z5000_bad_tw = [0u8; 78];
    z5000_bad_tw[0] = 78;
    z5000_bad_tw[3] = 0x22;
    let z5000_st = parse_status_20_78("LW-Z5000", &z5000_bad_tw).unwrap();
    assert!(z5000_st.validate_width(24).is_err());

    // Error flag translation when byte [2] is nonzero.
    for (tw, f5, f11, expected_er) in [
        (0x23, 0x02, 0x00, 0x01), // CutterError
        (0x23, 0x80, 0x00, 0x21), // CoverOpen
        (0x00, 0x00, 0x00, 0x06), // NoTapeCartridge (TW == 0)
        (0x23, 0x20, 0x00, 0x23), // PowerOffCancel
        (0x23, 0x10, 0x00, 0x20), // PrinterCancel
        (0x23, 0x08, 0x00, 0x22), // LowVoltage
        (0x23, 0x01, 0x00, 0x30), // TapeFeedError
        (0x23, 0x04, 0x00, 0x15), // HeadOverheated
        (0x23, 0x00, 0x10, 0x44), // TemperatureError
        (0x23, 0x00, 0x08, 0x45), // InsufficientParameters
        (0x23, 0x00, 0x40, 0x42), // TapeEnd
        (0x23, 0x00, 0x80, 0x40), // InkRibbonSlack
        (0x23, 0x00, 0x20, 0x43), // CutLabelError
    ] {
        let frame = [12, 0, 0x01, tw, 0, f5, 0, 0, 0, 0, 0, f11];
        let st = parse_status_12b("PEARLabel 400iXL", &frame).unwrap();
        assert_eq!(st.error, expected_er, "tw={tw:#x} f5={f5:#x} f11={f11:#x}");
        assert_eq!(st.classification(), "stopped");
    }

    // Priority: CutterError (bit 1 of [5]) beats CoverOpen (bit 7 of [5]) and TapeEnd ([11]).
    let multi = [12, 0, 0x01, 0x23, 0, 0x82, 0, 0, 0, 0, 0, 0x40];
    assert_eq!(parse_status_12b("Pro100", &multi).unwrap().error, 0x01);

    // When byte [2] == 0, flag bits do not synthesize an error.
    let no_err = [12, 0, 0x00, 0x23, 0, 0x80, 0, 0, 0, 0, 0, 0x40];
    assert_eq!(parse_status_12b("Pro100", &no_err).unwrap().error, 0);

    assert!(parse_status_12b("Pro100", &[12; 11]).is_err());
    assert!(parse_status_12b("LW-600P", &[12, 0, 0, 0x23, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn dispatcher_enforces_model_layout_and_rejects_cross_transport_frames() {
    let usb8 = [8, 0, 0, 5, 0, 0, 0, 0];
    let ascii64 = ascii_bdc_st_frame(b"@BDC ST\r\nST:00;ER:00;TW:05;TR:00;");
    let pro12 = [12, 0, 0, 0x23, 0, 0, 0, 0, 0, 0x03, 0, 0];
    let mut ble22 = [0u8; 22];
    ble22[0] = 22;
    ble22[6] = 0x04;
    let mut ble36 = Vec::with_capacity(36);
    ble36.extend_from_slice(b"@BDC ST2\r\n");
    ble36.extend_from_slice(&24_u16.to_le_bytes());
    ble36.push(b';');
    ble36.extend_from_slice(&ble22);
    ble36.push(0x00);
    let mut bin78 = [0u8; 78];
    bin78[0] = 78;
    bin78[3] = 0x05;
    let mut bt2_92 = Vec::with_capacity(92);
    bt2_92.extend_from_slice(b"@BDC ST2\r\n");
    bt2_92.extend_from_slice(&80_u16.to_le_bytes());
    bt2_92.push(b';');
    bt2_92.extend_from_slice(&bin78);
    bt2_92.push(0x00);

    // Accepted combinations.
    assert_eq!(
        parse_status_for_model("LW-600P", &usb8)
            .unwrap()
            .media_width_mm,
        Some(24)
    );
    assert_eq!(
        parse_status_for_model("LW-600P", &ascii64)
            .unwrap()
            .media_width_mm,
        Some(24)
    );
    assert_eq!(
        parse_status_for_model("LW-C410", &ascii64)
            .unwrap()
            .media_width_mm,
        Some(24)
    );
    assert_eq!(
        parse_status_for_model("LW-C610", &bt2_92)
            .unwrap()
            .media_width_mm,
        Some(24)
    );
    assert_eq!(
        parse_status_for_model("LW-C610", &bin78)
            .unwrap()
            .media_width_mm,
        Some(24)
    );
    assert_eq!(
        parse_status_for_model("LW-C610", &ascii64)
            .unwrap()
            .media_width_mm,
        Some(24)
    );
    assert_eq!(
        parse_status_for_model("Pro100", &pro12)
            .unwrap()
            .media_width_mm,
        Some(100)
    );
    assert_eq!(
        parse_status_for_model("LW-C630", &ble22)
            .unwrap()
            .media_width_mm,
        Some(18)
    );
    assert_eq!(
        parse_status_for_model("LW-C630", &ble36)
            .unwrap()
            .media_width_mm,
        Some(18)
    );
    assert_eq!(
        parse_status_for_model("LW-Z5000", &bin78)
            .unwrap()
            .media_width_mm,
        Some(24)
    );

    // Rejected cross-model / cross-transport combinations.
    assert!(parse_status_for_model("Pro100", &ascii64).is_err());
    assert!(parse_status_for_model("Pro100", &ble36).is_err());
    assert!(parse_status_for_model("LW-Z5000", &ascii64).is_err());
    assert!(parse_status_for_model("LW-Z5000", &bt2_92).is_err());
    assert!(parse_status_for_model("LW-Z5000", &ble36).is_err());
    assert!(parse_status_for_model("LW-C630", &bt2_92).is_err());
    assert!(parse_status_for_model("LW-C630", &ascii64).is_err());
    assert!(parse_status_for_model("LW-C610", &ble36).is_err());
    assert!(parse_status_for_model("LW-C610", &usb8).is_err());
    assert!(parse_status_for_model("LW-C410", &usb8).is_err());
    assert!(parse_status_for_model("LW-700", &ascii64).is_err());
}

#[test]
fn big_roll_warning_clears_for_opened_die_cut_specs_and_stays_for_unopened_big_rolls() {
    let make_78b = |tw: u8, tr: u8, br: u8, btk: u16| {
        let mut raw = [0u8; 78];
        raw[0] = 78;
        raw[3] = tw;
        raw[4] = tr;
        raw[33] = br;
        raw[58] = tw;
        raw[59..61].copy_from_slice(&btk.to_be_bytes());
        raw
    };

    // Opened big-roll die-cut specs on L4_78b (LW-Z5000 / LW-Z5010): no unsupported warning.
    for model in ["LW-Z5000", "LW-Z5010"] {
        for btk in 100u16..=105 {
            let st = parse_status_20_78(model, &make_78b(7, 151, 1, btk)).unwrap();
            assert!(st.is_big_roll, "{model} BTK={btk}");
            assert!(
                !st.warnings.iter().any(|w| w.contains("暂不支持打印")),
                "{model} BTK={btk} warnings={:?}",
                st.warnings
            );
        }
    }

    // Unopened big rolls MUST retain the unsupported warning.
    for (label, model, raw) in [
        ("continuous big roll", "LW-Z5000", make_78b(7, 0, 1, 0)),
        ("unknown BTK 0", "LW-Z5000", make_78b(7, 151, 1, 0)),
        ("unknown BTK 99", "LW-Z5000", make_78b(7, 151, 1, 99)),
        ("unknown BTK 106", "LW-Z5000", make_78b(7, 151, 1, 106)),
        (
            "non-50mm big roll die-cut",
            "LW-Z5000",
            make_78b(6, 151, 1, 100),
        ),
        (
            "non-L4_78b model LW-C610",
            "LW-C610",
            make_78b(7, 151, 1, 100),
        ),
    ] {
        let st = parse_status_20_78(model, &raw).unwrap();
        assert!(st.is_big_roll, "{label}");
        assert!(
            st.warnings
                .iter()
                .any(|w| w.contains("当前为大卷耗材，暂不支持打印")),
            "{label}: warnings={:?}",
            st.warnings
        );
    }
}
