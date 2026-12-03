//! Lightweight pure parser for Brother Series `0x43` FBPL 8-byte `<ESC>!S` extended status
//! frames and `~!T` ASCII model responses.
//!
//! Used by the agent for real-time pre-print readiness checks and post-send completion polling
//! while preserving untouched raw status bytes for the platform.

use crate::status::StatusParseError;

/// Fixed wire length of an FBPL `<ESC>!S` extended status frame (`<STX>[b1..b4]<ETX><CR><LF>`).
pub const FBPL_EXTENDED_STATUS_LEN: usize = 8;

/// Maximum accepted length for a `~!T` model inquiry reply.
pub const MAX_FBPL_MODEL_REPLY_BYTES: usize = 256;

/// Decoded Status Byte #1 (message state) of `<ESC>!S`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Decoded 8-byte FBPL extended status response (`<STX>[b1][b2][b3][b4]<ETX><CR><LF>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FbplExtendedRawStatus {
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

impl FbplExtendedRawStatus {
    /// True if any fatal hardware error bit or error/unknown message state is present.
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

    /// True while the printer is actively imaging, printing, feeding, cutting, or waiting to take a label.
    pub const fn is_active(self) -> bool {
        self.message.is_active()
    }

    /// True when pre-print is blocked only by a transient busy condition (no fatal error or pause).
    pub const fn is_recoverable_busy(self) -> bool {
        !self.has_error()
            && self.unknown_warning_bits == 0
            && !matches!(
                self.message,
                FbplMessageState::Pause | FbplMessageState::WaitingPrintKey
            )
            && (self.is_active() || self.rs232_buffer_full)
    }

    /// True when a mid-print fault occurred that requires stopping and moving to manual review.
    pub const fn is_mid_print_fault(self) -> bool {
        self.has_error()
            || self.unknown_warning_bits != 0
            || matches!(
                self.message,
                FbplMessageState::Pause | FbplMessageState::WaitingPrintKey
            )
    }

    /// Concise user-facing Chinese error label for pre-start or mid-print rejection.
    pub const fn short_error(self) -> &'static str {
        if self.head_open {
            "打印头舱盖未关"
        } else if self.paper_jam {
            "卡纸"
        } else if self.paper_empty {
            "缺纸"
        } else if self.ribbon_jam {
            "碳带卡住"
        } else if self.ribbon_empty {
            "缺碳带"
        } else if self.cutter_jam {
            "切刀故障"
        } else if self.head_overheat {
            "打印头过热"
        } else if self.motor_overheat {
            "电机过热"
        } else if self.head_error {
            "打印头故障"
        } else if self.insufficient_memory {
            "内存不足"
        } else if matches!(self.message, FbplMessageState::Pause) {
            "设备已暂停"
        } else if matches!(self.message, FbplMessageState::WaitingPrintKey) {
            "等待按打印键"
        } else if self.is_recoverable_busy() {
            "设备忙碌"
        } else if self.has_error() || self.unknown_warning_bits != 0 {
            "设备处于异常状态"
        } else {
            "设备未就绪"
        }
    }
}

/// Parses an 8-byte FBPL `<ESC>!S` extended status frame (`<STX>[b1][b2][b3][b4]<ETX><CR><LF>`).
pub fn parse_fbpl_extended_status(frame: &[u8]) -> Result<FbplExtendedRawStatus, StatusParseError> {
    if frame.len() != FBPL_EXTENDED_STATUS_LEN {
        return Err(StatusParseError::InvalidLength);
    }
    if frame[0] != 0x02 || frame[5] != 0x03 || frame[6] != 0x0D || frame[7] != 0x0A {
        return Err(StatusParseError::InvalidHeader);
    }
    let [b1, b2, b3, b4] = [frame[1], frame[2], frame[3], frame[4]];
    let warn_bad_base = if b2 & 0xC0 == 0x40 { 0 } else { b2 & 0xC0 };
    let err1_bad_base = if b3 & 0xC0 == 0x40 { 0 } else { b3 & 0xC0 };
    let err2_bad_base = if b4 & 0xC0 == 0x40 { 0 } else { b4 & 0xC0 };
    let (w, e1, e2) = (b2 & 0x3F, b3 & 0x3F, b4 & 0x3F);

    Ok(FbplExtendedRawStatus {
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

/// Parses and validates a raw ASCII model name reply returned by FBPL `~!T\r\n`.
pub fn parse_fbpl_model_reply(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_FBPL_MODEL_REPLY_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let trimmed = text.trim_matches(|c: char| c.is_ascii_control() || c.is_ascii_whitespace());
    if trimmed.is_empty() || !trimmed.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        return None;
    }
    Some(trimmed.to_owned())
}
