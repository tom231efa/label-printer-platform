//! Unit tests for pure 32-byte Brother TD / RJ status decoding and `DeviceState` evaluation
//! covering every error bit, battery format, country code, phase, notification, and status type.
use super::{
    models::{BatteryFormat, find_model},
    status::{
        BatteryLevel, BatteryStatus, MediaKind, STATUS_FRAME_LEN, check_mid_print, check_ready,
        decode_battery, describe_errors, evaluate, notification_name, parse_status, phase_name,
        status_type_name,
    },
};
use crate::protocol::device_state::StatusSeverity;

fn base_frame(model_name: &str) -> [u8; STATUS_FRAME_LEN] {
    let model = find_model(model_name).unwrap();
    let mut f = [0_u8; STATUS_FRAME_LEN];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = model.series_code;
    f[4] = model.model_code;
    f[5] = 0x30;
    f[6] = match model.capabilities.battery_format {
        BatteryFormat::None => 0x00,
        BatteryFormat::Legacy0To4 => 0x04,
        BatteryFormat::Td23xxByte6 => 0x30,
        BatteryFormat::RjModern | BatteryFormat::RjModernWithNoBattery => 0x30,
    };
    f[10] = 58;
    f[11] = 0x4A;
    f[14] = 0x3F;
    f[15] = model.capabilities.expected_mode_byte.unwrap_or(0x00);
    f
}

#[test]
fn parses_country_codes_and_rejects_malformed_frames() {
    // td-g-modern accepts 30h / 31h / 32h.
    for country in [0x30_u8, 0x31, 0x32] {
        let mut f = base_frame("TD-4550DNWB");
        f[5] = country;
        let parsed = parse_status(&f).unwrap();
        assert_eq!(parsed.country_code, country);
        assert_eq!(evaluate(&parsed).category, "ready");
    }
    let mut bad_country_modern = base_frame("TD-4550DNWB");
    bad_country_modern[5] = 0x33;
    assert!(parse_status(&bad_country_modern).is_err());

    // td-g-2000 and rj-g reject 31h / 32h.
    for name in ["TD-2120N", "RJ-4250WB"] {
        let mut f = base_frame(name);
        f[5] = 0x31;
        assert!(parse_status(&f).is_err(), "{name}");
    }

    // Wrong length, wrong header, unknown model, non-zero expansion byte rejected.
    assert!(parse_status(&[0_u8; 31]).is_err());
    let mut bad_hdr = base_frame("TD-2120N");
    bad_hdr[2] = 0x43;
    assert!(parse_status(&bad_hdr).is_err());
    let mut bad_model = base_frame("TD-2120N");
    bad_model[4] = 0xFF;
    assert!(parse_status(&bad_model).is_err());
    let mut bad_exp = base_frame("TD-2120N");
    bad_exp[23] = 0x01;
    assert!(parse_status(&bad_exp).is_err());
}

