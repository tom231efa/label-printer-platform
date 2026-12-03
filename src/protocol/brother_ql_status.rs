//! Pure 32-byte status decoding, error evaluation, media matching, and page progress tracking for
//! Brother QL (`ql-g`) printers. No socket or I/O access.
//!
//! Sources:
//! - Raster Command Reference: QL-600 / QL-710W / QL-720NW v1.02, pp.22–26
//! - Raster Command Reference: QL-800 / QL-810W / QL-820NWB v1.01, pp.23–27
//! - Raster Command Reference: QL-1100 / QL-1110NWB / QL-1115NWB v1.00, pp.23–28
#[path = "brother_ql_status_eval.rs"]
mod eval;

use super::{
    media::{self, QlMediaKind},
    models::{self, QL_SERIES_CODE},
};
use crate::protocol::device_state::DeviceState;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub use super::progress::{QlPageEvent, QlPageProgress};
pub use eval::{
    check_mid_print, check_mid_print_polled, check_ready, check_ready_for, evaluate,
    is_dt_status_code, summarize,
};

/// Parsed fields of a Brother QL 32-byte status frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QlStatus {
    pub series_code: u8,
    pub model_code: u8,
    pub country_reserved: u8,
    /// Byte 6: `0x30` on QL-600/8xx, `0x00` on QL-11xx.
    pub reserved_byte6: u8,
    /// Byte 7: fixed `0x00`.
    pub reserved_byte7: u8,
    pub error_1: u8,
    pub error_2: u8,
    pub media_width_code: u8,
    /// Raw byte 11 (`0x00` no media, `0x0A`/`0x4A` continuous, `0x0B`/`0x4B` die-cut).
    pub media_type: u8,
    /// Byte 14: `0x3F` on QL-600/8xx, not set on QL-11xx.
    pub media_sensor: u8,
    /// Byte 15: value specified by `ESC i M`, or `0x00`.
    pub mode_flags: u8,
    pub media_length_code: u8,
    pub status_type: u8,
    pub phase_type: u8,
    pub phase_number: u16,
    pub notification_number: u8,
    pub raw_status_hex: String,
}

impl QlStatus {
    /// Extracts byte `index` (`0..32`) from the preserved 32-byte raw hex status block.
    pub fn raw_byte(&self, index: usize) -> Option<u8> {
        let start = index.checked_mul(2)?;
        let end = start.checked_add(2)?;
        u8::from_str_radix(self.raw_status_hex.get(start..end)?, 16).ok()
    }

    /// Best-effort black/red DK-2251 roll indicator on QL-8xx models (status byte 25 bit 7).
    /// Official manuals mark byte 25 reserved; real QL-8xx hardware sets bit 7 when a 62 mm
    /// black/red roll is installed. Always returns `false` on non-QL-8xx models or other media.
    pub fn is_two_color_roll(&self) -> bool {
        let Some(model) = models::find_by_code(self.series_code, self.model_code) else {
            return false;
        };
        if !model.options.two_color_black_red {
            return false;
        }
        QlMediaKind::from_status_code(self.media_type) == Some(QlMediaKind::Continuous)
            && self.media_width_code == 62
            && self.raw_byte(25).is_some_and(|byte| byte & 0x80 != 0)
    }
}

/// Decoded status type (byte 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlStatusType {
    ReplyToRequest,
    PrintingCompleted,
    ErrorOccurred,
    TurnedOff,
    Notification,
    PhaseChange,
    Unknown(u8),
}

impl QlStatusType {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0x00 => Self::ReplyToRequest,
            0x01 => Self::PrintingCompleted,
            0x02 => Self::ErrorOccurred,
            0x04 => Self::TurnedOff,
            0x05 => Self::Notification,
            0x06 => Self::PhaseChange,
            other => Self::Unknown(other),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ReplyToRequest => "状态查询响应",
            Self::PrintingCompleted => "打印完成",
            Self::ErrorOccurred => "设备报错",
            Self::TurnedOff => "设备已关机",
            Self::Notification => "状态通知",
            Self::PhaseChange => "阶段变化",
            Self::Unknown(_) => "未知状态",
        }
    }
}

/// Decoded phase state (bytes 19..=21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlPhase {
    WaitingToReceive,
    Printing,
    Unknown(u8, u16),
}

impl QlPhase {
    pub const fn from_bytes(phase_type: u8, phase_number: u16) -> Self {
        match (phase_type, phase_number) {
            (0x00, 0x0000) => Self::WaitingToReceive,
            (0x01, 0x0000) => Self::Printing,
            (kind, number) => Self::Unknown(kind, number),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::WaitingToReceive => "就绪",
            Self::Printing => "打印中",
            Self::Unknown(_, _) => "未知阶段",
        }
    }
}

