//! Pure, connection-independent 32-byte status decoder and `DeviceState` evaluator for all 61
//! Brother TD / RJ models (`td-g-2000`, `td-g-4000`, `td-g-modern`, `rj-g`).
//!
//! References:
//! - Raster Command Reference TD-2000 v1.01 p.21-26
//! - ESC/P Command Reference TD-4000 / TD-4100N p.89-93
//! - Raster Command Reference TD-23xxD v1.00 p.26-29
//! - Raster Command Reference TD-4000D v1.03 p.30-33
//! - Raster Command Reference RJ-4030 / RJ-4040 v1.03 p.13-17
//! - Raster Command Reference RJ-2031..RJ-4255WB v1.06 p.25-32
use super::models::{self, TdRjModel};
use crate::protocol::device_state::{DeviceState, StatusIssue, StatusSeverity};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[path = "brother_tdrj_status_tables.rs"]
mod tables;

pub use tables::{BatteryLevel, BatteryStatus, ErrorDescription, MediaKind, decode_battery};
use tables::{ERROR_1_RULES, ERROR_2_RULES, error_category, lookup_bit_rule};

/// Expected fixed length of a Brother raster status block.
pub const STATUS_FRAME_LEN: usize = 32;

/// Parsed 32-byte Brother TD / RJ status frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TdRjStatus {
    pub series_code: u8,
    pub model_code: u8,
    pub model_name: String,
    pub country_code: u8,
    pub battery_raw: u8,
    pub battery: BatteryStatus,
    pub extended_error: u8,
    pub error_1: u8,
    pub error_2: u8,
    pub media_width_mm: u8,
    pub media_type_raw: u8,
    pub media_kind: MediaKind,
    pub media_sensor: u8,
    pub mode: u8,
    pub media_length_mm: u8,
    pub state_type: u8,
    pub phase_type: u8,
    pub phase_number: u16,
    pub notification_number: u8,
    pub raw_status_hex: String,
}

/// Parses a raw 32-byte Brother TD / RJ status frame, validating header, known `(series, model)`
/// code, regional country code, and expansion area.
pub fn parse_status(frame: &[u8]) -> Result<TdRjStatus> {
    ensure!(frame.len() == STATUS_FRAME_LEN, "设备状态数据长度无效");
    ensure!(frame[..3] == [0x80, 0x20, 0x42], "设备状态数据无效");
    let series_code = frame[3];
    let model_code = frame[4];
    let model = models::find_by_status_code(series_code, model_code)
        .ok_or_else(|| anyhow::anyhow!("未识别的设备型号"))?;
    let country_code = frame[5];
    let valid_country = country_code == 0x30
        || (model.capabilities.supports_country_code_variants
            && matches!(country_code, 0x31 | 0x32));
    ensure!(valid_country, "设备状态区域码无效");
    ensure!(frame[23] == 0x00, "不支持该设备状态格式");

    let battery_raw = frame[6];
    let battery = decode_battery(model.capabilities.battery_format, battery_raw);

    Ok(TdRjStatus {
        series_code,
        model_code,
        model_name: model.short_name.to_owned(),
        country_code,
        battery_raw,
        battery,
        extended_error: frame[7],
        error_1: frame[8],
        error_2: frame[9],
        media_width_mm: frame[10],
        media_type_raw: frame[11],
        media_kind: MediaKind::from_byte(frame[11]),
        media_sensor: frame[14],
        mode: frame[15],
        media_length_mm: frame[17],
        state_type: frame[18],
        phase_type: frame[19],
        phase_number: u16::from_be_bytes([frame[20], frame[21]]),
        notification_number: frame[22],
        raw_status_hex: frame.iter().map(|b| format!("{b:02X}")).collect(),
    })
}

/// Returns human-readable name for a documented TD / RJ status type byte (byte 18).
pub fn status_type_name(state_type: u8) -> Option<&'static str> {
    match state_type {
        0x00 => Some("状态响应"),
        0x01 => Some("打印完成"),
        0x02 => Some("设备报错"),
        0x04 => Some("设备已关机"),
        0x05 => Some("设备通知"),
        0x06 => Some("阶段变更"),
        _ => None,
    }
}

