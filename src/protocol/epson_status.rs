//! Unified status and error table for Epson LabelWorks LW-Print UDP status blocks.
//! Only status/error meanings backed by repository evidence are named; undocumented codes are
//! explicitly classified as unknown and never treated as ready.
use super::{EpsonStatus, media_name};
use crate::protocol::device_state::{DeviceState, StatusIssue, StatusSeverity};
use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy)]
pub struct StRule {
    pub code: u8,
    pub official_name: &'static str,
    pub label: &'static str,
    pub action: &'static str,
    pub severity: StatusSeverity,
    pub recoverable_busy: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct ErRule {
    pub code: u8,
    pub official_name: &'static str,
    pub label: &'static str,
    pub action: &'static str,
    pub category: &'static str,
}

const fn er(
    code: u8,
    official_name: &'static str,
    label: &'static str,
    action: &'static str,
    category: &'static str,
) -> ErRule {
    ErRule {
        code,
        official_name,
        label,
        action,
        category,
    }
}

/// Documented PrintCoreStatus values with known names or documented classification groups.
pub const ST_NAMED_TABLE: &[StRule] = &[
    StRule {
        code: 0,
        official_name: "Idle",
        label: "就绪",
        action: "",
        severity: StatusSeverity::Ok,
        recoverable_busy: false,
    },
    StRule {
        code: 1,
        official_name: "Tape feeding",
        label: "进带中",
        action: "正在进带，请稍候",
        severity: StatusSeverity::Info,
        recoverable_busy: true,
    },
    StRule {
        code: 2,
        official_name: "Printing",
        label: "打印中",
        action: "正在打印，请稍候",
        severity: StatusSeverity::Info,
        recoverable_busy: true,
    },
    StRule {
        code: 3,
        official_name: "Data sending",
        label: "数据发送中",
        action: "正在接收数据，请稍候",
        severity: StatusSeverity::Info,
        recoverable_busy: true,
    },
    StRule {
        code: 4,
        official_name: "Tape feeding end",
        label: "进带结束",
        action: "进带即将结束，请稍候",
        severity: StatusSeverity::Info,
        recoverable_busy: true,
    },
    StRule {
        code: 5,
        official_name: "Printing end",
        label: "打印结束",
        action: "打印即将结束，请稍候",
        severity: StatusSeverity::Info,
        recoverable_busy: true,
    },
];

/// Every documented Epson LabelWorks device error, by its status byte value.
pub const ER_TABLE: &[ErRule] = &[
    er(
        0x01,
        "CutterError",
        "切刀故障",
        "请关机检查切刀并清除卡带",
        "cutter_fault",
    ),
    er(
        0x06,
        "NoTapeCartridge",
        "未装标签带",
        "请装入标签带",
        "no_media",
    ),
    er(
        0x15,
        "HeadOverheated",
        "打印头过热",
        "请等待打印头冷却",
        "overheat",
    ),
    er(
        0x20,
        "PrinterCancel",
        "已在设备上取消",
        "已在设备上停止",
        "device_canceled",
    ),
    er(0x21, "CoverOpen", "舱盖未关", "请关好舱盖", "cover_open"),
    er(
        0x22,
        "LowVoltage",
        "电压不足",
        "请检查电源或电池",
        "low_battery",
    ),
    er(
        0x23,
        "PowerOffCancel",
        "关机中止打印",
        "请开机后重新打印",
        "power_off",
    ),
    er(
        0x24,
        "TapeEjectError",
        "出带异常",
        "请清除出口处的标签带",
        "paper_jam",
    ),
    er(
        0x30,
        "TapeFeedError",
        "送带异常",
        "请理顺标签带后重新装入",
        "paper_jam",
    ),
    er(
        0x40,
        "InkRibbonSlack",
        "碳带松弛",
        "请收紧碳带后重新装入",
        "paper_jam",
    ),
    er(
        0x41,
        "InkRibbonShort",
        "碳带不足",
        "请更换标签带",
        "media_end",
    ),
    er(0x42, "TapeEnd", "标签带已用完", "请更换标签带", "media_end"),
    er(
        0x43,
        "CutLabelError",
        "模切标签定位异常",
        "请重新装入模切标签带",
        "paper_jam",
    ),
    er(
        0x44,
        "TemperatureError",
        "环境温度过高",
        "请在适宜温度下使用",
        "overheat",
    ),
    er(
        0x45,
        "InsufficientParameters",
        "打印参数不完整",
        "请重新发送任务",
        "settings_conflict",
    ),
    er(
        0x50,
        "HalfCutterBladeNotSet",
        "未装半切刀片",
        "请装上半切刀片",
        "cutter_fault",
    ),
    er(
        0x51,
        "FullCutterBladeNotSet",
        "未装全切刀片",
        "请装上全切刀片",
        "cutter_fault",
    ),
    er(
        0x52,
        "HalfCutterBladeOff",
        "半切刀片脱落",
        "请重新装好半切刀片",
        "cutter_fault",
    ),
    er(
        0x53,
        "FullCutterBladeOff",
        "全切刀片脱落",
        "请重新装好全切刀片",
        "cutter_fault",
    ),
    er(
        0x54,
        "WinderCoverOpen",
        "复卷机舱盖未关",
        "请关好复卷机舱盖",
        "cover_open",
    ),
    er(
        0x55,
        "VinylTapeTemperatureError",
        "乙烯基带温度异常",
        "请在适宜温度下使用",
        "overheat",
    ),
    er(
        0x56,
        "WinderError",
        "复卷机故障",
        "请检查复卷机",
        "hardware_fault",
    ),
    er(
        0x57,
        "HalfCutAllCut",
        "半切时切断标签带",
        "请检查半切刀片和设置",
        "cutter_fault",
    ),
    er(
        0x58,
        "BigrollRecognitionAbnormality",
        "大卷带识别异常",
        "请重新装入大卷带",
        "media_mismatch",
    ),
    er(
        0x59,
        "BigrollNonCompliant",
        "大卷带不适用",
        "请更换适用的大卷带",
        "media_mismatch",
    ),
    er(
        0x5c,
        "StopPrintingByAutoPowerOff",
        "自动关机中止打印",
        "请开机后重新打印",
        "power_off",
    ),
    er(
        0x5d,
        "StopPrintingByPowerSupplyChange",
        "电源切换中止打印",
        "请检查供电后重新打印",
        "power_supply_error",
    ),
    er(
        0x5e,
        "WinderSet",
        "已装复卷机",
        "当前任务不能使用复卷机，请取下",
        "winder_remove",
    ),
    er(
        0x5f,
        "WinderNotSet",
        "未装复卷机",
        "当前任务需要复卷机，请装上",
        "winder_install",
    ),
    er(
        0x60,
        "WinderHalfCutAllCut",
        "复卷时半切切断标签带",
        "请检查半切刀片和设置",
        "cutter_fault",
    ),
];

pub fn is_busy_st(code: u8) -> bool {
    matches!(code, 1..=6 | 16..=19 | 72..=75)
}

pub fn is_waiting_operation_st(code: u8) -> bool {
    matches!(code, 32 | 34)
}

pub fn is_known_st(code: u8) -> bool {
    code == 0 || is_busy_st(code) || is_waiting_operation_st(code)
}

pub fn lookup_st(code: u8) -> Option<&'static StRule> {
    ST_NAMED_TABLE.iter().find(|rule| rule.code == code)
}