/// Decoded notification number (byte 22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlNotification {
    None,
    CoolingStarted,
    CoolingFinished,
    Unknown(u8),
}

impl QlNotification {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0x00 => Self::None,
            0x03 => Self::CoolingStarted,
            0x04 => Self::CoolingFinished,
            other => Self::Unknown(other),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "无通知",
            Self::CoolingStarted => "冷却中",
            Self::CoolingFinished => "冷却完成",
            Self::Unknown(_) => "未知通知",
        }
    }
}

/// Decoded media kind reported by status byte 11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QlLoadedMediaKind {
    NoMedia,
    Continuous,
    DieCut,
    Unknown(u8),
}

/// Answers "what roll/label is currently loaded".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QlLoadedMedia {
    pub raw_media_type: u8,
    pub kind: QlLoadedMediaKind,
    pub width_code: u8,
    pub length_code: u8,
    pub matched_code: Option<String>,
    pub matched_name: Option<String>,
    pub width_mm: Option<f64>,
    pub length_mm: Option<f64>,
    pub display_name: String,
}

/// Structured error entry extracted from `error_1` (byte 8) or `error_2` (byte 9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QlStatusError {
    pub field: &'static str,
    pub mask: u8,
    pub known: bool,
    pub label: String,
    pub action: String,
    pub recoverable_busy: bool,
}

/// Complete decoded summary answering what roll is loaded, whether printing is allowed, current
/// phase/notification, and every active error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QlStatusSummary {
    pub model_name: Option<&'static str>,
    pub status_type: QlStatusType,
    pub phase: QlPhase,
    pub notification: QlNotification,
    pub loaded_media: QlLoadedMedia,
    pub can_print: bool,
    pub device_state: DeviceState,
    pub errors: Vec<QlStatusError>,
}

#[derive(Debug, Clone, Copy)]
struct BitSpec {
    bit: u8,
    label: &'static str,
    action: &'static str,
    recoverable_busy: bool,
    category: &'static str,
}

const ERROR_1_SPECS: &[BitSpec] = &[
    BitSpec {
        bit: 0,
        label: "未装标签卷",
        action: "请装入标签卷并关好舱盖",
        recoverable_busy: false,
        category: "no_media",
    },
    BitSpec {
        bit: 1,
        label: "标签已用完",
        action: "请更换新的标签卷",
        recoverable_busy: false,
        category: "media_end",
    },
    BitSpec {
        bit: 2,
        label: "切刀故障",
        action: "请检查切刀并清除卡纸",
        recoverable_busy: false,
        category: "cutter_fault",
    },
    BitSpec {
        bit: 4,
        label: "设备使用中",
        action: "设备正在处理任务，请稍候",
        recoverable_busy: true,
        category: "device_busy",
    },
    BitSpec {
        bit: 5,
        label: "设备已关机",
        action: "请打开设备电源",
        recoverable_busy: false,
        category: "power_off",
    },
    BitSpec {
        bit: 7,
        label: "风扇故障",
        action: "请检查设备风扇并重启",
        recoverable_busy: false,
        category: "hardware_fault",
    },
];

const ERROR_2_SPECS: &[BitSpec] = &[
    BitSpec {
        bit: 0,
        label: "请更换标签卷",
        action: "装载耗材与任务不符，请更换",
        recoverable_busy: false,
        category: "media_mismatch",
    },
    BitSpec {
        bit: 1,
        label: "打印缓冲已满",
        action: "设备缓冲已满，请稍候",
        recoverable_busy: true,
        category: "device_busy",
    },
    BitSpec {
        bit: 2,
        label: "通信错误",
        action: "请检查连接后重试",
        recoverable_busy: false,
        category: "offline_unreachable",
    },
    BitSpec {
        bit: 4,
        label: "舱盖未关",
        action: "请关好舱盖",
        recoverable_busy: false,
        category: "cover_open",
    },
    BitSpec {
        bit: 6,
        label: "无法进纸或无纸",
        action: "请检查标签卷是否装好或已用完",
        recoverable_busy: false,
        category: "no_media",
    },
    BitSpec {
        bit: 7,
        label: "系统错误",
        action: "请重启设备",
        recoverable_busy: false,
        category: "hardware_fault",
    },
];

pub(super) fn error_category(field: &str, mask: u8, known: bool) -> &'static str {
    if !known {
        return "unknown_state";
    }
    let specs = if field == "error_1" {
        ERROR_1_SPECS
    } else {
        ERROR_2_SPECS
    };
    specs
        .iter()
        .find(|s| (1_u8 << s.bit) == mask)
        .map_or("unknown_state", |s| s.category)
}

