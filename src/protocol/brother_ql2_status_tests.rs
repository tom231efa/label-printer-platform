//! Independent unit tests for QL2 (`ql2-bson`) 32-byte status decoding, extended errors,
//! notifications, remaining roll level, model/media lookup, and page progress tracking.
use super::{
    media::{
        MEDIA_720, MEDIA_1280, find_by_id, find_by_status, find_continuous, find_media,
        supported_media,
    },
    models::{
        BROTHER_USB_VID, MODELS, QL_2010, QL_2110, QL_2140NW, QL_2150NWB, QL_4110, QL_4150NWB,
        QL2_SERIES_CODE, find_by_code, find_by_name, find_by_usb_pid,
    },
    status::{
        Ql2ExtendedError, Ql2LoadedMediaKind, Ql2Notification, Ql2PageEvent, Ql2PageProgress,
        Ql2Phase, Ql2StatusType, check_mid_print, check_mid_print_polled, check_ready,
        check_ready_for, decode_errors, decode_loaded_media, evaluate, parse_status,
        parse_status_slice, summarize,
    },
};

fn ready_frame(model_code: u8, media_type: u8, width: u8, length: u8) -> [u8; 32] {
    let mut frame = [0_u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = QL2_SERIES_CODE;
    frame[4] = model_code;
    frame[5] = 0x30;
    frame[10] = width;
    frame[11] = media_type;
    frame[15] = 0x01; // Mode 9 supported
    frame[16] = 0x37; // 100.0% remaining
    frame[17] = length;
    frame[18] = 0x00; // ReplyToRequest
    frame[25] = 0x01; // Monochrome black
    frame
}

#[test]
fn model_and_media_tables_satisfy_head_alignment_invariants() {
    assert_eq!(MODELS.len(), 6);
    for model in MODELS {
        assert_eq!(model.series_code, 0x44);
        assert_eq!(model.line_bytes * 8, model.head_pins as usize);
        assert_eq!(find_by_name(model.name), Some(*model));
        assert_eq!(find_by_name(model.display_name), Some(*model));
        assert_eq!(
            find_by_code(model.series_code, model.model_code),
            Some(*model)
        );
        let pid = model.agent_identifiers.usb.unwrap().pids[0];
        assert_eq!(find_by_usb_pid(BROTHER_USB_VID, pid), Some(*model));
    }

    // Left-alignment invariant: every media entry sums exactly to head_pins
    for entry in MEDIA_720 {
        assert_eq!(
            entry.left_margin_pins + entry.printable_pins + entry.right_margin_pins,
            720,
            "720-pin invariant violated for {}",
            entry.code
        );
    }
    for entry in MEDIA_1280 {
        assert_eq!(
            entry.left_margin_pins + entry.printable_pins + entry.right_margin_pins,
            1_280,
            "1280-pin invariant violated for {}",
            entry.code
        );
    }

    // QL-2010 excludes 54mm, round, and special die-cut (price tag / wristband / self-expiring)
    assert_eq!(supported_media(&QL_2010).len(), 20);
    assert!(find_media(&QL_2010, "54").is_err());
    assert!(find_media(&QL_2010, "12dia").is_err());
    assert!(find_media(&QL_2010, "57x26pricetag").is_err());
    assert!(find_media(&QL_2010, "30x18glasses").is_ok());

    // QL-2110 / 2140NW / 2150NWB support all 26 2-inch single-pass rolls
    for m in [&QL_2110, &QL_2140NW, &QL_2150NWB] {
        assert_eq!(supported_media(m).len(), 26);
        assert!(find_media(m, "54").is_ok());
        assert!(find_media(m, "12dia").is_ok());
        assert!(find_media(m, "47x71selfexpiring").unwrap().energy_up);
        assert!(find_media(m, "62").unwrap().two_color_capable);
        assert!(find_media(m, "103.6").is_err());
    }

    // QL-4110 / 4150NWB support all 30 4-inch single-pass rolls
    for m in [&QL_4110, &QL_4150NWB] {
        assert_eq!(supported_media(m).len(), 30);
        assert_eq!(find_continuous(m, 103).unwrap().code, "103.6");
        assert_eq!(find_media(m, "103x164").unwrap().id, 385);
        assert_eq!(find_by_id(m, 465).unwrap().code, "90");
        assert!(!find_media(m, "62").unwrap().two_color_capable);
    }

    // Alias lookup
    assert_eq!(find_media(&QL_2140NW, "60x86").unwrap().code, "60x87");
    assert_eq!(
        find_by_status(&QL_4150NWB, 0x0A, 104, 0).unwrap().code,
        "103.6"
    );
}

#[test]
fn parses_ready_status_remaining_level_and_mode9_flags() {
    let frame = ready_frame(QL_2150NWB.model_code, 0x0A, 62, 0);
    let parsed = parse_status(&frame).expect("valid QL2 frame");
    assert!(parsed.supports_mode9());
    assert_eq!(parsed.remaining_percent(), Some(100.0));
    assert!(!parsed.is_two_color_roll());

    let summary = summarize(&parsed);
    assert_eq!(summary.model_name, Some("QL-2150NWB"));
    assert_eq!(summary.status_type, Ql2StatusType::ReplyToRequest);
    assert_eq!(summary.phase, Ql2Phase::WaitingToReceive);
    assert_eq!(summary.notification, Ql2Notification::None);
    assert_eq!(summary.extended_error, Ql2ExtendedError::None);
    assert!(summary.can_print);
    assert_eq!(summary.loaded_media.matched_code.as_deref(), Some("62"));

    let media = find_media(&QL_2150NWB, "62").unwrap();
    assert!(check_ready(&parsed).is_ok());
    assert!(check_ready_for(&parsed, &QL_2150NWB, media).is_ok());
    assert!(check_ready_for(&parsed, &QL_2140NW, media).is_err());

    // Remaining roll level boundary checks
    let mut f = frame;
    f[16] = 0x36; // below minimum valid 0x37 -> None
    assert_eq!(parse_status(&f).unwrap().remaining_percent(), None);
    f[16] = 0x9B; // 255 - 155 = 100 -> 50.0%
    assert_eq!(parse_status(&f).unwrap().remaining_percent(), Some(50.0));
    f[16] = 0xFF; // 255 - 255 = 0 -> 0.0%
    assert_eq!(parse_status(&f).unwrap().remaining_percent(), Some(0.0));

    // Bi-color roll marker (byte 25 = 0x81) & Mode 9 disabled (byte 15 = 0x00)
    f[15] = 0x00;
    f[25] = 0x81;
    let parsed2 = parse_status(&f).unwrap();
    assert!(!parsed2.supports_mode9());
    assert!(parsed2.is_two_color_roll());
    assert!(
        decode_loaded_media(&parsed2)
            .display_name
            .contains("（黑红）")
    );
}

#[test]
fn rejects_invalid_status_headers_and_lengths() {
    let mut bad_series = ready_frame(0x34, 0x0A, 62, 0);
    bad_series[3] = 0x34; // legacy ql-g series, not ql2 0x44
    assert!(parse_status(&bad_series).is_err());

    let mut bad_format = ready_frame(0x34, 0x0A, 62, 0);
    bad_format[23] = 0x01;
    assert!(parse_status(&bad_format).is_err());

    assert!(parse_status_slice(&[0_u8; 31]).is_err());
    assert!(parse_status_slice(&[0_u8; 33]).is_err());
}

#[test]
fn decodes_every_error1_error2_and_extended_error_code() {
    // error_1 bits 0..=7
    for bit in 0..8_u8 {
        let mut frame = ready_frame(QL_2140NW.model_code, 0x0A, 62, 0);
        frame[8] = 1_u8 << bit;
        let parsed = parse_status(&frame).unwrap();
        let errs = decode_errors(&parsed);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].field, "error_1");
        assert!(errs[0].known);
        assert_eq!(errs[0].recoverable_busy, bit == 4);
        assert!(evaluate(&parsed).blocking);
    }

    // error_2 documented bits (0,1,2,4,5,6,7) + unknown bit 3
    for bit in 0..8_u8 {
        let mut frame = ready_frame(QL_4150NWB.model_code, 0x0A, 104, 0);
        frame[9] = 1_u8 << bit;
        let parsed = parse_status(&frame).unwrap();
        let errs = decode_errors(&parsed);
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].field, "error_2");
        assert_eq!(errs[0].known, bit != 3);
        assert_eq!(errs[0].recoverable_busy, bit == 1);
        assert!(evaluate(&parsed).blocking);
    }

    // extended_error byte 7 documented codes + unknown
    let documented_ext = [
        0x14, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x26, 0x27, 0x28,
    ];
    for code in documented_ext {
        let mut frame = ready_frame(QL_2140NW.model_code, 0x0A, 62, 0);
        frame[7] = code;
        let parsed = parse_status(&frame).unwrap();
        let errs = decode_errors(&parsed);
        assert_eq!(errs.len(), 1, "expected extended error for 0x{code:02X}");
        assert_eq!(errs[0].field, "extended_error");
        assert!(errs[0].known);
        assert!(!errs[0].recoverable_busy);
        assert!(check_mid_print(&parsed).is_err());
        assert!(check_mid_print_polled(&parsed).is_err());
    }
    let mut unk_ext = ready_frame(QL_2140NW.model_code, 0x0A, 62, 0);
    unk_ext[7] = 0x29;
    let parsed_unk = parse_status(&unk_ext).unwrap();
    let errs_unk = decode_errors(&parsed_unk);
    assert_eq!(errs_unk.len(), 1);
    assert!(!errs_unk[0].known);
}

