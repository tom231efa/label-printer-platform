//! Exhaustive pure status decoder tests for `<ESC>!?`, `<ESC>!S`, `~!T`, and SNMP values.

use super::status::*;
use crate::protocol::{device_state::StatusSeverity, snmp};

fn frame_8b(b1: u8, b2: u8, b3: u8, b4: u8) -> [u8; 8] {
    [0x02, b1, b2, b3, b4, 0x03, 0x0D, 0x0A]
}

#[test]
fn immediate_1byte_covers_every_bit_and_documented_combination() {
    let normal = FbplImmediateStatus::decode(0x00);
    assert!(normal.is_normal());
    assert!(normal.can_print());
    assert!(!normal.has_error());
    assert_eq!(normal.consumables().paper, FbplConsumableLevel::Ok);
    assert_eq!(normal.consumables().ribbon, FbplConsumableLevel::Ok);
    let st = normal.evaluate();
    assert_eq!(st.category, "ready");
    assert!(!st.blocking);

    // Individual bits from FBPL Command Reference v14 p. 93.
    let cases = [
        (
            0x01,
            "stopped",
            "打印头舱盖未关",
            true,
            false,
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Ok,
        ),
        (
            0x02,
            "stopped",
            "卡纸",
            true,
            false,
            FbplConsumableLevel::Jam,
            FbplConsumableLevel::Ok,
        ),
        (
            0x04,
            "stopped",
            "缺纸",
            true,
            false,
            FbplConsumableLevel::Empty,
            FbplConsumableLevel::Ok,
        ),
        (
            0x08,
            "stopped",
            "缺碳带",
            true,
            false,
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Empty,
        ),
        (
            0x10,
            "stopped",
            "已暂停",
            true,
            false,
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Ok,
        ),
        (
            0x20,
            "busy",
            "打印中",
            true,
            true,
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Ok,
        ),
        (
            0x40,
            "stopped",
            "未知状态",
            true,
            false,
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Ok,
        ),
        (
            0x80,
            "stopped",
            "其他故障",
            true,
            false,
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Ok,
        ),
    ];
    for (raw, cat, label, blocking, rec_busy, paper, ribbon) in cases {
        let s = FbplImmediateStatus::decode(raw);
        assert!(!s.can_print(), "raw 0x{raw:02X}");
        let eval = s.evaluate();
        assert_eq!(eval.category, cat, "raw 0x{raw:02X}");
        assert_eq!(eval.label, label, "raw 0x{raw:02X}");
        assert_eq!(eval.blocking, blocking, "raw 0x{raw:02X}");
        assert_eq!(eval.recoverable_busy, rec_busy, "raw 0x{raw:02X}");
        assert_eq!(s.consumables().paper, paper, "raw 0x{raw:02X}");
        assert_eq!(s.consumables().ribbon, ribbon, "raw 0x{raw:02X}");
    }

    // Combined byte 0x0D = Out of ribbon (0x08) | Out of paper (0x04) | Head opened (0x01).
    let combo = FbplImmediateStatus::decode(0x0D);
    assert!(combo.head_open && combo.out_of_paper && combo.out_of_ribbon);
    assert!(!combo.paper_jam);
    assert_eq!(combo.consumables().paper, FbplConsumableLevel::Empty);
    assert_eq!(combo.consumables().ribbon, FbplConsumableLevel::Empty);
    assert_eq!(combo.evaluate().issues.len(), 3);
}

