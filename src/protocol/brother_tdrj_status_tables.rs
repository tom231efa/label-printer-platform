//! Status lookup tables, error bit rules, and battery decoders for Brother TD / RJ models.
use super::models::BatteryFormat;
use serde::{Deserialize, Serialize};

/// Decoded media type from status byte 11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// `0x00`: media type not yet registered by the host (`ESC i U w 01` not sent yet).
    Unspecified,
    /// `0x4A`: continuous RD paper/film roll or linerless roll.
    Continuous,
    /// `0x4B`: die-cut RD labels.
    DieCut,
    /// Any undocumented media type byte.
    Unknown(u8),
}

impl MediaKind {
    pub const fn from_byte(byte: u8) -> Self {
        match byte {
            0x00 => Self::Unspecified,
            0x4A => Self::Continuous,
            0x4B => Self::DieCut,
            other => Self::Unknown(other),
        }
    }
}

/// Battery charge band shared across the Brother TD / RJ battery encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryLevel {
    Full,
    Half,
    Low,
    NeedsCharge,
    Overcharged,
}

/// Decoded power / battery state from status byte 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatteryStatus {
    /// Pure AC-powered desktop model (`TD-4000`, `TD-4100N`, `TD-4xxxD`, byte 6 = `0x00`).
    AcOnly,
    /// AC adapter connected (legacy `0x04` where battery band is not reported separately).
    AcAdapter,
    /// AC adapter connected with no battery pack installed (`TD-23xxD` `0x37`, `RJ-42xx` `bits 2..0 = 7`).
    NoBattery { ac_connected: bool },
    /// Battery charge band and AC adapter status.
    Battery {
        level: BatteryLevel,
        ac_connected: bool,
    },
    /// Undocumented byte 6 value for this model's battery format.
    Unknown { raw: u8 },
}

impl BatteryStatus {
    pub const fn is_low_warning(self) -> bool {
        matches!(
            self,
            Self::Battery {
                level: BatteryLevel::Low | BatteryLevel::NeedsCharge,
                ..
            }
        )
    }
}

/// Structured description of one active error bit or extended error code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDescription {
    pub field: &'static str,
    pub code: u8,
    pub known: bool,
    pub recoverable_busy: bool,
    pub label: String,
    pub action: String,
}

pub(super) struct BitRule {
    pub bit: u8,
    pub label: &'static str,
    pub action: &'static str,
    pub recoverable_busy: bool,
    pub category: &'static str,
}

pub(super) const ERROR_1_RULES: &[BitRule] = &[
    BitRule {
        bit: 0,
        label: "未装耗材",
        action: "请装入标签卷并关好舱盖",
        recoverable_busy: false,
        category: "no_media",
    },
    BitRule {
        bit: 1,
        label: "耗材已用尽",
        action: "请更换新的标签卷",
        recoverable_busy: false,
        category: "media_end",
    },
    BitRule {
        bit: 2,
        label: "切刀故障",
        action: "请清理切刀并关好舱盖",
        recoverable_busy: false,
        category: "cutter_fault",
    },
    BitRule {
        bit: 3,
        label: "电池电量耗尽",
        action: "请充电或接通电源适配器",
        recoverable_busy: false,
        category: "low_battery",
    },
    BitRule {
        bit: 4,
        label: "设备忙碌",
        action: "设备正在处理任务，请稍候",
        recoverable_busy: true,
        category: "device_busy",
    },
    BitRule {
        bit: 5,
        label: "设备已关机",
        action: "请打开设备电源",
        recoverable_busy: false,
        category: "power_off",
    },
    BitRule {
        bit: 7,
        label: "风扇故障",
        action: "请检查设备风扇并重启",
        recoverable_busy: false,
        category: "hardware_fault",
    },
];

pub(super) const ERROR_2_RULES: &[BitRule] = &[
    BitRule {
        bit: 0,
        label: "耗材不匹配",
        action: "请更换与设置一致的标签卷",
        recoverable_busy: false,
        category: "media_mismatch",
    },
    BitRule {
        bit: 1,
        label: "接收缓冲已满",
        action: "请等待设备清空缓冲后重试",
        recoverable_busy: true,
        category: "device_busy",
    },
    BitRule {
        bit: 2,
        label: "通信错误",
        action: "请检查连接线缆或网络状态",
        recoverable_busy: false,
        category: "offline_unreachable",
    },
    BitRule {
        bit: 3,
        label: "图像生成错误",
        action: "请检查打印内容并重新发送",
        recoverable_busy: false,
        category: "settings_conflict",
    },
    BitRule {
        bit: 4,
        label: "舱盖未关",
        action: "请关好舱盖",
        recoverable_busy: false,
        category: "cover_open",
    },
    BitRule {
        bit: 5,
        label: "打印头过热",
        action: "请等待打印头冷却",
        recoverable_busy: false,
        category: "overheat",
    },
    BitRule {
        bit: 6,
        label: "进纸失败或无纸",
        action: "请检查标签卷安装并重新进纸",
        recoverable_busy: false,
        category: "no_media",
    },
    BitRule {
        bit: 7,
        label: "系统错误",
        action: "请重启设备并检查面板提示",
        recoverable_busy: false,
        category: "hardware_fault",
    },
];

