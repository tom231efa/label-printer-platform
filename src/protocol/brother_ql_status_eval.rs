//! Status evaluation, summary assembly, and pre-print/mid-print readiness checks for Brother QL
//! (`ql-g`) printers.

use super::{
    QlLoadedMediaKind, QlNotification, QlPhase, QlStatus, QlStatusSummary, QlStatusType,
    decode_errors, decode_loaded_media, error_category,
};
use crate::protocol::{
    brother_ql::{
        media::{QlMedia, QlMediaKind},
        models::{self, QlModel},
    },
    device_state::{DeviceState, StatusIssue, StatusSeverity},
};
use anyhow::{Context, Result, bail, ensure};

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

/// Evaluates a QL status frame into the platform's unified `DeviceState`.
pub fn evaluate(status: &QlStatus) -> DeviceState {
    let mut fatal = Vec::new();
    let mut busy = Vec::new();
    let model = models::find_by_code(status.series_code, status.model_code);
    if model.is_none() {
        push_unique(
            &mut fatal,
            make_issue(
                format!("model:0x{:02X}", status.model_code),
                "不支持该设备型号",
                StatusSeverity::Error,
                "请确认设备型号",
                "model_mismatch",
            ),
        );
    }
    for err in decode_errors(status) {
        let code = format!("{}:0x{:02X}", err.field, err.mask);
        let cat = error_category(err.field, err.mask, err.known);
        if err.recoverable_busy {
            push_unique(
                &mut busy,
                make_issue(code, err.label, StatusSeverity::Info, err.action, cat),
            );
        } else {
            push_unique(
                &mut fatal,
                make_issue(code, err.label, StatusSeverity::Error, err.action, cat),
            );
        }
    }
    match QlNotification::from_byte(status.notification_number) {
        QlNotification::None => {}
        QlNotification::CoolingStarted => push_unique(
            &mut busy,
            make_issue(
                "notification:0x03",
                "冷却中",
                StatusSeverity::Info,
                "打印头冷却中，完成后继续",
                "overheat",
            ),
        ),
        QlNotification::CoolingFinished => {
            if status.status_type == 0x05 {
                push_unique(
                    &mut busy,
                    make_issue(
                        "notification:0x04",
                        "冷却完成",
                        StatusSeverity::Info,
                        "冷却完成，等待就绪",
                        "device_busy",
                    ),
                );
            }
        }
        QlNotification::Unknown(other) => {
            eprintln!("brother_ql unknown notification: 0x{other:02X}");
            push_unique(
                &mut fatal,
                make_issue(
                    format!("notification:0x{other:02X}"),
                    "设备状态异常",
                    StatusSeverity::Error,
                    "请检查设备状态并重新同步",
                    "unknown_state",
                ),
            );
        }
    }
    match QlPhase::from_bytes(status.phase_type, status.phase_number) {
        QlPhase::WaitingToReceive => {}
        QlPhase::Printing => push_unique(
            &mut busy,
            make_issue(
                "phase:1/0",
                "打印中",
                StatusSeverity::Info,
                "正在打印，请稍候",
                "device_busy",
            ),
        ),
        QlPhase::Unknown(kind, num) => {
            eprintln!("brother_ql unknown phase: {kind}/{num}");
            push_unique(
                &mut fatal,
                make_issue(
                    format!("phase:{kind}/{num}"),
                    "设备状态异常",
                    StatusSeverity::Error,
                    "请检查设备状态并重新同步",
                    "unknown_state",
                ),
            );
        }
    }
    match QlStatusType::from_byte(status.status_type) {
        QlStatusType::ReplyToRequest | QlStatusType::PhaseChange => {}
        QlStatusType::PrintingCompleted => push_unique(
            &mut busy,
            make_issue(
                "status_type:0x01",
                "打印完成",
                StatusSeverity::Info,
                "上一张刚完成，请稍候",
                "device_busy",
            ),
        ),
        QlStatusType::ErrorOccurred => {
            if fatal.is_empty() && busy.is_empty() {
                push_unique(
                    &mut fatal,
                    make_issue(
                        "status_type:0x02",
                        "设备报错",
                        StatusSeverity::Error,
                        "请检查设备并排除故障",
                        "hardware_fault",
                    ),
                );
            }
        }
        QlStatusType::TurnedOff => push_unique(
            &mut fatal,
            make_issue(
                "status_type:0x04",
                "设备已关机",
                StatusSeverity::Error,
                "请打开设备电源",
                "power_off",
            ),
        ),
        QlStatusType::Notification => {
            if fatal.is_empty() && busy.is_empty() {
                push_unique(
                    &mut busy,
                    make_issue(
                        format!("status_type:0x{:02X}", status.status_type),
                        "设备处理中",
                        StatusSeverity::Info,
                        "设备处理中，请稍候",
                        "device_busy",
                    ),
                );
            }
        }
        QlStatusType::Unknown(other) => {
            eprintln!("brother_ql unknown status_type: 0x{other:02X}");
            push_unique(
                &mut fatal,
                make_issue(
                    format!("status_type:0x{other:02X}"),
                    "设备状态异常",
                    StatusSeverity::Error,
                    "请检查设备状态并重新同步",
                    "unknown_state",
                ),
            );
        }
    }
    let loaded = decode_loaded_media(status);
    match loaded.kind {
        QlLoadedMediaKind::NoMedia => push_unique(
            &mut fatal,
            make_issue(
                "media:0x00",
                "未装标签卷",
                StatusSeverity::Error,
                "请装入标签卷并关好舱盖",
                "no_media",
            ),
        ),
        QlLoadedMediaKind::Unknown(code) => {
            eprintln!("brother_ql unknown media type: 0x{code:02X}");
            push_unique(
                &mut fatal,
                make_issue(
                    format!("media:0x{code:02X}"),
                    "未识别标签卷",
                    StatusSeverity::Error,
                    "请更换支持的标签卷",
                    "media_mismatch",
                ),
            );
        }
        QlLoadedMediaKind::Continuous | QlLoadedMediaKind::DieCut => {
            if model.is_some() && loaded.matched_code.is_none() {
                push_unique(
                    &mut fatal,
                    make_issue(
                        format!(
                            "media:{}/{}x{}",
                            status.media_type, status.media_width_code, status.media_length_code
                        ),
                        "不支持该标签规格",
                        StatusSeverity::Error,
                        "请更换支持的标签卷",
                        "media_mismatch",
                    ),
                );
            }
        }
    }
    if !fatal.is_empty() {
        let label = fatal[0].label.clone();
        fatal.append(&mut busy);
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
        return DeviceState {
            category: "busy".into(),
            label,
            severity: StatusSeverity::Info,
            blocking: true,
            recoverable_busy: true,
            issues: busy,
        };
    }
    DeviceState::ready()
}

