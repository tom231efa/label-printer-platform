//! Pure FBPL status decoders (`<ESC>!?`, `<ESC>!S`, `~!T`, and SNMP OID `2435.2.6.3.3311.3`).
//!
//! Reference:
//! - Brother FBPL Command Reference (Version 14), Sections 7.1 (`<ESC>!?`, p. 93),
//!   7.8 (`<ESC>!S`, pp. 100-101), and 7.17 (`~!T`, p. 110).
//! - Brother List of MPS Related Information (Version 1, 2022-09-30).

use super::models::{FbplModelSpec, identify_model};
use crate::protocol::{
    device_state::{DeviceState, StatusIssue, StatusSeverity},
    snmp,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// 1-byte immediate status query (`<ESC>!?`; FBPL v14 p. 93). Allowed at any time.
pub const CMD_STATUS_IMMEDIATE: [u8; 3] = [0x1b, 0x21, 0x3f];
/// 8-byte extended immediate status query (`<ESC>!S`; FBPL v14 p. 100). Allowed at any time.
pub const CMD_STATUS_EXTENDED: [u8; 3] = [0x1b, 0x21, 0x53];
/// Model name inquiry (`~!T\r\n`; FBPL v14 p. 110). Responds only when printer is ready (p. 2).
pub const CMD_MODEL_INQUIRY: &[u8] = b"~!T\r\n";
/// Cancel PAUSE status (`<ESC>!O`; FBPL v14 p. 96).
pub const CMD_CANCEL_PAUSE: [u8; 3] = [0x1b, 0x21, 0x4f];
/// Pause printer (`<ESC>!P`; FBPL v14 p. 97).
pub const CMD_PAUSE: [u8; 3] = [0x1b, 0x21, 0x50];
/// Restart printer (`<ESC>!R`; FBPL v14 p. 99).
pub const CMD_RESTART: [u8; 3] = [0x1b, 0x21, 0x52];
/// Cancel all printing files (`<ESC>!.`; FBPL v14 p. 103).
pub const CMD_CANCEL_ALL: [u8; 3] = [0x1b, 0x21, 0x2e];

/// SNMP OID for FBPL status code (same value as `<ESC>!?`; List of MPS Related Information v1).
pub const SNMP_STATUS_OBJECT: [u32; 12] = [1, 3, 6, 1, 4, 1, 2435, 2, 6, 3, 3311, 3];
/// SNMP OID for FBPL resettable print mileage in metres (List of MPS Related Information v1).
pub const SNMP_MILEAGE_OBJECT: [u32; 12] = [1, 3, 6, 1, 4, 1, 2435, 2, 6, 3, 3311, 1];
/// Standard Host Resources MIB `hrDeviceDescr.1` model name OID.
pub const SNMP_MODEL_OBJECT: [u32; 12] = [1, 3, 6, 1, 2, 1, 25, 3, 2, 1, 3, 1];

/// High-level consumable condition for paper or ribbon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplConsumableLevel {
    Ok,
    Low,
    Empty,
    Jam,
}

/// Summary of paper and ribbon state extracted from an FBPL status frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FbplConsumableState {
    pub paper: FbplConsumableLevel,
    pub ribbon: FbplConsumableLevel,
}

/// Decoded 1-byte immediate status from `<ESC>!?` or SNMP `1.3.6.1.4.1.2435.2.6.3.3311.3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FbplImmediateStatus {
    pub raw: u8,
    pub head_open: bool,
    pub paper_jam: bool,
    pub out_of_paper: bool,
    pub out_of_ribbon: bool,
    pub paused: bool,
    pub printing: bool,
    pub other_error: bool,
    /// Bits not defined in FBPL Command Reference v14 p. 93 (bit 6 = `0x40`).
    pub unknown_bits: u8,
}

impl FbplImmediateStatus {
    /// Decodes a single `<ESC>!?` status byte (FBPL Command Reference v14, p. 93).
    pub const fn decode(byte: u8) -> Self {
        Self {
            raw: byte,
            head_open: byte & 0x01 != 0,
            paper_jam: byte & 0x02 != 0,
            out_of_paper: byte & 0x04 != 0,
            out_of_ribbon: byte & 0x08 != 0,
            paused: byte & 0x10 != 0,
            printing: byte & 0x20 != 0,
            other_error: byte & 0x80 != 0,
            unknown_bits: byte & 0x40,
        }
    }

