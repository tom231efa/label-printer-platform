//! Data types and enum decoders for Brother next-generation QL2 (`ql2-bson`) 32-byte status
//! frames (`Ql2Status`, `Ql2StatusType`, `Ql2Phase`, `Ql2Notification`, `Ql2ExtendedError`,
//! `Ql2LoadedMedia`, `Ql2StatusError`, `Ql2StatusSummary`).
use crate::protocol::device_state::DeviceState;
use serde::{Deserialize, Serialize};

/// Minimum byte 16 threshold encoding a valid remaining-roll percentage (`(255 - b) * 0.5`).
pub const REMAINING_LEVEL_MIN_VALID: u8 = 0x37;

/// Parsed fields of a Brother QL2 32-byte status frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ql2Status {
    pub series_code: u8,
    pub model_code: u8,
    pub country_reserved: u8,
    /// Byte 6: reserved / power state byte.
    pub reserved_byte6: u8,
    /// Byte 7: extended error code (`0x00` when none; `0x14..=0x28` for documented extended faults).
    pub extended_error: u8,
    /// Byte 8: primary error bitmask.
    pub error_1: u8,
    /// Byte 9: secondary error bitmask.
    pub error_2: u8,
    /// Byte 10: loaded media width in mm (`104` for `103.6 mm`, `102` for `101.6 mm`, `0` if none).
    pub media_width_code: u8,
    /// Byte 11: loaded media type (`0x00` none, `0x0A`/`0x4A` continuous, `0x0B`/`0x4B` die-cut).
    pub media_type: u8,
    /// Byte 14: media sensor byte.
    pub media_sensor: u8,
    /// Byte 15: mode flags (bit 0 `0x01` indicates Mode 9 compression support/availability).
    pub mode_flags: u8,
    /// Byte 16: raw remaining-roll indicator (`< 0x37` = unavailable; `>= 0x37` = `(255 - b) * 0.5%`).
    pub remaining_level_raw: u8,
    /// Byte 17: loaded media length in mm (`0` for continuous roll or no media).
    pub media_length_code: u8,
    /// Byte 18: status type (`0x00` reply, `0x01` completed, `0x02` error, `0x04` off, `0x05` notify,
    /// `0x06` phase change).
    pub status_type: u8,
    /// Byte 19: phase type (`0x00` waiting, `0x01` printing).
    pub phase_type: u8,
    /// Bytes 20..=21 (big-endian): phase number (`0x0000` idle/printing, `0x0014` printing).
    pub phase_number: u16,
    /// Byte 22: notification number (`0x00` none, `0x01..=0x0C` printer notifications).
    pub notification_number: u8,
    /// Byte 25: roll color mode indicator (`0x01` monochrome black, `0x81` black/red two-color).
    pub color_mode_code: u8,
    pub raw_status_hex: String,
}

impl Ql2Status {
    /// Whether status byte 15 reports Mode 9 compression enabled (`bit 0 == 1`).
    pub const fn supports_mode9(&self) -> bool {
        self.mode_flags & 0x01 != 0
    }

    /// Decoded remaining roll level percentage (`0.0..=100.0`, step `0.5%`), or `None` when byte 16
    /// is below `0x37` (not reported / unsupported).
    pub fn remaining_percent(&self) -> Option<f64> {
        if self.remaining_level_raw < REMAINING_LEVEL_MIN_VALID {
            None
        } else {
            Some(f64::from(u8::MAX - self.remaining_level_raw) * 0.5)
        }
    }

    /// Whether status byte 25 reports a black/red two-color roll (`0x81`).
    pub const fn is_two_color_roll(&self) -> bool {
        self.color_mode_code == 0x81
    }
}

/// Decoded status type (byte 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2StatusType {
    ReplyToRequest,
    PrintingCompleted,
    ErrorOccurred,
    OffLine,
    TurnedOff,
    Notification,
    PhaseChange,
    Unknown(u8),
}