#[test]
fn decodes_notifications_phases_and_media_states() {
    // Phase (0x01, 0x0014) and (0x01, 0x0000) both map to Printing
    assert_eq!(Ql2Phase::from_bytes(0x01, 0x0014), Ql2Phase::Printing);
    assert_eq!(Ql2Phase::from_bytes(0x01, 0x0000), Ql2Phase::Printing);
    assert_eq!(
        Ql2Phase::from_bytes(0x00, 0x0000),
        Ql2Phase::WaitingToReceive
    );

    // Notification codes
    for (byte, expected) in [
        (0x00, Ql2Notification::None),
        (0x01, Ql2Notification::CoverOpened),
        (0x02, Ql2Notification::CoverClosed),
        (0x03, Ql2Notification::CoolingStarted),
        (0x04, Ql2Notification::CoolingFinished),
        (0x05, Ql2Notification::WaitingForPeeling),
        (0x06, Ql2Notification::PeelingFinished),
        (0x07, Ql2Notification::PrinterPaused),
        (0x0B, Ql2Notification::WaitingForCutting),
        (0x0C, Ql2Notification::CuttingFinished),
        (0x09, Ql2Notification::Unknown(0x09)),
    ] {
        assert_eq!(Ql2Notification::from_byte(byte), expected);
    }

    // No media loaded
    let no_media = parse_status(&ready_frame(QL_2140NW.model_code, 0x00, 0, 0)).unwrap();
    assert_eq!(
        decode_loaded_media(&no_media).kind,
        Ql2LoadedMediaKind::NoMedia
    );
    assert!(check_ready(&no_media).is_err());

    // Die-cut media matching
    let die_cut = parse_status(&ready_frame(QL_2140NW.model_code, 0x0B, 29, 90)).unwrap();
    let loaded = decode_loaded_media(&die_cut);
    assert_eq!(loaded.kind, Ql2LoadedMediaKind::DieCut);
    assert_eq!(loaded.matched_code.as_deref(), Some("29x90"));
}