#[test]
fn extended_8byte_covers_every_message_warning_error_and_official_combined_example() {
    let normal = FbplExtendedStatus::decode(&frame_8b(0x40, 0x40, 0x40, 0x40)).unwrap();
    assert!(normal.can_print());
    assert!(!normal.has_error());
    assert!(!normal.is_active());
    assert_eq!(normal.evaluate().category, "ready");
    assert!(normal.check_mid_print().is_ok());

    // Byte 1: every documented message state (FBPL v14 p. 100).
    let msg_cases = [
        (
            0x60,
            FbplMessageState::Pause,
            "stopped",
            "已暂停",
            false,
            false,
        ),
        (
            0x42,
            FbplMessageState::BackingLabel,
            "busy",
            "回纸中",
            true,
            true,
        ),
        (
            0x43,
            FbplMessageState::Cutting,
            "busy",
            "裁切中",
            true,
            true,
        ),
        (
            0x45,
            FbplMessageState::PrinterError,
            "stopped",
            "设备报错",
            false,
            false,
        ),
        (
            0x46,
            FbplMessageState::FormFeed,
            "busy",
            "进纸中",
            true,
            true,
        ),
        (
            0x4B,
            FbplMessageState::WaitingPrintKey,
            "stopped",
            "等待按键",
            false,
            false,
        ),
        (
            0x4C,
            FbplMessageState::WaitingTakeLabel,
            "busy",
            "等待取走标签",
            true,
            true,
        ),
        (
            0x50,
            FbplMessageState::PrintingBatch,
            "busy",
            "打印中",
            true,
            true,
        ),
        (
            0x57,
            FbplMessageState::Imaging,
            "busy",
            "成像中",
            true,
            true,
        ),
        (
            0x5F,
            FbplMessageState::Unknown(0x5F),
            "stopped",
            "未知状态",
            false,
            false,
        ),
    ];
    for (b1, expected_msg, cat, label, active, mid_ok) in msg_cases {
        let s = FbplExtendedStatus::decode(&frame_8b(b1, 0x40, 0x40, 0x40)).unwrap();
        assert_eq!(s.message, expected_msg);
        assert_eq!(s.is_active(), active);
        assert!(!s.can_print());
        assert_eq!(s.check_mid_print().is_ok(), mid_ok);
        let eval = s.evaluate();
        assert_eq!(eval.category, cat);
        assert_eq!(eval.label, label);
    }

    // Byte 2: warnings (non-blocking paper/ribbon low & unhealthy dots; busy RS-232 full; unknown bit).
    let low_media = FbplExtendedStatus::decode(&frame_8b(0x40, 0x43, 0x40, 0x40)).unwrap();
    assert!(low_media.paper_low && low_media.ribbon_low);
    assert!(low_media.can_print());
    assert_eq!(low_media.consumables().paper, FbplConsumableLevel::Low);
    assert_eq!(low_media.consumables().ribbon, FbplConsumableLevel::Low);
    let eval_low = low_media.evaluate();
    assert_eq!(eval_low.category, "ready");
    assert_eq!(eval_low.severity, StatusSeverity::Warn);
    assert!(!eval_low.blocking);
    assert_eq!(eval_low.issues.len(), 2);

    let unhealthy = FbplExtendedStatus::decode(&frame_8b(0x40, 0x60, 0x40, 0x40)).unwrap();
    assert!(unhealthy.unhealthy_dots && unhealthy.can_print());
    let eval_unhealthy = unhealthy.evaluate();
    assert_eq!(eval_unhealthy.category, "ready");
    assert!(!eval_unhealthy.blocking);
    assert_eq!(eval_unhealthy.issues[0].label, "打印头存在坏点");
    assert_eq!(
        eval_unhealthy.issues[0].category.as_deref(),
        Some("device_advisory")
    );

    let reserved_warn = FbplExtendedStatus::decode(&frame_8b(0x40, 0x44, 0x40, 0x40)).unwrap();
    assert!(reserved_warn.reserved_warning && reserved_warn.can_print());
    let eval_reserved = reserved_warn.evaluate();
    assert_eq!(eval_reserved.category, "ready");
    assert!(!eval_reserved.blocking);
    assert_eq!(
        eval_reserved.issues[0].category.as_deref(),
        Some("device_advisory")
    );

    let rs232 = FbplExtendedStatus::decode(&frame_8b(0x40, 0x48, 0x40, 0x40)).unwrap();
    assert!(rs232.rs232_buffer_full && !rs232.can_print());
    assert_eq!(rs232.evaluate().category, "busy");
    assert!(rs232.evaluate().recoverable_busy);

    let bad_warn = FbplExtendedStatus::decode(&frame_8b(0x40, 0x50, 0x40, 0x40)).unwrap();
    assert_ne!(bad_warn.unknown_warning_bits, 0);
    assert!(!bad_warn.can_print());
    assert_eq!(bad_warn.evaluate().category, "stopped");

    // Byte 3: error 1 bits (FBPL v14 p. 100).
    for (b3, label) in [
        (0x41, "打印头过热"),
        (0x42, "电机过热"),
        (0x44, "打印头故障"),
        (0x48, "切刀故障"),
        (0x50, "内存不足"),
        (0x60, "未知状态"),
    ] {
        let s = FbplExtendedStatus::decode(&frame_8b(0x45, 0x40, b3, 0x40)).unwrap();
        assert!(s.has_error() && !s.can_print());
        assert_eq!(s.evaluate().label, label);
        assert_eq!(s.check_mid_print().unwrap_err().to_string(), label);
    }

    // Byte 4: error 2 bits + official FBPL v14 p. 101 combined example `0x42 | 0x60 = 0x62`.
    for (b4, label, paper, ribbon) in [
        (
            0x41,
            "缺纸",
            FbplConsumableLevel::Empty,
            FbplConsumableLevel::Ok,
        ),
        (
            0x42,
            "卡纸",
            FbplConsumableLevel::Jam,
            FbplConsumableLevel::Ok,
        ),
        (
            0x44,
            "缺碳带",
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Empty,
        ),
        (
            0x48,
            "碳带卡住",
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Jam,
        ),
        (
            0x60,
            "打印头舱盖未关",
            FbplConsumableLevel::Ok,
            FbplConsumableLevel::Ok,
        ),
    ] {
        let s = FbplExtendedStatus::decode(&frame_8b(0x45, 0x40, 0x40, b4)).unwrap();
        assert!(s.has_error());
        assert_eq!(s.evaluate().label, label);
        assert_eq!(s.consumables().paper, paper);
        assert_eq!(s.consumables().ribbon, ribbon);
    }

    let official_combo = FbplExtendedStatus::decode(&frame_8b(0x45, 0x40, 0x40, 0x62)).unwrap();
    assert!(official_combo.head_open && official_combo.paper_jam);
    assert!(!official_combo.paper_empty && !official_combo.ribbon_empty);
    assert_eq!(official_combo.evaluate().issues.len(), 2);
}