/// Returns human-readable name for a documented TD / RJ phase `(phase_type, phase_number)`.
pub fn phase_name(phase_type: u8, phase_number: u16) -> Option<&'static str> {
    match (phase_type, phase_number) {
        (0x00, 0x0000) => Some("等待接收"),
        (0x01, 0x0000) => Some("打印中"),
        _ => None,
    }
}

/// Returns human-readable name for a documented TD / RJ notification byte (byte 22).
pub fn notification_name(code: u8) -> Option<&'static str> {
    match code {
        0x00 => Some("无通知"),
        0x01 => Some("舱盖已打开"),
        0x02 => Some("舱盖已关好"),
        0x03 => Some("冷却中"),
        0x04 => Some("冷却完成"),
        0x05 => Some("等待取下标签"),
        0x07 => Some("设备已暂停"),
        _ => None,
    }
}

/// Lists all active error bits and extended errors on `status`, honoring the model's exact bit
/// masks.
pub fn describe_errors(status: &TdRjStatus) -> Vec<ErrorDescription> {
    let model = models::find_by_status_code(status.series_code, status.model_code);
    let e1_mask = model.map_or(0, |m| m.capabilities.error_1_mask);
    let e2_mask = model.map_or(0, |m| m.capabilities.error_2_mask);
    let mut out = Vec::new();

    for (field, value, supported_mask, rules) in [
        ("error_1", status.error_1, e1_mask, ERROR_1_RULES),
        ("error_2", status.error_2, e2_mask, ERROR_2_RULES),
    ] {
        for bit in 0..8_u8 {
            let mask = 1_u8 << bit;
            if value & mask == 0 {
                continue;
            }
            if (supported_mask & mask) != 0
                && let Some(rule) = lookup_bit_rule(rules, bit)
            {
                out.push(ErrorDescription {
                    field,
                    code: mask,
                    known: true,
                    recoverable_busy: rule.recoverable_busy,
                    label: rule.label.to_owned(),
                    action: rule.action.to_owned(),
                });
            } else {
                eprintln!("brother_tdrj unknown {field} bit mask: 0x{mask:02X}");
                out.push(ErrorDescription {
                    field,
                    code: mask,
                    known: false,
                    recoverable_busy: false,
                    label: "未知状态".to_owned(),
                    action: "请检查设备面板".to_owned(),
                });
            }
        }
    }

    if status.extended_error != 0 {
        eprintln!(
            "brother_tdrj unknown extended_error: 0x{:02X}",
            status.extended_error
        );
        out.push(ErrorDescription {
            field: "extended_error",
            code: status.extended_error,
            known: false,
            recoverable_busy: false,
            label: "未知状态".to_owned(),
            action: "请检查设备面板".to_owned(),
        });
    }

    out
}

fn push_unique(issues: &mut Vec<StatusIssue>, item: StatusIssue) {
    if !issues.iter().any(|existing| existing.label == item.label) {
        issues.push(item);
    }
}

fn make_issue(
    code: impl Into<String>,
    label: impl Into<String>,
    severity: StatusSeverity,
    action: impl Into<String>,
    category: &'static str,
) -> StatusIssue {
    StatusIssue::with_category(code, label, severity, action, category)
}

fn evaluate_errors(status: &TdRjStatus, fatal: &mut Vec<StatusIssue>, busy: &mut Vec<StatusIssue>) {
    for err in describe_errors(status) {
        let id = format!("{}:0x{:02X}", err.field, err.code);
        let cat = error_category(err.field, err.code, err.known);
        if err.recoverable_busy {
            push_unique(
                busy,
                make_issue(id, err.label, StatusSeverity::Info, err.action, cat),
            );
        } else {
            push_unique(
                fatal,
                make_issue(id, err.label, StatusSeverity::Error, err.action, cat),
            );
        }
    }
}