#[test]
fn decodes_all_error_1_and_error_2_bits_per_family_and_subseries() {
    // td-g-2000: error_1 bits {0, 1, 4}, error_2 bits {0, 2, 4, 6, 7}.
    for bit in 0..8_u8 {
        let mask = 1_u8 << bit;
        let mut f = base_frame("TD-2120N");
        f[8] = mask;
        let s = parse_status(&f).unwrap();
        let errs = describe_errors(&s);
        assert_eq!(errs.len(), 1);
        let expected_known = matches!(bit, 0 | 1 | 4);
        assert_eq!(errs[0].known, expected_known, "td2000 e1 bit {bit}");
        let state = evaluate(&s);
        assert!(state.blocking);
        assert_eq!(state.recoverable_busy, bit == 4);
        assert!(check_ready(&s).is_err());
        assert!(check_mid_print(&s).is_err());

        let mut f2 = base_frame("TD-2120N");
        f2[9] = mask;
        let s2 = parse_status(&f2).unwrap();
        let errs2 = describe_errors(&s2);
        assert_eq!(
            errs2[0].known,
            matches!(bit, 0 | 2 | 4 | 6 | 7),
            "td2000 e2 bit {bit}"
        );
        assert!(evaluate(&s2).blocking);
    }

    // td-g-modern TD-23xxD: error_1 {1, 2, 3, 5}, error_2 {1, 2, 4, 5, 6, 7}.
    for bit in 0..8_u8 {
        let mask = 1_u8 << bit;
        let mut f = base_frame("TD-2350D (300 dpi)");
        f[8] = mask;
        let errs = describe_errors(&parse_status(&f).unwrap());
        assert_eq!(
            errs[0].known,
            matches!(bit, 1 | 2 | 3 | 5),
            "td23xx e1 bit {bit}"
        );

        let mut f2 = base_frame("TD-2350D (300 dpi)");
        f2[9] = mask;
        let s2 = parse_status(&f2).unwrap();
        let errs2 = describe_errors(&s2);
        assert_eq!(
            errs2[0].known,
            matches!(bit, 1 | 2 | 4 | 5 | 6 | 7),
            "td23xx e2 bit {bit}"
        );
        assert_eq!(evaluate(&s2).recoverable_busy, bit == 1);
    }

    // td-g-modern TD-4xxx Gen1 (TD-4420DN): NO overheat (e2 bit 5) and NO system error (e2 bit 7).
    for bit in 0..8_u8 {
        let mask = 1_u8 << bit;
        let mut f = base_frame("TD-4420DN");
        f[8] = mask;
        assert_eq!(
            describe_errors(&parse_status(&f).unwrap())[0].known,
            matches!(bit, 1 | 2 | 5),
            "td4 gen1 e1 bit {bit}"
        );
        let mut f2 = base_frame("TD-4420DN");
        f2[9] = mask;
        assert_eq!(
            describe_errors(&parse_status(&f2).unwrap())[0].known,
            matches!(bit, 1 | 2 | 4 | 6),
            "td4 gen1 e2 bit {bit}"
        );
    }

    // td-g-modern TD-4xxx Gen2 (TD-4555DNWB): HAS overheat (e2 bit 5), NO system error (e2 bit 7).
    let mut f_hot = base_frame("TD-4555DNWB");
    f_hot[9] = 0x20;
    assert!(describe_errors(&parse_status(&f_hot).unwrap())[0].known);
    let mut f_sys = base_frame("TD-4555DNWB");
    f_sys[9] = 0x80;
    assert!(!describe_errors(&parse_status(&f_sys).unwrap())[0].known);

    // rj-g: error_1 {1, 3, 5}, error_2 {1, 2, 4, 5, 6, 7}.
    for bit in 0..8_u8 {
        let mask = 1_u8 << bit;
        let mut f = base_frame("RJ-4250WB");
        f[8] = mask;
        assert_eq!(
            describe_errors(&parse_status(&f).unwrap())[0].known,
            matches!(bit, 1 | 3 | 5),
            "rj e1 bit {bit}"
        );
        let mut f2 = base_frame("RJ-4250WB");
        f2[9] = mask;
        assert_eq!(
            describe_errors(&parse_status(&f2).unwrap())[0].known,
            matches!(bit, 1 | 2 | 4 | 5 | 6 | 7),
            "rj e2 bit {bit}"
        );
    }

    // Non-zero extended error is flagged as fatal unknown error.
    let mut f_ext = base_frame("RJ-3250WB");
    f_ext[7] = 0x19;
    let s_ext = parse_status(&f_ext).unwrap();
    assert!(!describe_errors(&s_ext)[0].known);
    assert!(evaluate(&s_ext).blocking);

    // td-g-4000 (TD-4100N): error_1 bit 7 (fan) and error_2 bit 3 (raster/image error) are known.
    let mut f_fan = base_frame("TD-4100N");
    f_fan[8] = 0x80;
    let fan_errs = describe_errors(&parse_status(&f_fan).unwrap());
    assert!(fan_errs[0].known && fan_errs[0].label == "风扇故障");
    let mut f_img = base_frame("TD-4100N");
    f_img[9] = 0x08;
    let img_errs = describe_errors(&parse_status(&f_img).unwrap());
    assert!(img_errs[0].known && img_errs[0].label == "图像生成错误");
}