impl Ql2StatusType {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0x00 => Self::ReplyToRequest,
            0x01 => Self::PrintingCompleted,
            0x02 => Self::ErrorOccurred,
            0x03 => Self::OffLine,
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
            Self::OffLine => "设备离线",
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
pub enum Ql2Phase {
    WaitingToReceive,
    Printing,
    Unknown(u8, u16),
}

impl Ql2Phase {
    pub const fn from_bytes(phase_type: u8, phase_number: u16) -> Self {
        match (phase_type, phase_number) {
            (0x00, 0x0000) => Self::WaitingToReceive,
            (0x01, 0x0000) | (0x01, 0x0014) => Self::Printing,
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

/// Decoded notification number (byte 22), matching official application notification handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2Notification {
    None,
    CoverOpened,
    CoverClosed,
    CoolingStarted,
    CoolingFinished,
    WaitingForPeeling,
    PeelingFinished,
    PrinterPaused,
    WaitingForCutting,
    CuttingFinished,
    Unknown(u8),
}

impl Ql2Notification {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0x00 => Self::None,
            0x01 => Self::CoverOpened,
            0x02 => Self::CoverClosed,
            0x03 => Self::CoolingStarted,
            0x04 => Self::CoolingFinished,
            0x05 => Self::WaitingForPeeling,
            0x06 => Self::PeelingFinished,
            0x07 => Self::PrinterPaused,
            0x0B => Self::WaitingForCutting,
            0x0C => Self::CuttingFinished,
            other => Self::Unknown(other),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "无通知",
            Self::CoverOpened => "舱盖未关",
            Self::CoverClosed => "舱盖已关好",
            Self::CoolingStarted => "冷却中",
            Self::CoolingFinished => "冷却完成",
            Self::WaitingForPeeling => "等待剥离标签",
            Self::PeelingFinished => "剥离已完成",
            Self::PrinterPaused => "打印已暂停",
            Self::WaitingForCutting => "等待裁切标签",
            Self::CuttingFinished => "裁切已完成",
            Self::Unknown(_) => "未知通知",
        }
    }
}

/// Decoded extended error code (byte 7), matching official application extended error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2ExtendedError {
    None,
    TubeRibbonNotLoaded,
    UnsupportedResolutionOrAdapter,
    AcAdapterUnplugged,
    BatteryChargeFailed,
    TubeNotInsertedCorrectly,
    UnsupportedMedia,
    TubeCutterFault,
    MediaNoTwoColor,
    MediaNoMonochrome,
    TransportMotorSlowOrJam,
    IncompatibleCharger,
    IncompatibleOption,
    Unknown(u8),
}

impl Ql2ExtendedError {
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0x00 => Self::None,
            0x14 => Self::TubeRibbonNotLoaded,
            0x1D => Self::UnsupportedResolutionOrAdapter,
            0x1E => Self::AcAdapterUnplugged,
            0x1F => Self::BatteryChargeFailed,
            0x20 => Self::TubeNotInsertedCorrectly,
            0x21 => Self::UnsupportedMedia,
            0x22 => Self::TubeCutterFault,
            0x23 => Self::MediaNoTwoColor,
            0x24 => Self::MediaNoMonochrome,
            0x26 => Self::TransportMotorSlowOrJam,
            0x27 => Self::IncompatibleCharger,
            0x28 => Self::IncompatibleOption,
            other => Self::Unknown(other),
        }
    }

    pub const fn label_and_action(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::None => None,
            Self::TubeRibbonNotLoaded => Some(("未装标签卷", "请装入标签卷并关好舱盖")),
            Self::UnsupportedResolutionOrAdapter => {
                Some(("不支持当前分辨率", "请更换耗材或检查电源"))
            }
            Self::AcAdapterUnplugged => Some(("电源适配器断开", "请重新接好电源适配器")),
            Self::BatteryChargeFailed => Some(("电池无法充电", "请检查电池或电源连接")),
            Self::TubeNotInsertedCorrectly => Some(("耗材安装异常", "请重新装入耗材")),
            Self::UnsupportedMedia => Some(("不支持该标签卷", "请更换支持的标签卷")),
            Self::TubeCutterFault => Some(("切刀故障", "请检查切刀并清除卡纸")),
            Self::MediaNoTwoColor => Some(("耗材不支持黑红", "请装入黑红标签卷")),
            Self::MediaNoMonochrome => Some(("耗材不支持黑白", "请更换黑白标签卷")),
            Self::TransportMotorSlowOrJam => Some(("进纸异常或卡纸", "请检查纸道并重新装卷")),
            Self::IncompatibleCharger => Some(("电源适配器不兼容", "请使用原装电源适配器")),
            Self::IncompatibleOption => Some(("外接选件不兼容", "请检查设备外接选件")),
            Self::Unknown(_) => Some(("设备状态异常", "请检查设备面板")),
        }
    }
    pub const fn category(self) -> &'static str {
        match self {
            Self::None | Self::Unknown(_) => "unknown_state",
            Self::TubeRibbonNotLoaded | Self::TubeNotInsertedCorrectly => "no_media",
            Self::UnsupportedResolutionOrAdapter => "high_res_error",
            Self::AcAdapterUnplugged => "power_supply_error",
            Self::BatteryChargeFailed => "low_battery",
            Self::UnsupportedMedia | Self::MediaNoTwoColor | Self::MediaNoMonochrome => {
                "media_mismatch"
            }
            Self::TubeCutterFault => "cutter_fault",
            Self::TransportMotorSlowOrJam => "paper_jam",
            Self::IncompatibleCharger => "high_voltage",
            Self::IncompatibleOption => "hardware_fault",
        }
    }
}