fn evaluate_notification(
    model: Option<&TdRjModel>,
    status: &TdRjStatus,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    let code = status.notification_number;
    if code == 0 {
        return;
    }
    let id = format!("notification:0x{code:02X}");
    let supported = model.is_some_and(|m| m.capabilities.supported_notifications.contains(&code));
    if !supported {
        eprintln!("brother_tdrj unsupported notification: 0x{code:02X}");
        push_unique(
            fatal,
            make_issue(
                id,
                "未知状态",
                StatusSeverity::Error,
                "请检查设备面板",
                "unknown_state",
            ),
        );
        return;
    }
    match code {
        0x01 => push_unique(
            fatal,
            make_issue(
                id,
                "舱盖已打开",
                StatusSeverity::Error,
                "请关好舱盖",
                "cover_open",
            ),
        ),
        0x02 => {
            if status.state_type == 0x05 {
                push_unique(
                    busy,
                    make_issue(
                        id,
                        "舱盖已关好",
                        StatusSeverity::Info,
                        "设备正在恢复就绪",
                        "device_busy",
                    ),
                );
            }
        }
        0x03 => push_unique(
            busy,
            make_issue(
                id,
                "冷却中",
                StatusSeverity::Info,
                "打印头冷却中，请稍候",
                "overheat",
            ),
        ),
        0x04 => {
            if status.state_type == 0x05 {
                push_unique(
                    busy,
                    make_issue(
                        id,
                        "冷却完成",
                        StatusSeverity::Info,
                        "打印头冷却完成",
                        "device_busy",
                    ),
                );
            }
        }
        0x05 => {
            let label = if model.is_some_and(|m| m.capabilities.linerless) {
                "等待裁切取标"
            } else {
                "等待取下标签"
            };
            push_unique(
                busy,
                make_issue(
                    id,
                    label,
                    StatusSeverity::Info,
                    "请取下已出纸的标签",
                    "device_wait_action",
                ),
            );
        }
        0x07 => push_unique(
            busy,
            make_issue(
                id,
                "设备已暂停",
                StatusSeverity::Info,
                "请按设备面板继续打印",
                "device_wait_action",
            ),
        ),
        _ => {
            eprintln!("brother_tdrj unknown notification: 0x{code:02X}");
            push_unique(
                fatal,
                make_issue(
                    id,
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备面板",
                    "unknown_state",
                ),
            );
        }
    }
}

fn evaluate_phase(status: &TdRjStatus, fatal: &mut Vec<StatusIssue>, busy: &mut Vec<StatusIssue>) {
    match (status.phase_type, status.phase_number) {
        (0x00, 0x0000) => {}
        (0x01, 0x0000) => push_unique(
            busy,
            make_issue(
                "phase:1/0",
                "打印中",
                StatusSeverity::Info,
                "设备正在打印，请稍候",
                "device_busy",
            ),
        ),
        (pt, pn) => {
            eprintln!("brother_tdrj unknown phase: {pt}/{pn}");
            push_unique(
                fatal,
                make_issue(
                    format!("phase:{pt}/{pn}"),
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备面板",
                    "unknown_state",
                ),
            );
        }
    }
}

fn evaluate_state_type(
    status: &TdRjStatus,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    match status.state_type {
        0x00 => {}
        0x01 => push_unique(
            busy,
            make_issue(
                "state_type:0x01",
                "打印完成",
                StatusSeverity::Info,
                "当前张已完成打印",
                "device_busy",
            ),
        ),
        0x02 => {
            if fatal.is_empty() && busy.is_empty() {
                push_unique(
                    fatal,
                    make_issue(
                        "state_type:0x02",
                        "设备报错",
                        StatusSeverity::Error,
                        "请检查设备面板提示",
                        "hardware_fault",
                    ),
                );
            }
        }
        0x04 => push_unique(
            fatal,
            make_issue(
                "state_type:0x04",
                "设备已关机",
                StatusSeverity::Error,
                "请打开设备电源",
                "power_off",
            ),
        ),
        0x05 | 0x06 => {
            if fatal.is_empty() && busy.is_empty() {
                let label = if status.state_type == 0x05 {
                    "设备通知"
                } else {
                    "状态切换中"
                };
                push_unique(
                    busy,
                    make_issue(
                        format!("state_type:0x{:02X}", status.state_type),
                        label,
                        StatusSeverity::Info,
                        "请等待设备状态稳定",
                        "device_busy",
                    ),
                );
            }
        }
        other => {
            eprintln!("brother_tdrj unknown state_type: 0x{other:02X}");
            push_unique(
                fatal,
                make_issue(
                    format!("state_type:0x{other:02X}"),
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备面板",
                    "unknown_state",
                ),
            );
        }
    }
}