pub fn lookup_er(code: u8) -> Option<&'static ErRule> {
    ER_TABLE.iter().find(|rule| rule.code == code)
}

fn push_unique(issues: &mut Vec<StatusIssue>, issue: StatusIssue) {
    if !issues.iter().any(|existing| existing.code == issue.code) {
        issues.push(issue);
    }
}

fn describe_error_code(code: u8, _ei: Option<u32>, _ej: Option<u32>) -> StatusIssue {
    if let Some(rule) = lookup_er(code) {
        StatusIssue::with_category(
            format!("ER:{code}"),
            rule.label,
            StatusSeverity::Error,
            rule.action,
            rule.category,
        )
    } else {
        eprintln!("epson unknown ER code: 0x{code:02X} ({code})");
        StatusIssue::with_category(
            format!("ER:{code}"),
            "未知状态",
            StatusSeverity::Error,
            "请检查设备状态并重新同步",
            "unknown_state",
        )
    }
}

fn describe_retained_error(code: u8, _ei2: Option<u32>, _ej2: Option<u32>) -> StatusIssue {
    if let Some(rule) = lookup_er(code) {
        StatusIssue::with_category(
            format!("ER2:{code}"),
            format!("保留错误：{}", rule.label),
            StatusSeverity::Error,
            format!("{}，完成后重新同步", rule.action),
            rule.category,
        )
    } else {
        eprintln!("epson unknown ER2 code: 0x{code:02X} ({code})");
        StatusIssue::with_category(
            format!("ER2:{code}"),
            "未知状态",
            StatusSeverity::Error,
            "请检查设备状态并重新同步",
            "unknown_state",
        )
    }
}