#[test]
fn tracks_bidirectional_and_polled_page_progress() {
    // 1. Bidirectional notification sequence with cooling + peeling + phase 0x01/0x0014
    let mut progress = Ql2PageProgress::new(2);
    progress.begin_page(1);

    let mut printing = ready_frame(QL_2150NWB.model_code, 0x0A, 62, 0);
    printing[18] = 0x06;
    printing[19] = 0x01;
    printing[20] = 0x00;
    printing[21] = 0x14;
    assert_eq!(
        progress.observe_notification(&parse_status(&printing).unwrap()),
        Ql2PageEvent::InProgress
    );
    assert!(progress.phase_printing_seen);

    let mut cool_start = ready_frame(QL_2150NWB.model_code, 0x0A, 62, 0);
    cool_start[18] = 0x05;
    cool_start[22] = 0x03;
    assert_eq!(
        progress.observe_notification(&parse_status(&cool_start).unwrap()),
        Ql2PageEvent::CoolingStarted
    );
    assert!(progress.cooling);

    let mut cool_end = cool_start;
    cool_end[22] = 0x04;
    assert_eq!(
        progress.observe_notification(&parse_status(&cool_end).unwrap()),
        Ql2PageEvent::CoolingFinished
    );
    assert!(!progress.cooling);

    let mut done = ready_frame(QL_2150NWB.model_code, 0x0A, 62, 0);
    done[18] = 0x01;
    assert_eq!(
        progress.observe_notification(&parse_status(&done).unwrap()),
        Ql2PageEvent::InProgress
    );

    let mut waiting = ready_frame(QL_2150NWB.model_code, 0x0A, 62, 0);
    waiting[18] = 0x06;
    assert_eq!(
        progress.observe_notification(&parse_status(&waiting).unwrap()),
        Ql2PageEvent::PageCompleted
    );
    assert_eq!(progress.completed_pages, 1);

    // 2. Polled sequence: idle before start stays InProgress, busy -> idle completes
    let mut polled = Ql2PageProgress::new(1);
    polled.begin_page(1);
    let idle = parse_status(&ready_frame(QL_2140NW.model_code, 0x0A, 62, 0)).unwrap();
    assert_eq!(polled.observe_polled(&idle), Ql2PageEvent::InProgress);

    let mut busy_in_use = ready_frame(QL_2140NW.model_code, 0x0A, 62, 0);
    busy_in_use[8] = 0x10; // Printer in use (recoverable busy)
    assert_eq!(
        polled.observe_polled(&parse_status(&busy_in_use).unwrap()),
        Ql2PageEvent::InProgress
    );
    assert_eq!(polled.observe_polled(&idle), Ql2PageEvent::PageCompleted);
    assert_eq!(polled.completed_pages, 1);

    // 3. Mid-print fault stops progress immediately
    let mut cover_open = ready_frame(QL_2140NW.model_code, 0x0A, 62, 0);
    cover_open[9] = 0x10;
    assert!(matches!(
        polled.observe_polled(&parse_status(&cover_open).unwrap()),
        Ql2PageEvent::Fault(_)
    ));
}