pub(super) fn error_category(field: &str, code: u8, known: bool) -> &'static str {
    if !known {
        return "unknown_state";
    }
    let rules = if field == "error_1" {
        ERROR_1_RULES
    } else {
        ERROR_2_RULES
    };
    rules
        .iter()
        .find(|r| (1_u8 << r.bit) == code)
        .map_or("unknown_state", |r| r.category)
}

pub(super) fn lookup_bit_rule(rules: &'static [BitRule], bit: u8) -> Option<&'static BitRule> {
    rules.iter().find(|rule| rule.bit == bit)
}

/// Decodes status byte 6 according to `format`.
pub fn decode_battery(format: BatteryFormat, byte: u8) -> BatteryStatus {
    match format {
        BatteryFormat::None => {
            if byte == 0x00 {
                BatteryStatus::AcOnly
            } else {
                BatteryStatus::Unknown { raw: byte }
            }
        }
        BatteryFormat::Legacy0To4 => match byte {
            0x00 => BatteryStatus::Battery {
                level: BatteryLevel::Full,
                ac_connected: false,
            },
            0x01 => BatteryStatus::Battery {
                level: BatteryLevel::Half,
                ac_connected: false,
            },
            0x02 => BatteryStatus::Battery {
                level: BatteryLevel::Low,
                ac_connected: false,
            },
            0x03 => BatteryStatus::Battery {
                level: BatteryLevel::NeedsCharge,
                ac_connected: false,
            },
            0x04 => BatteryStatus::AcAdapter,
            other => BatteryStatus::Unknown { raw: other },
        },
        BatteryFormat::Td23xxByte6 => match byte {
            0x20 => BatteryStatus::Battery {
                level: BatteryLevel::Full,
                ac_connected: false,
            },
            0x22 => BatteryStatus::Battery {
                level: BatteryLevel::Half,
                ac_connected: false,
            },
            0x23 => BatteryStatus::Battery {
                level: BatteryLevel::Low,
                ac_connected: false,
            },
            0x24 => BatteryStatus::Battery {
                level: BatteryLevel::NeedsCharge,
                ac_connected: false,
            },
            0x30 => BatteryStatus::Battery {
                level: BatteryLevel::Full,
                ac_connected: true,
            },
            0x32 => BatteryStatus::Battery {
                level: BatteryLevel::Half,
                ac_connected: true,
            },
            0x33 => BatteryStatus::Battery {
                level: BatteryLevel::Low,
                ac_connected: true,
            },
            0x34 => BatteryStatus::Battery {
                level: BatteryLevel::NeedsCharge,
                ac_connected: true,
            },
            0x37 => BatteryStatus::NoBattery { ac_connected: true },
            other => BatteryStatus::Unknown { raw: other },
        },
        BatteryFormat::RjModern | BatteryFormat::RjModernWithNoBattery => {
            if (byte >> 5) != 0b001 || (byte & 0x08) != 0 {
                return BatteryStatus::Unknown { raw: byte };
            }
            let ac_connected = (byte & 0x10) != 0;
            match byte & 0x07 {
                0 => BatteryStatus::Battery {
                    level: BatteryLevel::Full,
                    ac_connected,
                },
                1 => BatteryStatus::Battery {
                    level: BatteryLevel::Overcharged,
                    ac_connected,
                },
                2 => BatteryStatus::Battery {
                    level: BatteryLevel::Half,
                    ac_connected,
                },
                3 => BatteryStatus::Battery {
                    level: BatteryLevel::Low,
                    ac_connected,
                },
                4 => BatteryStatus::Battery {
                    level: BatteryLevel::NeedsCharge,
                    ac_connected,
                },
                7 if matches!(format, BatteryFormat::RjModernWithNoBattery) => {
                    BatteryStatus::NoBattery { ac_connected }
                }
                _ => BatteryStatus::Unknown { raw: byte },
            }
        }
    }
}