fn describe_warning_code(code: u8) -> StatusIssue {
    eprintln!("epson unknown WA code: 0x{code:02X} ({code})");
    StatusIssue::with_category(
        format!("WA:{code}"),
        "未知状态",
        StatusSeverity::Error,
        "请检查设备状态并重新同步",
        "unknown_state",
    )
}

fn describe_st_issue(code: u8) -> Option<(StatusIssue, bool)> {
    if code == 0 {
        return None;
    }
    if let Some(rule) = lookup_st(code) {
        return Some((
            StatusIssue::with_category(
                format!("ST:{code}"),
                rule.label,
                rule.severity,
                rule.action,
                "device_busy",
            ),
            rule.recoverable_busy,
        ));
    }
    if is_busy_st(code) {
        return Some((
            StatusIssue::with_category(
                format!("ST:{code}"),
                "设备忙碌",
                StatusSeverity::Info,
                "设备忙碌，请稍候",
                "device_busy",
            ),
            true,
        ));
    }
    if is_waiting_operation_st(code) {
        return Some((
            StatusIssue::with_category(
                format!("ST:{code}"),
                "等待操作",
                StatusSeverity::Warn,
                "请按设备提示操作后同步",
                "device_wait_action",
            ),
            false,
        ));
    }
    eprintln!("epson unknown ST code: 0x{code:02X} ({code})");
    Some((
        StatusIssue::with_category(
            format!("ST:{code}"),
            "未知状态",
            StatusSeverity::Error,
            "请检查设备状态并重新同步",
            "unknown_state",
        ),
        false,
    ))
}

