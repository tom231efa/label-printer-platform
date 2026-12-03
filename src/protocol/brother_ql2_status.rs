//! Pure 32-byte status decoding, error evaluation, media matching, and page progress tracking for
//! Brother next-generation QL2 (`ql2-bson`) printers. No socket or I/O access.
use super::{
    chip::{Ql2ChipColorStructure, Ql2LoadedChipMedia},
    media::{self, Ql2Media, Ql2MediaKind, Ql2MediaShape},
    models::{self, QL2_SERIES_CODE, Ql2Model},
};
use crate::protocol::device_state::{DeviceState, StatusIssue, StatusSeverity};
use anyhow::{Context, Result, bail, ensure};

pub use super::progress::{Ql2PageEvent, Ql2PageProgress};
use super::status_types::{ERROR_1_SPECS, ERROR_2_SPECS, error_category};
pub use super::status_types::{
    Ql2ExtendedError, Ql2LoadedMedia, Ql2LoadedMediaKind, Ql2Notification, Ql2Phase, Ql2Status,
    Ql2StatusError, Ql2StatusSummary, Ql2StatusType, REMAINING_LEVEL_MIN_VALID,
};

/// Parses a 32-byte Brother QL2 (`ql2-bson`) status frame.
pub fn parse_status(frame: &[u8; 32]) -> Result<Ql2Status> {
    ensure!(
        frame[..4] == [0x80, 0x20, 0x42, QL2_SERIES_CODE] && frame[5] == 0x30,
        "设备状态数据无效"
    );
    ensure!(frame[23] == 0x00, "不支持该设备状态格式");
    Ok(Ql2Status {
        series_code: frame[3],
        model_code: frame[4],
        country_reserved: frame[5],
        reserved_byte6: frame[6],
        extended_error: frame[7],
        error_1: frame[8],
        error_2: frame[9],
        media_width_code: frame[10],
        media_type: frame[11],
        media_sensor: frame[14],
        mode_flags: frame[15],
        remaining_level_raw: frame[16],
        media_length_code: frame[17],
        status_type: frame[18],
        phase_type: frame[19],
        phase_number: u16::from_be_bytes([frame[20], frame[21]]),
        notification_number: frame[22],
        color_mode_code: frame[25],
        raw_status_hex: frame.iter().map(|byte| format!("{byte:02X}")).collect(),
    })
}

/// Parses a byte slice expected to hold exactly one 32-byte QL2 status frame.
pub fn parse_status_slice(bytes: &[u8]) -> Result<Ql2Status> {
    let frame: &[u8; 32] = bytes.try_into().ok().context("设备状态响应不完整")?;
    parse_status(frame)
}

/// Extracts all active error entries from `error_1`, `error_2`, and `extended_error` (byte 7).
pub fn decode_errors(status: &Ql2Status) -> Vec<Ql2StatusError> {
    let model = models::find_by_code(status.series_code, status.model_code);
    let mut out = Vec::new();
    for (field, value, specs) in [
        ("error_1", status.error_1, ERROR_1_SPECS),
        ("error_2", status.error_2, ERROR_2_SPECS),
    ] {
        let supported_mask = model.map_or(0, |m| m.error_mask(field));
        for bit in 0..8_u8 {
            let mask = 1_u8 << bit;
            if value & mask == 0 {
                continue;
            }
            if supported_mask & mask != 0
                && let Some(spec) = specs.iter().find(|s| s.bit == bit)
            {
                out.push(Ql2StatusError {
                    field,
                    code: mask,
                    known: true,
                    label: spec.label.to_owned(),
                    action: spec.action.to_owned(),
                    recoverable_busy: spec.recoverable_busy,
                });
            } else {
                eprintln!("brother_ql2 unknown {field} bit mask: 0x{mask:02X}");
                out.push(Ql2StatusError {
                    field,
                    code: mask,
                    known: false,
                    label: "设备状态异常".to_owned(),
                    action: "请检查设备面板".to_owned(),
                    recoverable_busy: false,
                });
            }
        }
    }
    let ext = Ql2ExtendedError::from_byte(status.extended_error);
    if matches!(ext, Ql2ExtendedError::Unknown(_)) {
        eprintln!(
            "brother_ql2 unknown extended_error: 0x{:02X}",
            status.extended_error
        );
    }
    if let Some((label, action)) = ext.label_and_action() {
        out.push(Ql2StatusError {
            field: "extended_error",
            code: status.extended_error,
            known: !matches!(ext, Ql2ExtendedError::Unknown(_)),
            label: label.to_owned(),
            action: action.to_owned(),
            recoverable_busy: false,
        });
    }
    out
}