    pub const fn is_normal(self) -> bool {
        self.raw == 0
    }

    pub const fn can_print(self) -> bool {
        self.is_normal()
    }

    pub const fn has_error(self) -> bool {
        self.head_open
            || self.paper_jam
            || self.out_of_paper
            || self.out_of_ribbon
            || self.other_error
            || self.unknown_bits != 0
    }

    pub const fn is_active(self) -> bool {
        self.printing
    }

    pub const fn consumables(self) -> FbplConsumableState {
        let paper = if self.paper_jam {
            FbplConsumableLevel::Jam
        } else if self.out_of_paper {
            FbplConsumableLevel::Empty
        } else {
            FbplConsumableLevel::Ok
        };
        let ribbon = if self.out_of_ribbon {
            FbplConsumableLevel::Empty
        } else {
            FbplConsumableLevel::Ok
        };
        FbplConsumableState { paper, ribbon }
    }

    /// Maps the 1-byte immediate status into the platform's unified `DeviceState`.
    pub fn evaluate(self) -> DeviceState {
        let mut fatal = Vec::new();
        let mut busy = Vec::new();
        let fatal_rules = [
            (
                self.head_open,
                "fbpl_1b:0x01",
                "打印头舱盖未关",
                StatusSeverity::Error,
                "请关好打印头舱盖",
                "cover_open",
            ),
            (
                self.paper_jam,
                "fbpl_1b:0x02",
                "卡纸",
                StatusSeverity::Error,
                "请清除卡住的标签纸",
                "paper_jam",
            ),
            (
                self.out_of_paper,
                "fbpl_1b:0x04",
                "缺纸",
                StatusSeverity::Error,
                "请装入标签纸",
                "no_media",
            ),
            (
                self.out_of_ribbon,
                "fbpl_1b:0x08",
                "缺碳带",
                StatusSeverity::Error,
                "请装入碳带",
                "no_media",
            ),
            (
                self.other_error,
                "fbpl_1b:0x80",
                "其他故障",
                StatusSeverity::Error,
                "请检查设备状态",
                "hardware_fault",
            ),
            (
                self.paused,
                "fbpl_1b:0x10",
                "已暂停",
                StatusSeverity::Warn,
                "请解除暂停后重试",
                "device_wait_action",
            ),
        ];
        for (active, code, label, sev, action, category) in fatal_rules {
            if active {
                fatal.push(issue(code, label, sev, action, category));
            }
        }
        if self.unknown_bits != 0 {
            eprintln!(
                "brother_fbpl unknown immediate status bits: 0x{:02X}",
                self.unknown_bits
            );
            fatal.push(issue(
                format!("fbpl_1b:0x{:02X}", self.unknown_bits),
                "未知状态",
                StatusSeverity::Error,
                "请检查设备面板",
                "unknown_state",
            ));
        }
        if self.printing {
            busy.push(issue(
                "fbpl_1b:0x20",
                "打印中",
                StatusSeverity::Info,
                "正在打印，请稍候",
                "device_busy",
            ));
        }
        finalize_state(fatal, busy, Vec::new())
    }
}

/// Decoded Status Byte #1 (message) of `<ESC>!S` (FBPL Command Reference v14, p. 100).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplMessageState {
    Normal,
    Pause,
    BackingLabel,
    Cutting,
    PrinterError,
    FormFeed,
    WaitingPrintKey,
    WaitingTakeLabel,
    PrintingBatch,
    Imaging,
    Unknown(u8),
}

impl FbplMessageState {
    pub const fn decode(byte: u8) -> Self {
        match byte {
            0x40 => Self::Normal,
            0x60 => Self::Pause,
            0x42 => Self::BackingLabel,
            0x43 => Self::Cutting,
            0x45 => Self::PrinterError,
            0x46 => Self::FormFeed,
            0x4B => Self::WaitingPrintKey,
            0x4C => Self::WaitingTakeLabel,
            0x50 => Self::PrintingBatch,
            0x57 => Self::Imaging,
            other => Self::Unknown(other),
        }
    }

    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::BackingLabel
                | Self::Cutting
                | Self::FormFeed
                | Self::WaitingTakeLabel
                | Self::PrintingBatch
                | Self::Imaging
        )
    }
}