/// Evaluates an `EpsonStatus` into the platform's unified `DeviceState`.
pub fn evaluate(status: &EpsonStatus) -> DeviceState {
    let mut fatal = Vec::new();
    let mut busy = Vec::new();
    let mut non_blocking_warn = Vec::new();

    if status.error != 0 {
        push_unique(
            &mut fatal,
            describe_error_code(
                status.error,
                status.raw_fields.get("EI").copied(),
                status.raw_fields.get("EJ").copied(),
            ),
        );
    }
    if status.warning_code != 0 {
        push_unique(&mut fatal, describe_warning_code(status.warning_code));
    }
    if status.error_remain != 0 {
        push_unique(
            &mut fatal,
            describe_retained_error(
                status.error_remain,
                status.raw_fields.get("EI2").copied(),
                status.raw_fields.get("EJ2").copied(),
            ),
        );
    }
    if let Some((issue, recoverable_busy)) = describe_st_issue(status.status) {
        if recoverable_busy {
            push_unique(&mut busy, issue);
        } else {
            push_unique(&mut fatal, issue);
        }
    }
    if status.media_width_mm.is_none() {
        if status.media_width_code == 0 {
            push_unique(
                &mut fatal,
                StatusIssue::with_category(
                    "TW:0",
                    "未装标签带",
                    StatusSeverity::Error,
                    "请装入标签带并关好舱盖",
                    "no_media",
                ),
            );
        } else {
            eprintln!("epson unknown TW width code: {}", status.media_width_code);
            push_unique(
                &mut fatal,
                StatusIssue::with_category(
                    format!("TW:{}", status.media_width_code),
                    "未知状态",
                    StatusSeverity::Error,
                    "当前带宽不支持，请更换标签带",
                    "media_mismatch",
                ),
            );
        }
    }
    if status.media_type == 144 {
        push_unique(
            &mut fatal,
            StatusIssue::with_category(
                "TR:144",
                "已装清洁带",
                StatusSeverity::Warn,
                "当前为清洁带，请更换标签带",
                "media_mismatch",
            ),
        );
    } else if media_name(status.media_type).is_none() {
        eprintln!("epson unknown TR media type code: {}", status.media_type);
        push_unique(
            &mut fatal,
            StatusIssue::with_category(
                format!("TR:{}", status.media_type),
                "未识别耗材",
                StatusSeverity::Error,
                "当前耗材未识别，请更换标签带",
                "media_mismatch",
            ),
        );
    }
    if super::options::is_unsupported_big_roll(status) {
        push_unique(
            &mut fatal,
            StatusIssue::with_category(
                "BR:1",
                "不支持大卷耗材",
                StatusSeverity::Error,
                "当前耗材不支持，请更换标签带",
                "media_mismatch",
            ),
        );
    }
    if status.raw_fields.get("RES3").is_some_and(|v| *v != 0)
        || status
            .warnings
            .iter()
            .any(|w| w.contains("状态异常") || w.contains("Nonzero reserved"))
    {
        push_unique(
            &mut non_blocking_warn,
            StatusIssue::with_category(
                "RES:nonzero",
                "设备状态异常",
                StatusSeverity::Warn,
                "请检查设备状态并重新同步",
                "unknown_state",
            ),
        );
    }

    if !fatal.is_empty() {
        let label = fatal[0].label.clone();
        let severity = if fatal.iter().any(|i| i.severity == StatusSeverity::Error) {
            StatusSeverity::Error
        } else {
            StatusSeverity::Warn
        };
        fatal.append(&mut busy);
        fatal.append(&mut non_blocking_warn);
        return DeviceState {
            category: "stopped".into(),
            label,
            severity,
            blocking: true,
            recoverable_busy: false,
            issues: fatal,
        };
    }
    if !busy.is_empty() {
        let label = busy[0].label.clone();
        busy.append(&mut non_blocking_warn);
        return DeviceState {
            category: "busy".into(),
            label,
            severity: StatusSeverity::Info,
            blocking: true,
            recoverable_busy: true,
            issues: busy,
        };
    }
    if !non_blocking_warn.is_empty() {
        return DeviceState {
            category: "ready".into(),
            label: "就绪".into(),
            severity: StatusSeverity::Warn,
            blocking: false,
            recoverable_busy: false,
            issues: non_blocking_warn,
        };
    }
    DeviceState::ready()
}

/// Coarse status classification derived from the unified table (`"ready" | "busy" | "stopped"`).
pub fn classification(status: &EpsonStatus) -> &'static str {
    let state = evaluate(status);
    match state.category.as_str() {
        "ready" => "ready",
        "busy" => "busy",
        _ => "stopped",
    }
}

/// Pre-print readiness check using the unified status table.
pub fn check_ready(status: &EpsonStatus) -> Result<()> {
    let state = evaluate(status);
    if state.blocking {
        bail!("{}", state.short_error());
    }
    Ok(())
}