#[test]
fn decodes_all_battery_and_power_formats() {
    // Pure AC (TD-4xxxD).
    assert_eq!(
        decode_battery(BatteryFormat::None, 0x00),
        BatteryStatus::AcOnly
    );
    assert_eq!(
        decode_battery(BatteryFormat::None, 0x01),
        BatteryStatus::Unknown { raw: 0x01 }
    );

    // Legacy 0..=4 (TD-2000, RJ-2xxx, RJ-3150).
    assert_eq!(
        decode_battery(BatteryFormat::Legacy0To4, 0x00),
        BatteryStatus::Battery {
            level: BatteryLevel::Full,
            ac_connected: false
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::Legacy0To4, 0x01),
        BatteryStatus::Battery {
            level: BatteryLevel::Half,
            ac_connected: false
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::Legacy0To4, 0x02),
        BatteryStatus::Battery {
            level: BatteryLevel::Low,
            ac_connected: false
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::Legacy0To4, 0x03),
        BatteryStatus::Battery {
            level: BatteryLevel::NeedsCharge,
            ac_connected: false
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::Legacy0To4, 0x04),
        BatteryStatus::AcAdapter
    );
    assert_eq!(
        decode_battery(BatteryFormat::Legacy0To4, 0x05),
        BatteryStatus::Unknown { raw: 0x05 }
    );

    // TD-23xxD byte 6.
    for (byte, expected) in [
        (
            0x20,
            BatteryStatus::Battery {
                level: BatteryLevel::Full,
                ac_connected: false,
            },
        ),
        (
            0x22,
            BatteryStatus::Battery {
                level: BatteryLevel::Half,
                ac_connected: false,
            },
        ),
        (
            0x23,
            BatteryStatus::Battery {
                level: BatteryLevel::Low,
                ac_connected: false,
            },
        ),
        (
            0x24,
            BatteryStatus::Battery {
                level: BatteryLevel::NeedsCharge,
                ac_connected: false,
            },
        ),
        (
            0x30,
            BatteryStatus::Battery {
                level: BatteryLevel::Full,
                ac_connected: true,
            },
        ),
        (
            0x32,
            BatteryStatus::Battery {
                level: BatteryLevel::Half,
                ac_connected: true,
            },
        ),
        (
            0x33,
            BatteryStatus::Battery {
                level: BatteryLevel::Low,
                ac_connected: true,
            },
        ),
        (
            0x34,
            BatteryStatus::Battery {
                level: BatteryLevel::NeedsCharge,
                ac_connected: true,
            },
        ),
        (0x37, BatteryStatus::NoBattery { ac_connected: true }),
        (0x21, BatteryStatus::Unknown { raw: 0x21 }),
    ] {
        assert_eq!(
            decode_battery(BatteryFormat::Td23xxByte6, byte),
            expected,
            "0x{byte:02X}"
        );
    }

    // RJ-32xx (no bit-7 no-battery) vs RJ-42xx (supports 7 = no battery).
    assert_eq!(
        decode_battery(BatteryFormat::RjModern, 0x20),
        BatteryStatus::Battery {
            level: BatteryLevel::Full,
            ac_connected: false
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::RjModern, 0x31),
        BatteryStatus::Battery {
            level: BatteryLevel::Overcharged,
            ac_connected: true
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::RjModern, 0x23),
        BatteryStatus::Battery {
            level: BatteryLevel::Low,
            ac_connected: false
        }
    );
    assert_eq!(
        decode_battery(BatteryFormat::RjModern, 0x37),
        BatteryStatus::Unknown { raw: 0x37 }
    );
    assert_eq!(
        decode_battery(BatteryFormat::RjModernWithNoBattery, 0x37),
        BatteryStatus::NoBattery { ac_connected: true }
    );
    assert_eq!(
        decode_battery(BatteryFormat::RjModernWithNoBattery, 0x00),
        BatteryStatus::Unknown { raw: 0x00 }
    );

    // Low battery emits non-blocking warning while still ready.
    let mut low_rj = base_frame("RJ-3250WB");
    low_rj[6] = 0x23;
    let state = evaluate(&parse_status(&low_rj).unwrap());
    assert_eq!(state.category, "ready");
    assert_eq!(state.severity, StatusSeverity::Warn);
    assert!(!state.blocking);
    assert_eq!(state.issues[0].label, "电量偏低");
}