/// Decoded 8-byte extended status response from `<ESC>!S` (FBPL Command Reference v14, pp. 100-101).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FbplExtendedStatus {
    pub raw_bytes: [u8; 4],
    pub message: FbplMessageState,
    pub paper_low: bool,
    pub ribbon_low: bool,
    pub reserved_warning: bool,
    pub rs232_buffer_full: bool,
    pub unhealthy_dots: bool,
    pub unknown_warning_bits: u8,
    pub head_overheat: bool,
    pub motor_overheat: bool,
    pub head_error: bool,
    pub cutter_jam: bool,
    pub insufficient_memory: bool,
    pub unknown_error1_bits: u8,
    pub paper_empty: bool,
    pub paper_jam: bool,
    pub ribbon_empty: bool,
    pub ribbon_jam: bool,
    pub head_open: bool,
    pub unknown_error2_bits: u8,
}

impl FbplExtendedStatus {
    /// Decodes a raw 8-byte `<STX>[b1][b2][b3][b4]<ETX><CR><LF>` `<ESC>!S` frame.
    pub fn decode(frame: &[u8]) -> Result<Self> {
        ensure!(
            frame.len() == 8
                && frame[0] == 0x02
                && frame[5] == 0x03
                && frame[6] == 0x0D
                && frame[7] == 0x0A,
            "设备状态数据无效"
        );
        let [b1, b2, b3, b4] = [frame[1], frame[2], frame[3], frame[4]];
        // Bytes 2..4 use bit 6 (`0x40`) as base and bits 0..5 as combinable flags (FBPL v14 p. 101).
        let warn_bad_base = if b2 & 0xC0 == 0x40 { 0 } else { b2 & 0xC0 };
        let err1_bad_base = if b3 & 0xC0 == 0x40 { 0 } else { b3 & 0xC0 };
        let err2_bad_base = if b4 & 0xC0 == 0x40 { 0 } else { b4 & 0xC0 };
        let (w, e1, e2) = (b2 & 0x3F, b3 & 0x3F, b4 & 0x3F);

        Ok(Self {
            raw_bytes: [b1, b2, b3, b4],
            message: FbplMessageState::decode(b1),
            paper_low: w & 0x01 != 0,
            ribbon_low: w & 0x02 != 0,
            reserved_warning: w & 0x04 != 0,
            rs232_buffer_full: w & 0x08 != 0,
            unhealthy_dots: w & 0x20 != 0,
            unknown_warning_bits: (w & 0x10) | warn_bad_base,
            head_overheat: e1 & 0x01 != 0,
            motor_overheat: e1 & 0x02 != 0,
            head_error: e1 & 0x04 != 0,
            cutter_jam: e1 & 0x08 != 0,
            insufficient_memory: e1 & 0x10 != 0,
            unknown_error1_bits: (e1 & 0x20) | err1_bad_base,
            paper_empty: e2 & 0x01 != 0,
            paper_jam: e2 & 0x02 != 0,
            ribbon_empty: e2 & 0x04 != 0,
            ribbon_jam: e2 & 0x08 != 0,
            head_open: e2 & 0x20 != 0,
            unknown_error2_bits: (e2 & 0x10) | err2_bad_base,
        })
    }

    pub const fn has_error(self) -> bool {
        self.head_overheat
            || self.motor_overheat
            || self.head_error
            || self.cutter_jam
            || self.insufficient_memory
            || self.unknown_error1_bits != 0
            || self.paper_empty
            || self.paper_jam
            || self.ribbon_empty
            || self.ribbon_jam
            || self.head_open
            || self.unknown_error2_bits != 0
            || matches!(
                self.message,
                FbplMessageState::PrinterError | FbplMessageState::Unknown(_)
            )
    }

    /// True when the printer is idle and ready to accept a new print job.
    /// Non-blocking warnings (paper low, ribbon low, unhealthy dots) still allow printing.
    pub const fn can_print(self) -> bool {
        matches!(self.message, FbplMessageState::Normal)
            && !self.has_error()
            && !self.rs232_buffer_full
            && self.unknown_warning_bits == 0
    }

    pub const fn is_active(self) -> bool {
        self.message.is_active()
    }