/// Produces a complete decoded summary of a 32-byte QL status frame.
pub fn summarize(status: &QlStatus) -> QlStatusSummary {
    let model = models::find_by_code(status.series_code, status.model_code);
    let loaded_media = decode_loaded_media(status);
    let errors = decode_errors(status);
    let device_state = evaluate(status);
    let can_print =
        model.is_some() && !device_state.blocking && loaded_media.matched_code.is_some();
    QlStatusSummary {
        model_name: model.map(|m| m.name),
        status_type: QlStatusType::from_byte(status.status_type),
        phase: QlPhase::from_bytes(status.phase_type, status.phase_number),
        notification: QlNotification::from_byte(status.notification_number),
        loaded_media,
        can_print,
        device_state,
        errors,
    }
}

/// Pre-print readiness check independent of target media.
pub fn check_ready(status: &QlStatus) -> Result<()> {
    let state = evaluate(status);
    if state.blocking {
        bail!("{}", state.short_error());
    }
    Ok(())
}

/// True when status byte 11 reports a QL-1115NWB direct-thermal roll (`0x8A` or `0x8B`).
pub const fn is_dt_status_code(code: u8) -> bool {
    matches!(code, 0x8A | 0x8B)
}

/// Pre-print readiness and media-match check for a specific target `model` and `media`.
pub fn check_ready_for(status: &QlStatus, model: &QlModel, media: &QlMedia) -> Result<()> {
    ensure!(
        status.series_code == model.series_code && status.model_code == model.model_code,
        "设备型号与所选不符"
    );
    ensure!(media.is_supported_by(model), "该机型不支持该标签规格");
    check_ready(status)?;
    let loaded_kind = QlMediaKind::from_status_code(status.media_type).context("未识别标签卷")?;
    ensure!(
        loaded_kind == media.kind
            && is_dt_status_code(status.media_type) == media.is_dt
            && status.media_width_code == media.wire_width_mm
            && status.media_length_code == media.wire_length_for(model),
        "装载耗材与所选不符"
    );
    Ok(())
}

fn check_mid_print_state(status: &QlStatus) -> Result<()> {
    if matches!(
        QlNotification::from_byte(status.notification_number),
        QlNotification::Unknown(_)
    ) || matches!(
        QlPhase::from_bytes(status.phase_type, status.phase_number),
        QlPhase::Unknown(_, _)
    ) {
        bail!("设备状态异常");
    }
    match QlStatusType::from_byte(status.status_type) {
        QlStatusType::ReplyToRequest
        | QlStatusType::PrintingCompleted
        | QlStatusType::Notification
        | QlStatusType::PhaseChange => Ok(()),
        QlStatusType::ErrorOccurred => bail!("设备报错"),
        QlStatusType::TurnedOff => bail!("设备已关机"),
        QlStatusType::Unknown(_) => bail!("设备状态异常"),
    }
}

/// Mid-print check for automatic notification frames received over a bidirectional channel.
pub fn check_mid_print(status: &QlStatus) -> Result<()> {
    if let Some(err) = decode_errors(status).first() {
        bail!("{}", err.label);
    }
    check_mid_print_state(status)
}

/// Mid-print check for SNMP polled frames where transient busy bits (`Printer in use`,
/// `Expansion buffer full`) are expected while the job is actively printing.
pub fn check_mid_print_polled(status: &QlStatus) -> Result<()> {
    if let Some(fatal) = decode_errors(status)
        .into_iter()
        .find(|err| !err.recoverable_busy)
    {
        bail!("{}", fatal.label);
    }
    check_mid_print_state(status)
}