/// Parses a 32-byte Brother QL (`ql-g`) status frame.
pub fn parse_status(frame: &[u8; 32]) -> Result<QlStatus> {
    ensure!(
        frame[..4] == [0x80, 0x20, 0x42, QL_SERIES_CODE] && frame[5] == 0x30,
        "设备状态数据无效"
    );
    ensure!(frame[23] == 0x00, "不支持该设备状态格式");
    Ok(QlStatus {
        series_code: frame[3],
        model_code: frame[4],
        country_reserved: frame[5],
        reserved_byte6: frame[6],
        reserved_byte7: frame[7],
        error_1: frame[8],
        error_2: frame[9],
        media_width_code: frame[10],
        media_type: frame[11],
        media_sensor: frame[14],
        mode_flags: frame[15],
        media_length_code: frame[17],
        status_type: frame[18],
        phase_type: frame[19],
        phase_number: u16::from_be_bytes([frame[20], frame[21]]),
        notification_number: frame[22],
        raw_status_hex: frame.iter().map(|byte| format!("{byte:02X}")).collect(),
    })
}

/// Parses a byte slice expected to hold exactly one 32-byte QL status frame.
pub fn parse_status_slice(bytes: &[u8]) -> Result<QlStatus> {
    let frame: &[u8; 32] = bytes.try_into().ok().context("设备状态响应不完整")?;
    parse_status(frame)
}

/// Extracts all active error bits from `error_1` and `error_2`, respecting per-model bit masks.
pub fn decode_errors(status: &QlStatus) -> Vec<QlStatusError> {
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
                out.push(QlStatusError {
                    field,
                    mask,
                    known: true,
                    label: spec.label.to_owned(),
                    action: spec.action.to_owned(),
                    recoverable_busy: spec.recoverable_busy,
                });
            } else {
                eprintln!("brother_ql unknown {field} bit mask: 0x{mask:02X}");
                out.push(QlStatusError {
                    field,
                    mask,
                    known: false,
                    label: "设备状态异常".to_owned(),
                    action: "请检查设备面板".to_owned(),
                    recoverable_busy: false,
                });
            }
        }
    }
    out
}

/// Decodes the currently loaded DK roll or die-cut label from a status block.
pub fn decode_loaded_media(status: &QlStatus) -> QlLoadedMedia {
    let model = models::find_by_code(status.series_code, status.model_code);
    if status.media_type == 0x00 {
        return QlLoadedMedia {
            raw_media_type: status.media_type,
            kind: QlLoadedMediaKind::NoMedia,
            width_code: status.media_width_code,
            length_code: status.media_length_code,
            matched_code: None,
            matched_name: None,
            width_mm: None,
            length_mm: None,
            display_name: "未装标签卷".to_owned(),
        };
    }
    let Some(kind) = QlMediaKind::from_status_code(status.media_type) else {
        return QlLoadedMedia {
            raw_media_type: status.media_type,
            kind: QlLoadedMediaKind::Unknown(status.media_type),
            width_code: status.media_width_code,
            length_code: status.media_length_code,
            matched_code: None,
            matched_name: None,
            width_mm: None,
            length_mm: None,
            display_name: "未识别标签卷".to_owned(),
        };
    };
    let loaded_kind = match kind {
        QlMediaKind::Continuous => QlLoadedMediaKind::Continuous,
        QlMediaKind::DieCut => QlLoadedMediaKind::DieCut,
    };
    if let Some(matched) = model.and_then(|m| {
        media::find_by_status(
            m,
            status.media_type,
            status.media_width_code,
            status.media_length_code,
        )
    }) {
        return QlLoadedMedia {
            raw_media_type: status.media_type,
            kind: loaded_kind,
            width_code: status.media_width_code,
            length_code: status.media_length_code,
            matched_code: Some(matched.code.to_owned()),
            matched_name: Some(matched.name.to_owned()),
            width_mm: Some(matched.width_mm),
            length_mm: matched.length_mm,
            display_name: super::media_display_name(matched),
        };
    }
    let display_name = match kind {
        QlMediaKind::Continuous => format!("未支持连续卷 {} mm", status.media_width_code),
        QlMediaKind::DieCut => format!(
            "未支持模切标签 {}×{} mm",
            status.media_width_code, status.media_length_code
        ),
    };
    QlLoadedMedia {
        raw_media_type: status.media_type,
        kind: loaded_kind,
        width_code: status.media_width_code,
        length_code: status.media_length_code,
        matched_code: None,
        matched_name: None,
        width_mm: None,
        length_mm: None,
        display_name,
    }
}