/// Confirms whether the loaded roll is a black/red two-color roll from live 32-byte status
/// (byte 25) and optional media-chip color structure (`media_color_type` @ `0x4E`).
///
/// Rules:
/// - If status byte 25 explicitly reports a non-zero non-bicolor code (e.g. `0x01` monochrome),
///   returns `false` even if a chip record were inconsistent.
/// - Otherwise, when a media chip was read: `BiColor` confirms `true`, `Monochrome` confirms
///   `false`, and `Unknown(_)` falls back to status byte 25 (`0x81`).
/// - When no media chip is available (e.g. TCP fallback without SNMP), falls back to status
///   byte 25 (`0x81`); an undetermined `0x00` is conservatively treated as monochrome (`false`).
pub const fn is_confirmed_two_color_roll(
    status: &Ql2Status,
    chip_color: Option<Ql2ChipColorStructure>,
) -> bool {
    if status.color_mode_code != 0x00 && !status.is_two_color_roll() {
        return false;
    }
    match chip_color {
        Some(Ql2ChipColorStructure::BiColor) => true,
        Some(Ql2ChipColorStructure::Monochrome) => false,
        Some(Ql2ChipColorStructure::Unknown(_)) | None => status.is_two_color_roll(),
    }
}

/// Decodes the currently loaded roll or die-cut label from a 32-byte QL2 status block.
pub fn decode_loaded_media(status: &Ql2Status) -> Ql2LoadedMedia {
    decode_loaded_media_with_chip(status, None)
}