fn evaluate_media_and_battery(status: &TdRjStatus, non_blocking_warn: &mut Vec<StatusIssue>) {
    if let MediaKind::Unknown(code) = status.media_kind {
        eprintln!("brother_tdrj unknown media type: 0x{code:02X}");
        push_unique(
            non_blocking_warn,
            make_issue(
                format!("media:0x{code:02X}"),
                "未知耗材",
                StatusSeverity::Warn,
                "请确认装载的纸张类型",
                "device_advisory",
            ),
        );
    }
    if status.battery.is_low_warning() && (status.error_1 & 0x08 == 0) {
        push_unique(
            non_blocking_warn,
            make_issue(
                format!("battery:0x{:02X}", status.battery_raw),
                "电量偏低",
                StatusSeverity::Warn,
                "电量偏低，请充电或接通电源",
                "low_battery",
            ),
        );
    } else if let BatteryStatus::Unknown { raw: code } = status.battery {
        eprintln!("brother_tdrj unknown battery status: 0x{code:02X}");
        push_unique(
            non_blocking_warn,
            make_issue(
                format!("battery:0x{code:02X}"),
                "电池状态异常",
                StatusSeverity::Warn,
                "请检查电池或电源适配器",
                "low_battery",
            ),
        );
    }
}

fn finalize(
    mut fatal: Vec<StatusIssue>,
    mut busy: Vec<StatusIssue>,
    mut non_blocking_warn: Vec<StatusIssue>,
) -> DeviceState {
    if !fatal.is_empty() {
        let label = fatal[0].label.clone();
        fatal.append(&mut busy);
        fatal.append(&mut non_blocking_warn);
        return DeviceState {
            category: "stopped".into(),
            label,
            severity: StatusSeverity::Error,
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

/// Evaluates a parsed 32-byte Brother TD / RJ status block into a structured `DeviceState`.
pub fn evaluate(status: &TdRjStatus) -> DeviceState {
    let model = models::find_by_status_code(status.series_code, status.model_code);
    let mut fatal = Vec::new();
    let mut busy = Vec::new();
    let mut non_blocking_warn = Vec::new();

    evaluate_errors(status, &mut fatal, &mut busy);
    evaluate_notification(model, status, &mut fatal, &mut busy);
    evaluate_phase(status, &mut fatal, &mut busy);
    evaluate_state_type(status, &mut fatal, &mut busy);
    evaluate_media_and_battery(status, &mut non_blocking_warn);
    finalize(fatal, busy, non_blocking_warn)
}

/// Pre-print readiness check. Rejects any blocking error or active busy state.
pub fn check_ready(status: &TdRjStatus) -> Result<()> {
    let state = evaluate(status);
    if state.blocking {
        bail!("{}", state.short_error());
    }
    Ok(())
}

/// Mid-print status frame check during bidirectional completion wait or SNMP polling.
///
/// Any `error_1` / `error_2` / `extended_error`, fatal notification (`0x01` cover open or
/// unknown), unknown phase, or `state_type` `0x02` / `0x04` / unknown returns an error.
pub fn check_mid_print(status: &TdRjStatus) -> Result<()> {
    let model = models::find_by_status_code(status.series_code, status.model_code);
    let mut fatal = Vec::new();
    let mut busy = Vec::new();
    evaluate_errors(status, &mut fatal, &mut busy);
    if let Some(item) = fatal.first().or_else(|| busy.first()) {
        bail!("{}", item.label);
    }
    evaluate_notification(model, status, &mut fatal, &mut busy);
    if let Some(item) = fatal.first() {
        bail!("{}", item.label);
    }
    evaluate_phase(status, &mut fatal, &mut busy);
    if let Some(item) = fatal.first() {
        bail!("{}", item.label);
    }
    match status.state_type {
        0x00 | 0x01 | 0x05 | 0x06 => Ok(()),
        0x02 => bail!("设备报错"),
        0x04 => bail!("设备已关机"),
        other => {
            eprintln!("brother_tdrj mid-print unknown state_type: 0x{other:02X}");
            bail!("未知状态")
        }
    }
}