    pub const fn consumables(self) -> FbplConsumableState {
        let paper = if self.paper_jam {
            FbplConsumableLevel::Jam
        } else if self.paper_empty {
            FbplConsumableLevel::Empty
        } else if self.paper_low {
            FbplConsumableLevel::Low
        } else {
            FbplConsumableLevel::Ok
        };
        let ribbon = if self.ribbon_jam {
            FbplConsumableLevel::Jam
        } else if self.ribbon_empty {
            FbplConsumableLevel::Empty
        } else if self.ribbon_low {
            FbplConsumableLevel::Low
        } else {
            FbplConsumableLevel::Ok
        };
        FbplConsumableState { paper, ribbon }
    }

    /// Evaluates the 8-byte extended status into the platform's unified `DeviceState`.
    pub fn evaluate(self) -> DeviceState {
        let mut fatal = Vec::new();
        let mut busy = Vec::new();
        let mut warn = Vec::new();

        let error_rules = [
            (
                self.head_open,
                "fbpl_e2:0x60",
                "打印头舱盖未关",
                "请关好打印头舱盖",
                "cover_open",
            ),
            (
                self.paper_empty,
                "fbpl_e2:0x41",
                "缺纸",
                "请装入标签纸",
                "no_media",
            ),
            (
                self.paper_jam,
                "fbpl_e2:0x42",
                "卡纸",
                "请清除卡住的标签纸",
                "paper_jam",
            ),
            (
                self.ribbon_empty,
                "fbpl_e2:0x44",
                "缺碳带",
                "请装入碳带",
                "no_media",
            ),
            (
                self.ribbon_jam,
                "fbpl_e2:0x48",
                "碳带卡住",
                "请检查并重装碳带",
                "paper_jam",
            ),
            (
                self.head_overheat,
                "fbpl_e1:0x41",
                "打印头过热",
                "请等待打印头冷却",
                "overheat",
            ),
            (
                self.motor_overheat,
                "fbpl_e1:0x42",
                "电机过热",
                "请等待设备冷却",
                "overheat",
            ),
            (
                self.head_error,
                "fbpl_e1:0x44",
                "打印头故障",
                "请检查打印头连接",
                "hardware_fault",
            ),
            (
                self.cutter_jam,
                "fbpl_e1:0x48",
                "切刀故障",
                "请检查切刀并清除卡纸",
                "cutter_fault",
            ),
            (
                self.insufficient_memory,
                "fbpl_e1:0x50",
                "内存不足",
                "请减少内容或重启设备",
                "settings_conflict",
            ),
        ];
        for (active, code, label, action, category) in error_rules {
            if active {
                fatal.push(issue(code, label, StatusSeverity::Error, action, category));
            }
        }
        for (unknown, prefix, raw_byte) in [
            (self.unknown_error2_bits, "fbpl_e2", self.raw_bytes[3]),
            (self.unknown_error1_bits, "fbpl_e1", self.raw_bytes[2]),
            (self.unknown_warning_bits, "fbpl_warn", self.raw_bytes[1]),
        ] {
            if unknown != 0 {
                eprintln!("brother_fbpl unknown {prefix} bits: 0x{raw_byte:02X}");
                fatal.push(issue(
                    format!("{prefix}:0x{raw_byte:02X}"),
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备面板",
                    "unknown_state",
                ));
            }
        }

        match self.message {
            FbplMessageState::Normal => {}
            FbplMessageState::Pause => fatal.push(issue(
                "fbpl_msg:0x60",
                "已暂停",
                StatusSeverity::Warn,
                "请解除暂停后重试",
                "device_wait_action",
            )),
            FbplMessageState::WaitingPrintKey => fatal.push(issue(
                "fbpl_msg:0x4B",
                "等待按键",
                StatusSeverity::Warn,
                "请按设备打印键继续",
                "device_wait_action",
            )),
            FbplMessageState::PrinterError if fatal.is_empty() => fatal.push(issue(
                "fbpl_msg:0x45",
                "设备报错",
                StatusSeverity::Error,
                "请检查设备状态",
                "hardware_fault",
            )),
            FbplMessageState::PrinterError => {}
            FbplMessageState::Unknown(code) => {
                eprintln!("brother_fbpl unknown message state: 0x{code:02X}");
                fatal.push(issue(
                    format!("fbpl_msg:0x{code:02X}"),
                    "未知状态",
                    StatusSeverity::Error,
                    "请检查设备面板",
                    "unknown_state",
                ));
            }
            FbplMessageState::BackingLabel => busy.push(issue(
                "fbpl_msg:0x42",
                "回纸中",
                StatusSeverity::Info,
                "设备正在回纸，请稍候",
                "device_busy",
            )),
            FbplMessageState::Cutting => busy.push(issue(
                "fbpl_msg:0x43",
                "裁切中",
                StatusSeverity::Info,
                "设备正在裁切，请稍候",
                "device_busy",
            )),
            FbplMessageState::FormFeed => busy.push(issue(
                "fbpl_msg:0x46",
                "进纸中",
                StatusSeverity::Info,
                "设备正在进纸，请稍候",
                "device_busy",
            )),
            FbplMessageState::WaitingTakeLabel => busy.push(issue(
                "fbpl_msg:0x4C",
                "等待取走标签",
                StatusSeverity::Info,
                "请取走已剥离标签",
                "device_wait_action",
            )),
            FbplMessageState::PrintingBatch => busy.push(issue(
                "fbpl_msg:0x50",
                "打印中",
                StatusSeverity::Info,
                "正在打印，请稍候",
                "device_busy",
            )),
            FbplMessageState::Imaging => busy.push(issue(
                "fbpl_msg:0x57",
                "成像中",
                StatusSeverity::Info,
                "设备正在处理图像",
                "device_busy",
            )),
        }

        if self.rs232_buffer_full {
            busy.push(issue(
                "fbpl_warn:0x48",
                "接收缓冲已满",
                StatusSeverity::Info,
                "设备缓冲已满，请稍候",
                "device_busy",
            ));
        }
        let warn_rules = [
            (
                self.paper_low,
                "fbpl_warn:0x41",
                "标签纸将尽",
                "请准备更换标签纸",
                "media_low",
            ),
            (
                self.ribbon_low,
                "fbpl_warn:0x42",
                "碳带将尽",
                "请准备更换碳带",
                "media_low",
            ),
            (
                self.unhealthy_dots,
                "fbpl_warn:0x60",
                "打印头存在坏点",
                "请清洁或检修打印头",
                "device_advisory",
            ),
            (
                self.reserved_warning,
                "fbpl_warn:0x44",
                "设备告警",
                "请检查设备状态",
                "device_advisory",
            ),
        ];
        for (active, code, label, action, category) in warn_rules {
            if active {
                warn.push(issue(code, label, StatusSeverity::Warn, action, category));
            }
        }

        finalize_state(fatal, busy, warn)
    }