/// Decodes the loaded roll combining 32-byte status with optional media-chip color structure.
pub fn decode_loaded_media_with_chip(
    status: &Ql2Status,
    chip_color: Option<Ql2ChipColorStructure>,
) -> Ql2LoadedMedia {
    let model = models::find_by_code(status.series_code, status.model_code);
    let two_color_roll = is_confirmed_two_color_roll(status, chip_color);
    if status.media_type == 0x00 {
        return Ql2LoadedMedia {
            raw_media_type: status.media_type,
            kind: Ql2LoadedMediaKind::NoMedia,
            width_code: status.media_width_code,
            length_code: status.media_length_code,
            two_color_roll,
            matched_code: None,
            matched_name: None,
            width_mm: None,
            length_mm: None,
            display_name: "未装标签卷".to_owned(),
        };
    }
    let Some(kind) = Ql2MediaKind::from_status_code(status.media_type) else {
        return Ql2LoadedMedia {
            raw_media_type: status.media_type,
            kind: Ql2LoadedMediaKind::Unknown(status.media_type),
            width_code: status.media_width_code,
            length_code: status.media_length_code,
            two_color_roll,
            matched_code: None,
            matched_name: None,
            width_mm: None,
            length_mm: None,
            display_name: "未识别标签卷".to_owned(),
        };
    };
    let loaded_kind = match kind {
        Ql2MediaKind::Continuous => Ql2LoadedMediaKind::Continuous,
        Ql2MediaKind::DieCut => Ql2LoadedMediaKind::DieCut,
    };
    if let Some(matched) = model.and_then(|m| {
        media::find_by_status(
            m,
            status.media_type,
            status.media_width_code,
            status.media_length_code,
        )
    }) {
        let suffix = if two_color_roll { "（黑红）" } else { "" };
        return Ql2LoadedMedia {
            raw_media_type: status.media_type,
            kind: loaded_kind,
            width_code: status.media_width_code,
            length_code: status.media_length_code,
            two_color_roll,
            matched_code: Some(matched.code.to_owned()),
            matched_name: Some(matched.name.to_owned()),
            width_mm: Some(matched.width_mm),
            length_mm: matched.length_mm,
            display_name: format!("{}{suffix}", matched.display_name()),
        };
    }
    let display_name = match kind {
        Ql2MediaKind::Continuous => format!("未支持连续卷 {} mm", status.media_width_code),
        Ql2MediaKind::DieCut => format!(
            "未支持模切标签 {}×{} mm",
            status.media_width_code, status.media_length_code
        ),
    };
    Ql2LoadedMedia {
        raw_media_type: status.media_type,
        kind: loaded_kind,
        width_code: status.media_width_code,
        length_code: status.media_length_code,
        two_color_roll,
        matched_code: None,
        matched_name: None,
        width_mm: None,
        length_mm: None,
        display_name,
    }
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

/// Validates a decoded media chip against `model` and live 32-byte `status`, returning a
/// ready-to-print dynamic [`Ql2Media`].
pub fn chip_media_for_status(
    status: &Ql2Status,
    model: &Ql2Model,
    chip: &Ql2LoadedChipMedia,
) -> Result<Ql2Media> {
    ensure!(
        status.series_code == model.series_code && status.model_code == model.model_code,
        "设备型号与所选不符"
    );
    let media = media::from_chip(model, chip)?;
    let loaded_kind = Ql2MediaKind::from_status_code(status.media_type).context("未识别标签卷")?;
    ensure!(
        loaded_kind == media.kind
            && status.media_width_code == media.wire_width_mm
            && status.media_length_code == media.wire_length_mm,
        "耗材芯片与设备状态不符"
    );
    Ok(media)
}

/// Evaluates a QL2 status frame into the platform's unified [`DeviceState`].
pub fn evaluate(status: &Ql2Status) -> DeviceState {
    evaluate_inner(status, false)
}

/// Evaluates a QL2 status frame, accepting a catalog-unknown roll when `chip` validates against
/// the live status and model.
pub fn evaluate_with_chip(status: &Ql2Status, chip: Option<&Ql2LoadedChipMedia>) -> DeviceState {
    let allow = models::find_by_code(status.series_code, status.model_code)
        .zip(chip)
        .is_some_and(|(m, c)| chip_media_for_status(status, m, c).is_ok());
    evaluate_inner(status, allow)
}

/// Evaluates a QL2 status frame for a resolved catalog or dynamic-chip `media`.
pub fn evaluate_for_media(status: &Ql2Status, media: &Ql2Media) -> DeviceState {
    evaluate_inner(status, media.is_dynamic_chip())
}

fn evaluate_inner(status: &Ql2Status, allow_unmatched_media: bool) -> DeviceState {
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
        let code = format!("{}:0x{:02X}", err.field, err.code);
        let cat = error_category(err.field, err.code, err.known);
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
    evaluate_notification(status, &mut fatal, &mut busy);
    evaluate_phase_and_type(status, &mut fatal, &mut busy);
    evaluate_media(status, model, allow_unmatched_media, &mut fatal);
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

fn evaluate_notification(
    status: &Ql2Status,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    match Ql2Notification::from_byte(status.notification_number) {
        Ql2Notification::None => {}
        Ql2Notification::CoverOpened => push_unique(
            fatal,
            make_issue(
                "notification:0x01",
                "舱盖未关",
                StatusSeverity::Error,
                "请关好舱盖",
                "cover_open",
            ),
        ),
        Ql2Notification::CoverClosed if status.status_type == 0x05 => push_unique(
            busy,
            make_issue(
                "notification:0x02",
                "舱盖已关好",
                StatusSeverity::Info,
                "等待设备就绪",
                "device_busy",
            ),
        ),
        Ql2Notification::CoverClosed => {}
        Ql2Notification::CoolingStarted => push_unique(
            busy,
            make_issue(
                "notification:0x03",
                "冷却中",
                StatusSeverity::Info,
                "打印头冷却中，完成后继续",
                "overheat",
            ),
        ),
        Ql2Notification::CoolingFinished if status.status_type == 0x05 => push_unique(
            busy,
            make_issue(
                "notification:0x04",
                "冷却完成",
                StatusSeverity::Info,
                "冷却完成，等待就绪",
                "device_busy",
            ),
        ),
        Ql2Notification::CoolingFinished => {}
        Ql2Notification::WaitingForPeeling => push_unique(
            busy,
            make_issue(
                "notification:0x05",
                "等待剥离标签",
                StatusSeverity::Info,
                "请取走已打印的标签",
                "device_wait_action",
            ),
        ),
        Ql2Notification::PeelingFinished if status.status_type == 0x05 => push_unique(
            busy,
            make_issue(
                "notification:0x06",
                "剥离已完成",
                StatusSeverity::Info,
                "等待继续打印",
                "device_busy",
            ),
        ),
        Ql2Notification::PeelingFinished => {}
        Ql2Notification::PrinterPaused => push_unique(
            busy,
            make_issue(
                "notification:0x07",
                "打印已暂停",
                StatusSeverity::Info,
                "设备已暂停，请确认面板",
                "device_wait_action",
            ),
        ),
        Ql2Notification::WaitingForCutting => push_unique(
            busy,
            make_issue(
                "notification:0x0B",
                "等待裁切标签",
                StatusSeverity::Info,
                "请完成裁切后继续",
                "device_wait_action",
            ),
        ),
        Ql2Notification::CuttingFinished if status.status_type == 0x05 => push_unique(
            busy,
            make_issue(
                "notification:0x0C",
                "裁切已完成",
                StatusSeverity::Info,
                "等待设备就绪",
                "device_busy",
            ),
        ),
        Ql2Notification::CuttingFinished => {}
        Ql2Notification::Unknown(other) => {
            eprintln!("brother_ql2 unknown notification: 0x{other:02X}");
            push_unique(
                fatal,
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
}

fn evaluate_phase_and_type(
    status: &Ql2Status,
    fatal: &mut Vec<StatusIssue>,
    busy: &mut Vec<StatusIssue>,
) {
    match Ql2Phase::from_bytes(status.phase_type, status.phase_number) {
        Ql2Phase::WaitingToReceive => {}
        Ql2Phase::Printing => push_unique(
            busy,
            make_issue(
                format!("phase:{}/{}", status.phase_type, status.phase_number),
                "打印中",
                StatusSeverity::Info,
                "正在打印，请稍候",
                "device_busy",
            ),
        ),
        Ql2Phase::Unknown(kind, num) => {
            eprintln!("brother_ql2 unknown phase: {kind}/{num}");
            push_unique(
                fatal,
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
    match Ql2StatusType::from_byte(status.status_type) {
        Ql2StatusType::ReplyToRequest | Ql2StatusType::PhaseChange => {}
        Ql2StatusType::PrintingCompleted => push_unique(
            busy,
            make_issue(
                "status_type:0x01",
                "打印完成",
                StatusSeverity::Info,
                "上一张刚完成，请稍候",
                "device_busy",
            ),
        ),
        Ql2StatusType::ErrorOccurred if fatal.is_empty() && busy.is_empty() => push_unique(
            fatal,
            make_issue(
                "status_type:0x02",
                "设备报错",
                StatusSeverity::Error,
                "请检查设备并排除故障",
                "hardware_fault",
            ),
        ),
        Ql2StatusType::ErrorOccurred => {}
        Ql2StatusType::OffLine => push_unique(
            fatal,
            make_issue(
                "status_type:0x03",
                "设备离线",
                StatusSeverity::Error,
                "请检查设备连接状态",
                "offline_unreachable",
            ),
        ),
        Ql2StatusType::TurnedOff => push_unique(
            fatal,
            make_issue(
                "status_type:0x04",
                "设备已关机",
                StatusSeverity::Error,
                "请打开设备电源",
                "power_off",
            ),
        ),
        Ql2StatusType::Notification if fatal.is_empty() && busy.is_empty() => push_unique(
            busy,
            make_issue(
                format!("status_type:0x{:02X}", status.status_type),
                "设备处理中",
                StatusSeverity::Info,
                "设备处理中，请稍候",
                "device_busy",
            ),
        ),
        Ql2StatusType::Notification => {}
        Ql2StatusType::Unknown(other) => {
            eprintln!("brother_ql2 unknown status_type: 0x{other:02X}");
            push_unique(
                fatal,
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
}

fn evaluate_media(
    status: &Ql2Status,
    model: Option<&Ql2Model>,
    allow_unmatched_media: bool,
    fatal: &mut Vec<StatusIssue>,
) {
    let loaded = decode_loaded_media(status);
    match loaded.kind {
        Ql2LoadedMediaKind::NoMedia => push_unique(
            fatal,
            make_issue(
                "media:0x00",
                "未装标签卷",
                StatusSeverity::Error,
                "请装入标签卷并关好舱盖",
                "no_media",
            ),
        ),
        Ql2LoadedMediaKind::Unknown(code) => {
            eprintln!("brother_ql2 unknown media type: 0x{code:02X}");
            push_unique(
                fatal,
                make_issue(
                    format!("media:0x{code:02X}"),
                    "未识别标签卷",
                    StatusSeverity::Error,
                    "请更换支持的标签卷",
                    "media_mismatch",
                ),
            );
        }
        Ql2LoadedMediaKind::Continuous | Ql2LoadedMediaKind::DieCut => {
            if model.is_some() && loaded.matched_code.is_none() && !allow_unmatched_media {
                push_unique(
                    fatal,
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
}

/// Produces a complete decoded summary of a 32-byte QL2 status frame.
pub fn summarize(status: &Ql2Status) -> Ql2StatusSummary {
    summarize_inner(status, None, None)
}

/// Produces a complete decoded summary combining status frame and optional chip color structure.
pub fn summarize_with_chip(
    status: &Ql2Status,
    chip_color: Option<Ql2ChipColorStructure>,
) -> Ql2StatusSummary {
    summarize_inner(status, chip_color, None)
}

/// Produces a complete decoded summary combining status frame and full loaded media-chip record.
pub fn summarize_with_loaded_chip(
    status: &Ql2Status,
    chip: Option<&Ql2LoadedChipMedia>,
) -> Ql2StatusSummary {
    let model = models::find_by_code(status.series_code, status.model_code);
    let dyn_media = model.zip(chip).and_then(|(m, c)| {
        chip_media_for_status(status, m, c)
            .ok()
            .map(|med| (med, c.display_name.as_str()))
    });
    summarize_inner(status, chip.map(|c| c.color_structure), dyn_media)
}

/// Produces a decoded summary for a known or dynamic-chip `media` (used after network job finish).
pub fn summarize_for_media(status: &Ql2Status, media: &Ql2Media) -> Ql2StatusSummary {
    let matches_dyn = media.is_dynamic_chip()
        && Ql2MediaKind::from_status_code(status.media_type) == Some(media.kind)
        && status.media_width_code == media.wire_width_mm
        && status.media_length_code == media.wire_length_mm;
    let dyn_media = matches_dyn.then_some((*media, media.name));
    summarize_inner(status, None, dyn_media)
}

fn summarize_inner(
    status: &Ql2Status,
    chip_color: Option<Ql2ChipColorStructure>,
    dyn_media: Option<(Ql2Media, &str)>,
) -> Ql2StatusSummary {
    let model = models::find_by_code(status.series_code, status.model_code);
    let mut loaded_media = decode_loaded_media_with_chip(status, chip_color);
    let chip_ok = loaded_media.matched_code.is_none() && dyn_media.is_some();
    if let (true, Some((med, label))) = (chip_ok, dyn_media) {
        loaded_media.width_mm = Some(med.width_mm);
        loaded_media.length_mm = med.length_mm;
        let suffix = if loaded_media.two_color_roll {
            "（黑红）"
        } else {
            ""
        };
        if !label.trim().is_empty() && label != "芯片耗材" {
            loaded_media.display_name = format!("{}{suffix}", label.trim());
        } else {
            loaded_media.display_name = match (med.kind, med.shape) {
                (Ql2MediaKind::Continuous, _) => {
                    format!("连续卷 {} mm{suffix}", med.wire_width_mm)
                }
                (Ql2MediaKind::DieCut, Ql2MediaShape::Round) => {
                    format!("{} mm 圆形{suffix}", med.wire_width_mm)
                }
                (Ql2MediaKind::DieCut, Ql2MediaShape::Glasses) => {
                    format!(
                        "{}×{} mm 眼镜标签{suffix}",
                        med.wire_width_mm, med.wire_length_mm
                    )
                }
                (Ql2MediaKind::DieCut, Ql2MediaShape::PriceTag) => {
                    format!(
                        "{}×{} mm 价签{suffix}",
                        med.wire_width_mm, med.wire_length_mm
                    )
                }
                (Ql2MediaKind::DieCut, Ql2MediaShape::Wristband) => {
                    format!(
                        "{}×{} mm 腕带{suffix}",
                        med.wire_width_mm, med.wire_length_mm
                    )
                }
                (Ql2MediaKind::DieCut, Ql2MediaShape::SelfExpiring) => {
                    format!(
                        "{}×{} mm 自失效标签{suffix}",
                        med.wire_width_mm, med.wire_length_mm
                    )
                }
                (Ql2MediaKind::DieCut, _) => format!(
                    "模切标签 {}×{} mm{suffix}",
                    med.wire_width_mm, med.wire_length_mm
                ),
            };
        }
    }
    let errors = decode_errors(status);
    let device_state = evaluate_inner(status, chip_ok);
    let can_print = model.is_some()
        && !device_state.blocking
        && (loaded_media.matched_code.is_some() || chip_ok);
    Ql2StatusSummary {
        model_name: model.map(|m| m.name),
        status_type: Ql2StatusType::from_byte(status.status_type),
        phase: Ql2Phase::from_bytes(status.phase_type, status.phase_number),
        notification: Ql2Notification::from_byte(status.notification_number),
        extended_error: Ql2ExtendedError::from_byte(status.extended_error),
        supports_mode9: status.supports_mode9(),
        remaining_percent: status.remaining_percent(),
        loaded_media,
        can_print,
        device_state,
        errors,
    }
}

/// Pre-print readiness check independent of target media.
pub fn check_ready(status: &Ql2Status) -> Result<()> {
    let state = evaluate(status);
    if state.blocking {
        bail!("{}", state.short_error());
    }
    Ok(())
}

/// Pre-print readiness and media-match check for a specific target `model` and `media`.
pub fn check_ready_for(status: &Ql2Status, model: &Ql2Model, media: &Ql2Media) -> Result<()> {
    ensure!(
        status.series_code == model.series_code && status.model_code == model.model_code,
        "设备型号与所选不符"
    );
    ensure!(media.is_supported_by(model), "该机型不支持此耗材规格");
    let state = evaluate_inner(status, media.is_dynamic_chip());
    if state.blocking {
        bail!("{}", state.short_error());
    }
    let loaded_kind = Ql2MediaKind::from_status_code(status.media_type).context("未识别标签卷")?;
    ensure!(
        loaded_kind == media.kind
            && status.media_width_code == media.wire_width_mm
            && status.media_length_code == media.wire_length_mm,
        "装载耗材与所选不符"
    );
    Ok(())
}

fn check_mid_print_state(status: &Ql2Status) -> Result<()> {
    match Ql2Notification::from_byte(status.notification_number) {
        Ql2Notification::CoverOpened => bail!("舱盖未关"),
        Ql2Notification::Unknown(_) => bail!("设备状态异常"),
        _ => {}
    }
    if matches!(
        Ql2Phase::from_bytes(status.phase_type, status.phase_number),
        Ql2Phase::Unknown(_, _)
    ) {
        bail!("设备状态异常");
    }
    match Ql2StatusType::from_byte(status.status_type) {
        Ql2StatusType::ReplyToRequest
        | Ql2StatusType::PrintingCompleted
        | Ql2StatusType::Notification
        | Ql2StatusType::PhaseChange => Ok(()),
        Ql2StatusType::ErrorOccurred => bail!("设备报错"),
        Ql2StatusType::OffLine => bail!("设备离线"),
        Ql2StatusType::TurnedOff => bail!("设备已关机"),
        Ql2StatusType::Unknown(_) => bail!("设备状态异常"),
    }
}

/// Mid-print check for automatic notification frames received over a bidirectional channel.
pub fn check_mid_print(status: &Ql2Status) -> Result<()> {
    if let Some(err) = decode_errors(status).first() {
        bail!("{}", err.label);
    }
    check_mid_print_state(status)
}

/// Mid-print check for SNMP polled frames where transient busy bits (`Printer in use`,
/// `Expansion buffer full`) are expected while the job is actively printing.
pub fn check_mid_print_polled(status: &Ql2Status) -> Result<()> {
    if let Some(fatal) = decode_errors(status)
        .into_iter()
        .find(|err| !err.recoverable_busy)
    {
        bail!("{}", fatal.label);
    }
    check_mid_print_state(status)
}