#[test]
fn decodes_media_types_phases_notifications_and_status_types() {
    // MediaKind::Unspecified (0x00) is NOT fatal on TD / RJ before host sends ESC i U w 01.
    let mut f = base_frame("TD-4550DNWB");
    f[10] = 0;
    f[11] = 0x00;
    let s0 = parse_status(&f).unwrap();
    assert_eq!(s0.media_kind, MediaKind::Unspecified);
    assert!(check_ready(&s0).is_ok());

    f[11] = 0x4B;
    assert_eq!(parse_status(&f).unwrap().media_kind, MediaKind::DieCut);
    f[11] = 0x99;
    let s_unk = parse_status(&f).unwrap();
    assert_eq!(s_unk.media_kind, MediaKind::Unknown(0x99));
    let eval_unk = evaluate(&s_unk);
    assert_eq!(eval_unk.category, "ready");
    assert!(!eval_unk.blocking);
    assert_eq!(eval_unk.severity, StatusSeverity::Warn);
    assert_eq!(
        eval_unk.issues[0].category.as_deref(),
        Some("device_advisory")
    );

    // Status types, phases, notifications helpers.
    assert_eq!(status_type_name(0x00), Some("状态响应"));
    assert_eq!(status_type_name(0x01), Some("打印完成"));
    assert_eq!(status_type_name(0x02), Some("设备报错"));
    assert_eq!(status_type_name(0x04), Some("设备已关机"));
    assert_eq!(status_type_name(0x05), Some("设备通知"));
    assert_eq!(status_type_name(0x06), Some("阶段变更"));
    assert_eq!(status_type_name(0x99), None);
    assert_eq!(phase_name(0x00, 0x0000), Some("等待接收"));
    assert_eq!(phase_name(0x01, 0x0000), Some("打印中"));
    assert_eq!(phase_name(0x02, 0x0000), None);
    for code in [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x07] {
        assert!(notification_name(code).is_some());
    }

    // Phase printing is recoverable_busy; mid-print accepts 0x06 printing.
    let mut printing = base_frame("TD-2350D (203 dpi)");
    printing[18] = 0x06;
    printing[19] = 0x01;
    let sp = parse_status(&printing).unwrap();
    let eval_p = evaluate(&sp);
    assert!(eval_p.blocking && eval_p.recoverable_busy);
    assert!(check_mid_print(&sp).is_ok());

    // Notification 0x01 cover open is fatal on TD-23xx & RJ; 0x07 pause is unknown on RJ.
    let mut cover = base_frame("RJ-4250WB");
    cover[18] = 0x05;
    cover[22] = 0x01;
    let sc = parse_status(&cover).unwrap();
    assert!(evaluate(&sc).blocking && !evaluate(&sc).recoverable_busy);
    assert!(check_mid_print(&sc).is_err());

    let mut rj_pause = base_frame("RJ-4250WB");
    rj_pause[18] = 0x05;
    rj_pause[22] = 0x07;
    assert!(check_mid_print(&parse_status(&rj_pause).unwrap()).is_err());

    // Notification 0x05 uses linerless wording on linerless models.
    let mut liner = base_frame("TD-4555DNWBF");
    liner[18] = 0x05;
    liner[22] = 0x05;
    let sl = parse_status(&liner).unwrap();
    assert_eq!(evaluate(&sl).label, "等待裁切取标");
    assert!(check_mid_print(&sl).is_ok());

    // State type 0x04 (turned off) and 0x02 (error) fail mid-print.
    let mut off = base_frame("TD-2120N");
    off[18] = 0x04;
    assert!(check_mid_print(&parse_status(&off).unwrap()).is_err());
    let mut err_only = base_frame("TD-2120N");
    err_only[18] = 0x02;
    assert!(check_mid_print(&parse_status(&err_only).unwrap()).is_err());
}

#[test]
fn unknown_battery_byte_serializes_round_trips_and_remains_printable() {
    for (model_name, raw_battery) in [
        ("RJ-4255WB", 0x00_u8),
        ("RJ-3250WB", 0x37_u8),
        ("TD-4550DNWB", 0x01_u8),
        ("TD-2120N", 0x05_u8),
        ("TD-2350D (300 dpi)", 0x21_u8),
    ] {
        let mut frame = base_frame(model_name);
        frame[6] = raw_battery;
        frame[11] = 0x99;
        let parsed = parse_status(&frame).unwrap();
        let state = evaluate(&parsed);
        assert_eq!(state.category, "ready", "{model_name}");
        assert!(!state.blocking, "{model_name}");
        assert_eq!(state.severity, StatusSeverity::Warn, "{model_name}");
        assert!(check_ready(&parsed).is_ok(), "{model_name}");

        let serialized = serde_json::to_value(&parsed)
            .unwrap_or_else(|e| panic!("{model_name} status must serialize: {e}"));
        assert_eq!(serialized["battery"]["kind"], "unknown", "{model_name}");
        assert_eq!(serialized["battery"]["raw"], raw_battery, "{model_name}");
        let decoded: super::status::TdRjStatus = serde_json::from_value(serialized)
            .unwrap_or_else(|e| panic!("{model_name} status must deserialize: {e}"));
        assert_eq!(decoded, parsed, "{model_name}");
    }
}