#[test]
fn extended_frame_rejects_malformed_delimiters() {
    assert!(FbplExtendedStatus::decode(&[0x02, 0x40, 0x40, 0x40]).is_err());
    assert!(FbplExtendedStatus::decode(&[0x00, 0x40, 0x40, 0x40, 0x40, 0x03, 0x0D, 0x0A]).is_err());
    assert!(FbplExtendedStatus::decode(&[0x02, 0x40, 0x40, 0x40, 0x40, 0x04, 0x0D, 0x0A]).is_err());
    assert!(FbplExtendedStatus::decode(&[0x02, 0x40, 0x40, 0x40, 0x40, 0x03, 0x0A, 0x0A]).is_err());
}

#[test]
fn model_response_and_snmp_status_decoding() {
    let (raw, spec) = parse_model_response(b"TD-4650TNWBR\r\n").unwrap();
    assert_eq!(raw, "TD-4650TNWBR");
    assert_eq!(spec.unwrap().name, "TD-4650TNWBR");
    assert!(parse_model_response(b"\r\n").is_err());
    assert!(parse_model_response(b"\x01BAD").is_err());

    // SNMP Integer, 1-byte OctetString, and 2-char ASCII hex OctetString.
    assert!(
        decode_snmp_status_value(&snmp::Value::Integer(0x00))
            .unwrap()
            .is_normal()
    );
    assert!(
        decode_snmp_status_value(&snmp::Value::Integer(0x20))
            .unwrap()
            .printing
    );
    assert!(
        decode_snmp_status_value(&snmp::Value::Bytes(vec![0x04]))
            .unwrap()
            .out_of_paper
    );
    let hex = decode_snmp_status_value(&snmp::Value::Bytes(b"0A\r\n".to_vec())).unwrap();
    assert!(hex.out_of_ribbon && hex.paper_jam);

    assert!(decode_snmp_status_value(&snmp::Value::Integer(256)).is_err());
    assert!(decode_snmp_status_value(&snmp::Value::Bytes(b"ZZ".to_vec())).is_err());
    assert!(decode_snmp_status_value(&snmp::Value::Bytes(Vec::new())).is_err());
}