/// Idle check for persistent device-setting read/write sessions.
pub fn check_idle_for_settings(status: &EpsonStatus) -> Result<()> {
    if status.error != 0 {
        let issue = describe_error_code(
            status.error,
            status.raw_fields.get("EI").copied(),
            status.raw_fields.get("EJ").copied(),
        );
        bail!("设备故障：{}", issue.label);
    }
    if status.warning_code != 0 {
        let issue = describe_warning_code(status.warning_code);
        bail!("设备告警：{}", issue.label);
    }
    if status.error_remain != 0 {
        let issue = describe_retained_error(
            status.error_remain,
            status.raw_fields.get("EI2").copied(),
            status.raw_fields.get("EJ2").copied(),
        );
        bail!("存在未清除错误：{}", issue.label);
    }
    if let Some((issue, recoverable_busy)) = describe_st_issue(status.status) {
        if recoverable_busy {
            bail!("设备忙碌，请稍后再试");
        }
        bail!("设备未就绪：{}", issue.label);
    }
    Ok(())
}

/// Idle check before tape-feed / feed-and-cut commands.
pub fn check_idle_for_feed(status: &EpsonStatus) -> Result<()> {
    let state = evaluate(status);
    if state.blocking {
        bail!("当前无法进带：{}", state.short_error());
    }
    Ok(())
}

/// Active-operation check while printing or feeding (allows `ST` 0..=5, rejects errors/warnings/unexpected ST).
pub fn check_mid_operation(status: &EpsonStatus, check_retained: bool) -> Result<()> {
    if status.error != 0 {
        let issue = describe_error_code(
            status.error,
            status.raw_fields.get("EI").copied(),
            status.raw_fields.get("EJ").copied(),
        );
        bail!("{}", issue.label);
    }
    if status.warning_code != 0 {
        let issue = describe_warning_code(status.warning_code);
        bail!("{}", issue.label);
    }
    if check_retained && status.error_remain != 0 {
        let issue = describe_retained_error(
            status.error_remain,
            status.raw_fields.get("EI2").copied(),
            status.raw_fields.get("EJ2").copied(),
        );
        bail!("{}", issue.label);
    }
    if !matches!(status.status, 0..=5) {
        let label = describe_st_issue(status.status)
            .map(|(issue, _)| issue.label)
            .unwrap_or_else(|| {
                eprintln!("epson unknown ST code in mid-op: {}", status.status);
                "未知状态".to_owned()
            });
        bail!("{label}");
    }
    Ok(())
}

/// Wait-for-idle check after device-setting session end (allows documented busy ST codes).
pub fn check_wait_idle(status: &EpsonStatus) -> Result<bool> {
    if status.error != 0 {
        let issue = describe_error_code(
            status.error,
            status.raw_fields.get("EI").copied(),
            status.raw_fields.get("EJ").copied(),
        );
        bail!("设备报错：{}", issue.label);
    }
    if status.warning_code != 0 {
        let issue = describe_warning_code(status.warning_code);
        bail!("设备告警：{}", issue.label);
    }
    if status.error_remain != 0 {
        let issue = describe_retained_error(
            status.error_remain,
            status.raw_fields.get("EI2").copied(),
            status.raw_fields.get("EJ2").copied(),
        );
        bail!("存在未清除错误：{}", issue.label);
    }
    if status.status == 0 {
        return Ok(true);
    }
    if is_busy_st(status.status) {
        return Ok(false);
    }
    let label = describe_st_issue(status.status)
        .map(|(issue, _)| issue.label)
        .unwrap_or_else(|| {
            eprintln!("epson unknown ST code in wait-idle: {}", status.status);
            "未知状态".to_owned()
        });
    bail!("设备未就绪：{label}");
}

#[cfg(test)]
#[path = "epson_status_tests.rs"]
mod tests;
