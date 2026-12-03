use super::*;
use crate::protocol::brother::parse_status;

fn base_frame() -> [u8; 32] {
    let mut f = [0; 32];
    f[..4].copy_from_slice(&[0x80, 0x20, 0x42, 0x30]);
    f[4] = 0x70; // PT-P950NW
    f[5] = 0x30;
    f[6] = 4; // AC adapter
    f[10] = 12;
    f[11] = 1; // Laminated
    f[24] = 1; // White
    f[25] = 8; // Black
    f
}

#[test]
fn table_driven_brother_states_cover_every_documented_and_unknown_code() {
    type Mutate = fn(&mut [u8; 32]);
    let cases: &[(&str, Mutate, &str, &str, StatusSeverity, bool, bool)] = &[
        (
            "idle ready",
            |_| {},
            "ready",
            "就绪",
            StatusSeverity::Ok,
            false,
            false,
        ),
        // error_1 bits
        (
            "error_1 0x01 no media",
            |f| f[8] = 0x01,
            "stopped",
            "未装标签带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x02 end of media",
            |f| f[8] = 0x02,
            "stopped",
            "标签带已用完",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x04 cutter jam",
            |f| f[8] = 0x04,
            "stopped",
            "切刀故障",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x08 weak batteries",
            |f| f[8] = 0x08,
            "stopped",
            "电量不足",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x10 reserved",
            |f| f[8] = 0x10,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x20 reserved",
            |f| f[8] = 0x20,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x40 high voltage",
            |f| f[8] = 0x40,
            "stopped",
            "电源电压过高",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_1 0x80 reserved",
            |f| f[8] = 0x80,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        // error_2 bits
        (
            "error_2 0x01 replace media",
            |f| f[9] = 0x01,
            "stopped",
            "需更换标签带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_2 0x02 expansion buffer full",
            |f| f[9] = 0x02,
            "busy",
            "扩展缓冲已满",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "error_2 0x04 communication error",
            |f| f[9] = 0x04,
            "stopped",
            "通信错误",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_2 0x08 communication buffer full",
            |f| f[9] = 0x08,
            "busy",
            "通信缓冲已满",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "error_2 0x10 cover open",
            |f| f[9] = 0x10,
            "stopped",
            "舱盖未关",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_2 0x20 overheating",
            |f| f[9] = 0x20,
            "stopped",
            "打印头过热",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_2 0x40 black mark",
            |f| f[9] = 0x40,
            "stopped",
            "未检测到黑标",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "error_2 0x80 system error",
            |f| f[9] = 0x80,
            "stopped",
            "系统错误",
            StatusSeverity::Error,
            true,
            false,
        ),
        // extended_error codes
        (
            "extended 0x10 fle end",
            |f| f[7] = 0x10,
            "stopped",
            "FLe 模切旗帜已用完",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x1D high-res error",
            |f| f[7] = 0x1d,
            "stopped",
            "高分辨模式错误",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x1E adapter pull/insert",
            |f| f[7] = 0x1e,
            "stopped",
            "电源插拔异常",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x21 incompatible media",
            |f| f[7] = 0x21,
            "stopped",
            "不兼容标签带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x77 unknown",
            |f| f[7] = 0x77,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        // state_type codes
        (
            "state_type 0x01 completed",
            |f| f[18] = 0x01,
            "busy",
            "打印完成",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "state_type 0x02 error occurred",
            |f| f[18] = 0x02,
            "stopped",
            "设备报错",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "state_type 0x04 turned off",
            |f| f[18] = 0x04,
            "stopped",
            "设备已关机",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "state_type 0x05 notification",
            |f| f[18] = 0x05,
            "busy",
            "状态通知",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "state_type 0x06 phase change",
            |f| f[18] = 0x06,
            "busy",
            "阶段变化",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "state_type 0x09 unknown",
            |f| f[18] = 0x09,
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        // phase_type / phase_number
        (
            "phase (0,1) feeding",
            |f| f[21] = 1,
            "busy",
            "进带中",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "phase (1,0) printing",
            |f| f[19] = 1,
            "busy",
            "打印中",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "phase (1,20) cover open receiving",
            |f| {
                f[19] = 1;
                f[21] = 20;
            },
            "stopped",
            "接收时舱盖打开",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "phase (2,9) unknown",
            |f| {
                f[19] = 2;
                f[21] = 9;
            },
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        // notification_number
        (
            "notification 0x01 cover open",
            |f| {
                f[18] = 0x05;
                f[22] = 0x01;
            },
            "stopped",
            "舱盖未关",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "notification 0x02 cover closed",
            |f| {
                f[18] = 0x05;
                f[22] = 0x02;
            },
            "busy",
            "舱盖已关好",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "notification 0x03 cooling",
            |f| {
                f[18] = 0x05;
                f[22] = 0x03;
            },
            "busy",
            "冷却中",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "notification 0x04 cooling finished",
            |f| {
                f[18] = 0x05;
                f[22] = 0x04;
            },
            "busy",
            "冷却完成",
            StatusSeverity::Info,
            true,
            true,
        ),
        (
            "notification 0x0A unknown",
            |f| {
                f[18] = 0x05;
                f[22] = 0x0a;
            },
            "stopped",
            "未知状态",
            StatusSeverity::Error,
            true,
            false,
        ),
        // media & battery
        (
            "media_type 0x00 absent",
            |f| f[11] = 0x00,
            "stopped",
            "未装标签带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "media_type 0xFF incompatible",
            |f| f[11] = 0xff,
            "stopped",
            "不兼容标签带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "tape_color 0xF0 cleaning",
            |f| f[24] = 0xf0,
            "stopped",
            "已装清洁带",
            StatusSeverity::Warn,
            true,
            false,
        ),
        (
            "tape_color 0xF1 stencil",
            |f| f[24] = 0xf1,
            "stopped",
            "已装模板带",
            StatusSeverity::Warn,
            true,
            false,
        ),
        (
            "media_type 0x16 self-laminating recognized",
            |f| {
                f[10] = 24;
                f[11] = 0x16;
                f[24] = 0x80;
            },
            "ready",
            "就绪",
            StatusSeverity::Ok,
            false,
            false,
        ),
        (
            "media_type 0x12 pvc tube ready with tube and ribbon",
            |f| {
                f[4] = 0x6d; // PT-E850TKW
                f[10] = 35;
                f[11] = 0x12;
                f[24] = 0x70;
                f[26] = 0x08;
                f[27] = 0x01;
                f[28] = 0x01;
            },
            "ready",
            "就绪",
            StatusSeverity::Ok,
            false,
            false,
        ),
        (
            "dual-bay pvc ready with empty tape slot",
            |f| {
                f[4] = 0x6d; // PT-E850TKW
                f[10] = 0;
                f[11] = 0x00;
                f[26] = 0x08;
                f[27] = 0x01;
                f[28] = 0x01;
            },
            "ready",
            "就绪",
            StatusSeverity::Ok,
            false,
            false,
        ),
        (
            "media_type 0x12 missing tube",
            |f| {
                f[4] = 0x6d;
                f[10] = 35;
                f[11] = 0x12;
                f[27] = 0x00;
                f[28] = 0x01;
            },
            "stopped",
            "未装 PVC 套管",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "media_type 0x12 missing tube ribbon",
            |f| {
                f[4] = 0x6d;
                f[10] = 35;
                f[11] = 0x12;
                f[27] = 0x01;
                f[28] = 0x00;
            },
            "stopped",
            "未装套管碳带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "media_type 0x12 depleted tube ribbon",
            |f| {
                f[4] = 0x6d;
                f[10] = 35;
                f[11] = 0x12;
                f[27] = 0x01;
                f[28] = 0x01;
                f[29] = 0x03;
            },
            "stopped",
            "套管碳带已用完",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x14 tube ribbon missing on E850TKW",
            |f| {
                f[4] = 0x6d;
                f[7] = 0x14;
            },
            "stopped",
            "未装套管碳带",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x20 tube not loaded on E850TKW",
            |f| {
                f[4] = 0x6d;
                f[7] = 0x20;
            },
            "stopped",
            "套管未正确装入",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "extended 0x22 tube cutter jam on E850TKW",
            |f| {
                f[4] = 0x6d;
                f[7] = 0x22;
            },
            "stopped",
            "套管切刀故障",
            StatusSeverity::Error,
            true,
            false,
        ),
        (
            "media_type 0x77 unknown",
            |f| f[11] = 0x77,
            "stopped",
            "未知状态",
            StatusSeverity::Warn,
            true,
            false,
        ),
        (
            "battery low non-blocking warn",
            |f| f[6] = 2,
            "ready",
            "就绪",
            StatusSeverity::Warn,
            false,
            false,
        ),
    ];

    for &(name, mutate, category, label, severity, blocking, busy) in cases {
        let mut frame = base_frame();
        mutate(&mut frame);
        let status = parse_status(&frame).unwrap();
        let state = evaluate(&status);
        assert_eq!(state.category, category, "{name}");
        assert_eq!(state.label, label, "{name}");
        assert_eq!(state.severity, severity, "{name}");
        assert_eq!(state.blocking, blocking, "{name}");
        assert_eq!(state.recoverable_busy, busy, "{name}");
        assert!(
            state.label.chars().count() <= 20,
            "{name}: label too long: {}",
            state.label
        );
        assert_eq!(check_ready(&status).is_err(), blocking, "{name}");
    }
}

#[test]
fn fatal_error_takes_precedence_over_busy_and_cooling_passes_mid_print_wait() {
    let mut frame = base_frame();
    frame[8] = 0x02; // End of media
    frame[9] = 0x02; // Buffer full (busy)
    let status = parse_status(&frame).unwrap();
    let state = evaluate(&status);
    assert_eq!(state.category, "stopped");
    assert_eq!(state.label, "标签带已用完");
    assert!(!state.recoverable_busy);
    assert!(check_mid_print(&status).is_err());

    let mut cooling = base_frame();
    cooling[18] = 0x05;
    cooling[22] = 0x03;
    let cooling_status = parse_status(&cooling).unwrap();
    assert_eq!(evaluate(&cooling_status).category, "busy");
    assert_eq!(evaluate(&cooling_status).label, "冷却中");
    assert!(check_mid_print(&cooling_status).is_ok());

    let mut cover = base_frame();
    cover[18] = 0x05;
    cover[22] = 0x01;
    let cover_status = parse_status(&cover).unwrap();
    assert!(
        check_mid_print(&cover_status)
            .unwrap_err()
            .to_string()
            .contains("舱盖未关")
    );
}

#[test]
fn web_only_and_merged_status_handle_empty_and_non_ready() {
    let ready = json!({"device_status": "READY", "web_media_status": "Not Empty"});
    assert_eq!(evaluate_web(&ready).category, "ready");
    assert!(evaluate_web(&ready).issues.is_empty());

    let empty = json!({"device_status": "READY", "web_media_status": "Empty"});
    let state = evaluate_web(&empty);
    assert_eq!(state.category, "stopped");
    assert_eq!(state.label, "未装标签带");
    assert!(state.blocking);

    let cover_open = json!({"device_status": "COVER OPEN", "web_media_status": "Not Empty"});
    let state = evaluate_web(&cover_open);
    assert_eq!(state.category, "stopped");
    assert_eq!(state.label, "舱盖未关");
    assert!(state.blocking);
    assert_eq!(state.issues[0].category.as_deref(), Some("cover_open"));
    assert!(!state.issues[0].action.contains("COVER"));

    let printing = json!({"device_status": "PRINTING", "web_media_status": "Not Empty"});
    let p_state = evaluate_web(&printing);
    assert_eq!(p_state.category, "busy");
    assert_eq!(p_state.label, "打印中");
    assert!(p_state.blocking);
    assert!(p_state.recoverable_busy);
    assert_eq!(p_state.issues[0].category.as_deref(), Some("device_busy"));

    for raw in ["0x7F", "ERROR 0x7F", "SOME VENDOR STATUS", ""] {
        let unknown_web = json!({"device_status": raw, "web_media_status": "Not Empty"});
        let u_state = evaluate_web(&unknown_web);
        assert_eq!(u_state.category, "unknown", "raw={raw:?}");
        assert_eq!(u_state.label, "未知状态", "raw={raw:?}");
        assert!(u_state.blocking);
        assert_eq!(u_state.issues[0].category.as_deref(), Some("unknown_state"));
        assert!(
            !u_state.issues[0].action.contains("0x")
                && !u_state.issues[0].action.contains("VENDOR"),
            "raw={raw:?} leaked into action: {}",
            u_state.issues[0].action
        );
    }

    // Merged status prefers specific SNMP error over generic web status, and catches non-ready web.
    let idle = parse_status(&base_frame()).unwrap();
    let merged = evaluate_merged(&idle, &cover_open);
    assert!(merged.blocking);
    assert_eq!(merged.category, "stopped");
    assert_eq!(merged.label, "舱盖未关");
    let merged_busy = evaluate_merged(&idle, &printing);
    assert_eq!(merged_busy.category, "busy");
    assert!(merged_busy.recoverable_busy);

    let mut end = base_frame();
    end[8] = 0x02;
    let merged_err = evaluate_merged(&parse_status(&end).unwrap(), &ready);
    assert_eq!(merged_err.category, "stopped");
    assert_eq!(merged_err.label, "标签带已用完");
    assert_eq!(merged_err.issues[0].category.as_deref(), Some("media_end"));

    let mut ext_hr = base_frame();
    ext_hr[7] = 0x1d;
    let hr_state = evaluate(&parse_status(&ext_hr).unwrap());
    assert_eq!(
        hr_state.issues[0].category.as_deref(),
        Some("high_res_error")
    );

    let mut ext_pwr = base_frame();
    ext_pwr[7] = 0x1e;
    let pwr_state = evaluate(&parse_status(&ext_pwr).unwrap());
    assert_eq!(
        pwr_state.issues[0].category.as_deref(),
        Some("power_supply_error")
    );

    let mut ext_unk = base_frame();
    ext_unk[7] = 0xff;
    let unk_state = evaluate(&parse_status(&ext_unk).unwrap());
    assert_eq!(unk_state.label, "未知状态");
    assert!(!unk_state.label.contains("代码"));
    assert_eq!(
        unk_state.issues[0].category.as_deref(),
        Some("unknown_state")
    );
}
