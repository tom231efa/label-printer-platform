//! Unified status evaluation for Brother P-touch 32-byte raster status blocks and status web pages.
#[path = "brother_status_table.rs"]
mod table;
#[path = "brother_status_tube.rs"]
mod tube;
pub use table::{
    BitRule, CodeRule, ERROR_1_TABLE, ERROR_2_TABLE, EXTENDED_ERROR_TABLE, NOTIFICATION_TABLE,
    PHASE_TABLE, PhaseRule, STATE_TYPE_TABLE, lookup_bit, lookup_extended, lookup_notification,
    lookup_phase, lookup_state_type,
};
pub use tube::{TubeBayStatus, tube_bay_status};

fn lookup_extended_rule(code_val: u8) -> Option<CodeRule> {
    lookup_extended(code_val)
        .copied()
        .or_else(|| tube::lookup_tube_extended(code_val))
}

use super::{BrotherStatus, media};
use crate::{
    models,
    protocol::device_state::{DeviceState, StatusIssue, StatusSeverity},
};
use anyhow::{Result, bail};
use serde_json::{Value, json};

fn series_for(series_code: u8, model: Option<u8>) -> Option<&'static models::Series> {
    model
        .and_then(|code| models::brother_by_status_codes(series_code, code))
        .and_then(|entry| entry.brother())
        .map(|brother| brother.series)
}

fn bit_supported(series_code: u8, model: Option<u8>, field: &str, bit_index: u8) -> bool {
    let Some(series) = series_for(series_code, model) else {
        return false;
    };
    let mask = 1_u8 << bit_index;
    if field == "error_1" {
        series.status_mask.error_1_mask & mask != 0
    } else {
        series.status_mask.error_2_mask & mask != 0
    }
}

fn extended_supported(series_code: u8, model: Option<u8>, code_val: u8) -> bool {
    series_for(series_code, model)
        .is_some_and(|series| series.status_mask.extended_errors.contains(&code_val))
}

fn notification_supported(series_code: u8, model: Option<u8>, code_val: u8) -> bool {
    series_for(series_code, model)
        .is_some_and(|series| series.status_mask.notifications.contains(&code_val))
}

pub fn status_type_name(code_val: u8) -> Option<&'static str> {
    lookup_state_type(code_val).map(|rule| rule.label)
}

pub fn phase_name(phase_type: u8, phase_number: u16) -> Option<&'static str> {
    lookup_phase(phase_type, phase_number).map(|rule| rule.label)
}

pub fn notification_name(code_val: u8) -> Option<&'static str> {
    lookup_notification(code_val).map(|rule| rule.label)
}

fn push_unique(issues: &mut Vec<StatusIssue>, item: StatusIssue) {
    if !issues.iter().any(|existing| existing.label == item.label) {
        issues.push(item);
    }
}

fn issue(
    code_id: impl Into<String>,
    label: impl Into<String>,
    severity: StatusSeverity,
    action: impl Into<String>,
    category: &'static str,
) -> StatusIssue {
    StatusIssue::with_category(code_id, label, severity, action, category)
}

