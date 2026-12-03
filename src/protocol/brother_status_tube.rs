//! Dedicated dual-bay PVC tube status decoding (bytes 26–29) and tube extended errors
//! (`0x14`, `0x20`, `0x22`) for `PT-E800T`, `PT-E800TK`, and `PT-E850TKW`.
use super::{CodeRule, series_for};
use crate::{
    models,
    protocol::{
        brother::BrotherStatus,
        device_state::{StatusIssue, StatusSeverity},
    },
};
use serde::Serialize;

/// Decoded tube-bay status bytes (offsets 26–29 of the 32-byte status frame) on dual-bay
/// industrial tube printers (`PT-E800T`, `PT-E800TK`, `PT-E850TKW`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TubeBayStatus {
    /// Byte 26: tube ribbon ink colour code (Brother text colour code).
    pub ink_color_code: u8,
    /// Byte 27: tube presence (`0` = absent, non-zero = inserted).
    pub tube_code: u8,
    /// Byte 28: tube ribbon cassette presence (`0` = absent, non-zero = inserted).
    pub ribbon_code: u8,
    /// Byte 29: tube ribbon remaining level (`3` or `4` = depleted).
    pub ribbon_level: u8,
}

impl TubeBayStatus {
    pub fn tube_present(self) -> bool {
        self.tube_code != 0
    }

    pub fn ribbon_present(self) -> bool {
        self.ribbon_code != 0
    }

    pub fn ribbon_depleted(self) -> bool {
        matches!(self.ribbon_level, 3 | 4)
    }

    pub fn ready_for_pvc(self) -> bool {
        self.tube_present() && self.ribbon_present() && !self.ribbon_depleted()
    }
}

fn raw_byte(hex: &str, index: usize) -> Option<u8> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let start = index * 2;
    u8::from_str_radix(hex.get(start..start + 2)?, 16).ok()
}

/// Decodes bytes 26–29 of a 32-byte Brother status block when the reporting model belongs to the
/// dual-bay PVC tube series (`PT-E800T` / `PT-E800TK` / `PT-E850TKW`) and `raw_status_hex` carries
/// a full 32-byte hex frame.
pub fn tube_bay_status(status: &BrotherStatus) -> Option<TubeBayStatus> {
    if series_for(status.series_code, Some(status.model_code)) != Some(&models::brother::E800T) {
        return None;
    }
    Some(TubeBayStatus {
        ink_color_code: raw_byte(&status.raw_status_hex, 26)?,
        tube_code: raw_byte(&status.raw_status_hex, 27)?,
        ribbon_code: raw_byte(&status.raw_status_hex, 28)?,
        ribbon_level: raw_byte(&status.raw_status_hex, 29)?,
    })
}

/// Extended error byte (offset 7) codes specific to the dual-bay PVC tube mechanism.
pub(super) fn lookup_tube_extended(code_val: u8) -> Option<CodeRule> {
    let (official_name, label, action, category) = match code_val {
        0x14 => (
            "Tube ribbon cassette missing",
            "未装套管碳带",
            "请装入套管碳带盒",
            "no_media",
        ),
        0x20 => (
            "Tube not loaded",
            "套管未正确装入",
            "请检查套管安装",
            "no_media",
        ),
        0x22 => (
            "Tube cutter jam",
            "套管切刀故障",
            "请检查套管切刀并重试",
            "cutter_fault",
        ),
        _ => return None,
    };
    Some(CodeRule {
        code: code_val,
        official_name,
        label,
        action,
        severity: StatusSeverity::Error,
        recoverable_busy: false,
        category,
    })
}

/// Evaluates the tube bay when a dual-bay PVC status reports either an empty tape bay (`0x00`) or
/// explicit PVC tube media (`0x12`). Returns `true` when the tube bay handled `0x00` (so the
/// caller should not also emit a tape-absent error).
pub(super) fn evaluate_tube_bay(status: &BrotherStatus, fatal: &mut Vec<StatusIssue>) -> bool {
    let Some(bay) = tube_bay_status(status) else {
        return false;
    };
    let push_issue = |fatal: &mut Vec<StatusIssue>,
                      code: &str,
                      label: &str,
                      action: &str,
                      category: &'static str| {
        if !fatal.iter().any(|existing| existing.label == label) {
            fatal.push(StatusIssue::with_category(
                code,
                label,
                StatusSeverity::Error,
                action,
                category,
            ));
        }
    };
    match status.media_type {
        0x00 => {
            if !bay.tube_present() {
                return false;
            }
            if !bay.ribbon_present() {
                push_issue(
                    fatal,
                    "tube_ribbon:absent",
                    "未装套管碳带",
                    "请装入套管碳带盒",
                    "no_media",
                );
            } else if bay.ribbon_depleted() {
                push_issue(
                    fatal,
                    "tube_ribbon:depleted",
                    "套管碳带已用完",
                    "请更换套管碳带盒",
                    "media_end",
                );
            }
            true
        }
        0x12 => {
            if !bay.tube_present() {
                push_issue(
                    fatal,
                    "tube:absent",
                    "未装 PVC 套管",
                    "请装入 PVC 套管",
                    "no_media",
                );
            } else if !bay.ribbon_present() {
                push_issue(
                    fatal,
                    "tube_ribbon:absent",
                    "未装套管碳带",
                    "请装入套管碳带盒",
                    "no_media",
                );
            } else if bay.ribbon_depleted() {
                push_issue(
                    fatal,
                    "tube_ribbon:depleted",
                    "套管碳带已用完",
                    "请更换套管碳带盒",
                    "media_end",
                );
            }
            false
        }
        _ => false,
    }
}