    /// Checks whether a mid-print poll observed a blocking error or pause.
    pub fn check_mid_print(self) -> Result<()> {
        let faults = [
            (self.head_open, "打印头舱盖未关"),
            (self.paper_empty, "缺纸"),
            (self.paper_jam, "卡纸"),
            (self.ribbon_empty, "缺碳带"),
            (self.ribbon_jam, "碳带卡住"),
            (self.head_overheat, "打印头过热"),
            (self.motor_overheat, "电机过热"),
            (self.head_error, "打印头故障"),
            (self.cutter_jam, "切刀故障"),
            (self.insufficient_memory, "内存不足"),
        ];
        for (active, msg) in faults {
            if active {
                bail!("{msg}");
            }
        }
        if self.unknown_error1_bits != 0
            || self.unknown_error2_bits != 0
            || self.unknown_warning_bits != 0
        {
            bail!("未知状态");
        }
        match self.message {
            FbplMessageState::Pause => bail!("已暂停"),
            FbplMessageState::WaitingPrintKey => bail!("等待按键"),
            FbplMessageState::PrinterError => bail!("设备报错"),
            FbplMessageState::Unknown(_) => bail!("未知状态"),
            _ => Ok(()),
        }
    }
}

/// Source channel that produced an `FbplProbeStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplStatusSource {
    TcpExtended,
    TcpImmediate,
    Snmp,
    AgentUsb,
    AgentBt,
}