fn evaluate_error_bits(
    series_code: u8,
    model: Option<u8>,
    error_1: u8,
    error_2: u8,
    extended_error: u8,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    for (field, value) in [("error_1", error_1), ("error_2", error_2)] {
        for bit_index in 0..8_u8 {
            let mask = 1_u8 << bit_index;
            if value & mask == 0 {
                continue;
            }
            let id = format!("{field}:0x{mask:02X}");
            if bit_supported(series_code, model, field, bit_index)
                && let Some(rule) = lookup_bit(field, bit_index)
            {
                let sev = if rule.recoverable_busy {
                    StatusSeverity::Info
                } else {
                    StatusSeverity::Error
                };
                let target = if rule.recoverable_busy {
                    &mut *busy
                } else {
                    &mut *fatal
                };
                push_unique(
                    target,
                    issue(id, rule.label, sev, rule.action, rule.category),
                );
            } else {
                eprintln!("brother unknown {field} bit mask: 0x{mask:02X}");
                push_unique(
                    fatal,
                    issue(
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
    if extended_error != 0 {
        let id = format!("extended_error:0x{extended_error:02X}");
        if extended_supported(series_code, model, extended_error)
            && let Some(rule) = lookup_extended_rule(extended_error)
        {
            push_unique(
                fatal,
                issue(id, rule.label, rule.severity, rule.action, rule.category),
            );
        } else {
            eprintln!("brother unknown extended_error: 0x{extended_error:02X}");
            push_unique(
                fatal,
                issue(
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

fn evaluate_notification(
    series_code: u8,
    model: Option<u8>,
    state_type: u8,
    notification: u8,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    if notification == 0 {
        return;
    }
    let id = format!("notification:0x{notification:02X}");
    match lookup_notification(notification)
        .filter(|_| notification_supported(series_code, model, notification))
    {
        Some(rule) if rule.severity == StatusSeverity::Error => {
            push_unique(
                fatal,
                issue(
                    id,
                    rule.label,
                    StatusSeverity::Error,
                    rule.action,
                    rule.category,
                ),
            );
        }
        Some(rule) if matches!(rule.code, 0x03 | 0x0b) || state_type == 0x05 => {
            push_unique(
                busy,
                issue(
                    id,
                    rule.label,
                    StatusSeverity::Info,
                    rule.action,
                    rule.category,
                ),
            );
        }
        Some(_) => {}
        None => {
            eprintln!("brother unknown notification: 0x{notification:02X}");
            push_unique(
                fatal,
                issue(
                    id,
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备状态并重新同步",
                    "unknown_state",
                ),
            );
        }
    }
}

fn evaluate_phase(
    phase_type: u8,
    phase_number: u16,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    if phase_type == 0 && phase_number == 0 {
        return;
    }
    let id = format!("phase:{phase_type}/{phase_number}");
    match lookup_phase(phase_type, phase_number) {
        Some(rule) if rule.recoverable_busy => push_unique(
            busy,
            issue(
                id,
                rule.label,
                StatusSeverity::Info,
                rule.action,
                rule.category,
            ),
        ),
        Some(rule) => push_unique(
            fatal,
            issue(id, rule.label, rule.severity, rule.action, rule.category),
        ),
        None => {
            eprintln!("brother unknown phase: {phase_type}/{phase_number}");
            push_unique(
                fatal,
                issue(
                    id,
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备状态并重新同步",
                    "unknown_state",
                ),
            );
        }
    }
}

fn evaluate_media_and_power(
    status: &BrotherStatus,
    fatal: &mut Vec<StatusIssue>,
    non_blocking_warn: &mut Vec<StatusIssue>,
) {
    if status.media_type == 0x00 {
        if !tube::evaluate_tube_bay(status, fatal) {
            push_unique(
                fatal,
                issue(
                    "media:0x00",
                    "未装标签带",
                    StatusSeverity::Error,
                    "请装入标签带并关好舱盖",
                    "no_media",
                ),
            );
        }
    } else if status.media_type == 0x12 {
        tube::evaluate_tube_bay(status, fatal);
    } else if status.media_type == 0xff || status.tape_color == 0xff || status.text_color == 0xff {
        push_unique(
            fatal,
            issue(
                "media:0xFF",
                "不兼容标签带",
                StatusSeverity::Error,
                "请更换支持的标签带",
                "media_mismatch",
            ),
        );
    } else if status.tape_color == 0xf0 || status.text_color == 0xf0 {
        push_unique(
            fatal,
            issue(
                "media:0xF0",
                "已装清洁带",
                StatusSeverity::Warn,
                "当前为清洁带，请更换标签带",
                "media_mismatch",
            ),
        );
    } else if status.tape_color == 0xf1 || status.text_color == 0xf1 {
        push_unique(
            fatal,
            issue(
                "media:0xF1",
                "已装模板带",
                StatusSeverity::Warn,
                "暂不支持模板带，请更换标签带",
                "media_mismatch",
            ),
        );
    } else if media::media_name(status.media_type).is_none() {
        eprintln!("brother unknown media_type: 0x{:02X}", status.media_type);
        push_unique(
            fatal,
            issue(
                format!("media:0x{:02X}", status.media_type),
                "未知状态",
                StatusSeverity::Warn,
                "当前耗材不支持，请更换标签带",
                "media_mismatch",
            ),
        );
    }
    let low_battery =
        match series_for(status.series_code, Some(status.model_code)).map(|s| s.battery_format) {
            Some(models::BatteryFormat::P900AcCode4) => matches!(status.battery_level, 2 | 3),
            Some(models::BatteryFormat::P910bt | models::BatteryFormat::E3e5) => {
                matches!(status.battery_level, 0x23 | 0x24 | 0x33 | 0x34)
            }
            Some(models::BatteryFormat::None) | None => false,
        };
    if low_battery && status.error_1 & 0x08 == 0 {
        push_unique(
            non_blocking_warn,
            issue(
                format!("battery:0x{:02X}", status.battery_level),
                "电量偏低",
                StatusSeverity::Warn,
                "电量偏低，请充电或接通电源",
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

/// Evaluates a full 32-byte Brother status block into a structured `DeviceState`.
pub fn evaluate(status: &BrotherStatus) -> DeviceState {
    let mut fatal = Vec::new();
    let mut busy = Vec::new();
    let mut non_blocking_warn = Vec::new();

    evaluate_error_bits(
        status.series_code,
        Some(status.model_code),
        status.error_1,
        status.error_2,
        status.extended_error,
        &mut fatal,
        &mut busy,
    );
    evaluate_notification(
        status.series_code,
        Some(status.model_code),
        status.state_type,
        status.notification_number,
        &mut fatal,
        &mut busy,
    );
    evaluate_phase(
        status.phase_type,
        status.phase_number,
        &mut fatal,
        &mut busy,
    );
    match lookup_state_type(status.state_type) {
        Some(rule) if rule.code == 0x00 => {}
        Some(rule) if rule.code == 0x02 => {
            if fatal.is_empty() && busy.is_empty() {
                push_unique(
                    &mut fatal,
                    issue(
                        "state_type:0x02",
                        rule.label,
                        StatusSeverity::Error,
                        rule.action,
                        rule.category,
                    ),
                );
            }
        }
        Some(rule) if rule.severity == StatusSeverity::Error => {
            push_unique(
                &mut fatal,
                issue(
                    format!("state_type:0x{:02X}", rule.code),
                    rule.label,
                    StatusSeverity::Error,
                    rule.action,
                    rule.category,
                ),
            );
        }
        Some(rule) if rule.recoverable_busy => {
            if rule.code == 0x01 || (fatal.is_empty() && busy.is_empty()) {
                push_unique(
                    &mut busy,
                    issue(
                        format!("state_type:0x{:02X}", rule.code),
                        rule.label,
                        StatusSeverity::Info,
                        rule.action,
                        rule.category,
                    ),
                );
            }
        }
        Some(_) => {}
        None => {
            eprintln!("brother unknown state_type: 0x{:02X}", status.state_type);
            push_unique(
                &mut fatal,
                issue(
                    format!("state_type:0x{:02X}", status.state_type),
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备状态并重新同步",
                    "unknown_state",
                ),
            );
        }
    }
    evaluate_media_and_power(status, &mut fatal, &mut non_blocking_warn);
    finalize(fatal, busy, non_blocking_warn)
}

fn web_state(
    category: &str,
    code: &str,
    label: &str,
    severity: StatusSeverity,
    recoverable_busy: bool,
    action: &str,
    issue_category: &'static str,
) -> DeviceState {
    DeviceState {
        category: category.into(),
        label: label.into(),
        severity,
        blocking: true,
        recoverable_busy,
        issues: vec![issue(code, label, severity, action, issue_category)],
    }
}

fn map_web_device_status(raw: &str) -> DeviceState {
    let trimmed = raw.trim();
    let norm = trimmed
        .to_ascii_uppercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if norm == "READY" {
        return DeviceState::ready();
    }
    if let Some(rule) = table::lookup_web_status(&norm) {
        return web_state(
            rule.state_category,
            rule.code,
            rule.label,
            rule.severity,
            rule.recoverable_busy,
            rule.action,
            rule.issue_category,
        );
    }
    if !trimmed.is_empty() {
        eprintln!("brother web unknown device_status: {trimmed:?}");
    }
    web_state(
        "unknown",
        "web_status:unknown",
        "未知状态",
        StatusSeverity::Warn,
        false,
        "请检查设备状态并重新同步",
        "unknown_state",
    )
}

/// Evaluates web-only Brother status (`/general/status.html`) when SNMP is unavailable.
pub fn evaluate_web(cap: &Value) -> DeviceState {
    if cap["web_media_status"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("Empty"))
    {
        return web_state(
            "stopped",
            "web_media:empty",
            "未装标签带",
            StatusSeverity::Error,
            false,
            "请装入标签带并关好舱盖",
            "no_media",
        );
    }
    map_web_device_status(cap["device_status"].as_str().unwrap_or(""))
}

/// Evaluates a Template-mode observation that has both web status and SNMP 32-byte status block.
pub fn evaluate_merged(status: &BrotherStatus, web: &Value) -> DeviceState {
    let mut state = evaluate(status);
    let tube_ready = tube_bay_status(status).is_some_and(TubeBayStatus::ready_for_pvc);
    let web_empty_only = tube_ready
        && web["device_status"].as_str() == Some("READY")
        && web["web_media_status"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("Empty"));
    if web_empty_only {
        return state;
    }
    let web_state = evaluate_web(web);
    if !state.blocking && web_state.blocking {
        for item in web_state.issues {
            push_unique(&mut state.issues, item);
        }
        state.category = web_state.category;
        state.label = web_state.label;
        state.severity = web_state.severity;
        state.blocking = true;
        state.recoverable_busy = web_state.recoverable_busy;
    }
    state
}

/// Pre-print readiness check using the unified status table.
pub fn check_ready(status: &BrotherStatus) -> Result<()> {
    let state = evaluate(status);
    if state.blocking {
        bail!("{}", state.short_error());
    }
    Ok(())
}

/// Mid-print frame check during TCP completion wait or SNMP polling.
pub fn check_mid_print(status: &BrotherStatus) -> Result<()> {
    let mut fatal = Vec::new();
    let mut busy = Vec::new();
    evaluate_error_bits(
        status.series_code,
        Some(status.model_code),
        status.error_1,
        status.error_2,
        status.extended_error,
        &mut fatal,
        &mut busy,
    );
    if let Some(item) = fatal.first().or_else(|| busy.first()) {
        bail!("{}", item.label);
    }
    evaluate_notification(
        status.series_code,
        Some(status.model_code),
        status.state_type,
        status.notification_number,
        &mut fatal,
        &mut busy,
    );
    if let Some(item) = fatal.first() {
        bail!("{}", item.label);
    }
    evaluate_phase(
        status.phase_type,
        status.phase_number,
        &mut fatal,
        &mut busy,
    );
    if let Some(item) = fatal.first() {
        bail!("{}", item.label);
    }
    match status.state_type {
        0x00 | 0x01 | 0x05 | 0x06 => Ok(()),
        0x02 => bail!("设备报错"),
        0x04 => bail!("设备已关机"),
        other => {
            eprintln!("brother mid-print unknown state_type: 0x{other:02X}");
            bail!("未知状态")
        }
    }
}

/// Structured error list for `brother::media::describe` backed by the single canonical table.
pub fn describe_errors_json(cap: &Value) -> Vec<Value> {
    let byte = |name: &str| cap[name].as_u64().and_then(|v| u8::try_from(v).ok());
    let series_code = byte("series_code").unwrap_or(0x30);
    let model = byte("model_code");
    let mut result = Vec::new();
    for field in ["error_1", "error_2"] {
        let Some(value) = byte(field) else {
            continue;
        };
        for bit_index in 0..8_u8 {
            let mask = 1_u8 << bit_index;
            if value & mask == 0 {
                continue;
            }
            let known = bit_supported(series_code, model, field, bit_index)
                && lookup_bit(field, bit_index).is_some();
            let message = if known {
                lookup_bit(field, bit_index)
                    .expect("checked")
                    .label
                    .to_owned()
            } else {
                eprintln!("brother describe_errors_json unknown {field} bit mask: 0x{mask:02X}");
                "未知状态".to_owned()
            };
            result.push(json!({"field": field, "mask": mask, "known": known, "message": message}));
        }
    }
    if let Some(value) = byte("extended_error").filter(|v| *v != 0) {
        let rule = extended_supported(series_code, model, value)
            .then(|| lookup_extended_rule(value))
            .flatten();
        let known = rule.is_some();
        let message = rule.map_or_else(
            || {
                eprintln!("brother describe_errors_json unknown extended_error: 0x{value:02X}");
                "未知状态".to_owned()
            },
            |rule| rule.label.to_owned(),
        );
        result.push(
            json!({"field": "extended_error", "code": value, "known": known, "message": message}),
        );
    }
    result
}

#[cfg(test)]
#[path = "brother_status_tests.rs"]
mod tests;