/// Decoded media kind reported by status byte 11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ql2LoadedMediaKind {
    NoMedia,
    Continuous,
    DieCut,
    Unknown(u8),
}

/// Summary of the roll currently reported by a 32-byte status frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ql2LoadedMedia {
    pub raw_media_type: u8,
    pub kind: Ql2LoadedMediaKind,
    pub width_code: u8,
    pub length_code: u8,
    pub two_color_roll: bool,
    pub matched_code: Option<String>,
    pub matched_name: Option<String>,
    pub width_mm: Option<f64>,
    pub length_mm: Option<f64>,
    pub display_name: String,
}

/// Structured error entry extracted from `error_1` (byte 8), `error_2` (byte 9), or
/// `extended_error` (byte 7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ql2StatusError {
    pub field: &'static str,
    pub code: u8,
    pub known: bool,
    pub label: String,
    pub action: String,
    pub recoverable_busy: bool,
}

/// Complete decoded summary of a 32-byte QL2 status frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ql2StatusSummary {
    pub model_name: Option<&'static str>,
    pub status_type: Ql2StatusType,
    pub phase: Ql2Phase,
    pub notification: Ql2Notification,
    pub extended_error: Ql2ExtendedError,
    pub supports_mode9: bool,
    pub remaining_percent: Option<f64>,
    pub loaded_media: Ql2LoadedMedia,
    pub can_print: bool,
    pub device_state: DeviceState,
    pub errors: Vec<Ql2StatusError>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BitSpec {
    pub(super) bit: u8,
    pub(super) label: &'static str,
    pub(super) action: &'static str,
    pub(super) recoverable_busy: bool,
    pub(super) category: &'static str,
}

pub(super) const ERROR_1_SPECS: &[BitSpec] = &[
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
        bit: 3,
        label: "电量不足",
        action: "请连接电源或充电",
        recoverable_busy: false,
        category: "low_battery",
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
        bit: 6,
        label: "电源适配器不匹配",
        action: "请使用原装电源适配器",
        recoverable_busy: false,
        category: "high_voltage",
    },
    BitSpec {
        bit: 7,
        label: "硬件故障",
        action: "请重启设备",
        recoverable_busy: false,
        category: "hardware_fault",
    },
];

pub(super) const ERROR_2_SPECS: &[BitSpec] = &[
    BitSpec {
        bit: 0,
        label: "耗材或分辨率不符",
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
        bit: 5,
        label: "打印头过热",
        action: "请等待打印头冷却",
        recoverable_busy: false,
        category: "overheat",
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

pub(super) fn error_category(field: &str, code: u8, known: bool) -> &'static str {
    if !known {
        return "unknown_state";
    }
    if field == "extended_error" {
        return Ql2ExtendedError::from_byte(code).category();
    }
    let specs = if field == "error_1" {
        ERROR_1_SPECS
    } else {
        ERROR_2_SPECS
    };
    specs
        .iter()
        .find(|s| (1_u8 << s.bit) == code)
        .map_or("unknown_state", |s| s.category)
}