/// Unified read-only probe result answering readiness, faults, and paper/ribbon condition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FbplProbeStatus {
    pub source: FbplStatusSource,
    pub reported_model: Option<String>,
    pub matched_model: Option<String>,
    pub immediate: Option<FbplImmediateStatus>,
    pub extended: Option<FbplExtendedStatus>,
    pub mileage_meters: Option<u32>,
    pub consumables: FbplConsumableState,
    pub can_print: bool,
    pub device_state: DeviceState,
}

impl FbplProbeStatus {
    pub fn from_extended(status: FbplExtendedStatus, reported_model: Option<String>) -> Self {
        let matched_model = reported_model
            .as_deref()
            .and_then(identify_model)
            .map(|spec| spec.name.to_owned());
        Self {
            source: FbplStatusSource::TcpExtended,
            reported_model,
            matched_model,
            immediate: None,
            extended: Some(status),
            mileage_meters: None,
            consumables: status.consumables(),
            can_print: status.can_print(),
            device_state: status.evaluate(),
        }
    }

    pub fn from_immediate(
        source: FbplStatusSource,
        status: FbplImmediateStatus,
        reported_model: Option<String>,
        mileage_meters: Option<u32>,
    ) -> Self {
        let matched_model = reported_model
            .as_deref()
            .and_then(identify_model)
            .map(|spec| spec.name.to_owned());
        Self {
            source,
            reported_model,
            matched_model,
            immediate: Some(status),
            extended: None,
            mileage_meters,
            consumables: status.consumables(),
            can_print: status.can_print(),
            device_state: status.evaluate(),
        }
    }
}

/// Decodes a `~!T` ASCII model inquiry response and optionally matches it to the 23-model catalog.
pub fn parse_model_response(raw: &[u8]) -> Result<(String, Option<&'static FbplModelSpec>)> {
    let trimmed: Vec<u8> = raw
        .iter()
        .copied()
        .take_while(|&b| b != 0 && b != b'\r' && b != b'\n')
        .collect();
    let text = std::str::from_utf8(&trimmed)
        .context("设备型号响应无效")?
        .trim();
    ensure!(
        !text.is_empty() && text.len() <= 120 && !text.chars().any(char::is_control),
        "设备型号响应无效"
    );
    Ok((text.to_owned(), identify_model(text)))
}

/// Decodes an SNMP response value from `1.3.6.1.4.1.2435.2.6.3.3311.3` into `FbplImmediateStatus`.
pub fn decode_snmp_status_value(value: &snmp::Value) -> Result<FbplImmediateStatus> {
    let byte = match value {
        snmp::Value::Integer(n) => u8::try_from(*n).ok().context("设备状态数据无效")?,
        snmp::Value::Bytes(bytes) if bytes.len() == 1 => bytes[0],
        snmp::Value::Bytes(bytes) => {
            let text = std::str::from_utf8(bytes)
                .context("设备状态数据无效")?
                .trim();
            ensure!(
                text.len() == 2 && text.bytes().all(|b| b.is_ascii_hexdigit()),
                "设备状态数据无效"
            );
            u8::from_str_radix(text, 16).context("设备状态数据无效")?
        }
    };
    Ok(FbplImmediateStatus::decode(byte))
}

fn issue(
    code: impl Into<String>,
    label: impl Into<String>,
    severity: StatusSeverity,
    action: impl Into<String>,
    category: &'static str,
) -> StatusIssue {
    StatusIssue::with_category(code, label, severity, action, category)
}

fn finalize_state(
    mut fatal: Vec<StatusIssue>,
    mut busy: Vec<StatusIssue>,
    mut warn: Vec<StatusIssue>,
) -> DeviceState {
    if !fatal.is_empty() {
        let label = fatal[0].label.clone();
        let severity = if fatal.iter().any(|i| i.severity == StatusSeverity::Error) {
            StatusSeverity::Error
        } else {
            StatusSeverity::Warn
        };
        fatal.append(&mut busy);
        fatal.append(&mut warn);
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
        busy.append(&mut warn);
        return DeviceState {
            category: "busy".into(),
            label,
            severity: StatusSeverity::Info,
            blocking: true,
            recoverable_busy: true,
            issues: busy,
        };
    }
    if !warn.is_empty() {
        return DeviceState {
            category: "ready".into(),
            label: "就绪".into(),
            severity: StatusSeverity::Warn,
            blocking: false,
            recoverable_busy: false,
            issues: warn,
        };
    }
    DeviceState::ready()
}
