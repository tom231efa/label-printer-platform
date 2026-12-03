//! Lightweight pure parsers for Brother 32-byte and Epson USB binary status frames.
//!
//! Used by the agent only for real-time hardware loop control (pre-check, completion, error abort)
//! while preserving and returning untouched raw status bytes to the platform.

#[path = "status_epson.rs"]
mod epson;

use crate::messages::{ExpectedBrotherMedia, ExpectedBrotherQlMedia, ExpectedBrotherTdRjMedia};
pub use crate::status_fbpl::{
    FBPL_EXTENDED_STATUS_LEN, FbplExtendedRawStatus, FbplMessageState, MAX_FBPL_MODEL_REPLY_BYTES,
    parse_fbpl_extended_status, parse_fbpl_model_reply,
};
pub use crate::status_ql2::{
    QL2_DC1_BSON_DOC_LEN, QL2_DC1_CMD1, QL2_DC1_CMD2, QL2_DC1_HEADER_LEN, QL2_DC1_MAX_PAYLOAD_LEN,
    QL2_DC1_RESPONSE_LEN, QL2_DC1_RESULT_ERROR, QL2_DC1_RESULT_OK, QL2_INVALIDATE_BYTES,
    QL2_MEDIA_CHIP_REQUEST, QL2_SERIES_CODE, Ql2Dc1Header, parse_ql2_dc1_header,
    ql2_cancel_command,
};
pub use epson::{
    EpsonRawStatus, EpsonStatusLayoutKind, epson_bdc_st2_frame_len, parse_epson_ascii_bdc_st,
    parse_epson_bdc_st2, parse_epson_status, parse_epson_status_by_len,
};
use thiserror::Error;

/// Errors returned when decoding raw hardware status bytes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StatusParseError {
    #[error("设备状态长度无效")]
    InvalidLength,
    #[error("设备状态帧头无效")]
    InvalidHeader,
    #[error("不支持该状态格式")]
    UnsupportedFormat,
}

/// Parsed fields of a 32-byte Brother raster status block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrotherRawStatus {
    pub series_code: u8,
    pub model_code: u8,
    pub country_code: u8,
    pub battery_level: u8,
    pub extended_error: u8,
    pub error_1: u8,
    pub error_2: u8,
    pub media_width_code: u8,
    pub media_type: u8,
    pub mode: u8,
    pub media_length_mm: u8,
    pub state_type: u8,
    pub phase_type: u8,
    pub phase_number: u16,
    pub notification_number: u8,
    pub tape_color: u8,
    pub text_color: u8,
    /// Byte 26: tube ribbon ink colour code on dual-bay PVC tube models (`PT-E800T`/`E800TK`/`E850TKW`).
    pub tube_ink_color: u8,
    /// Byte 27: PVC tube presence (`0` = absent, non-zero = inserted) on dual-bay PVC models.
    pub tube_code: u8,
    /// Byte 28: PVC tube ribbon cassette presence (`0` = absent, non-zero = inserted).
    pub tube_ribbon_code: u8,
    /// Byte 29: PVC tube ribbon remaining level (`3` or `4` = depleted).
    pub tube_ribbon_level: u8,
}

impl BrotherRawStatus {
    /// True if any hardware error bit or error/power-off status type is set.
    pub const fn has_error(&self) -> bool {
        self.error_1 != 0
            || self.error_2 != 0
            || self.extended_error != 0
            || matches!(self.state_type, 0x02 | 0x04)
    }

    pub const fn is_cover_open(&self) -> bool {
        self.error_2 & 0x10 != 0 || (self.state_type == 0x05 && self.notification_number == 0x01)
    }

    pub const fn is_busy_phase(&self) -> bool {
        self.phase_type != 0 || self.phase_number != 0 || self.notification_number == 0x03
    }

    pub const fn is_printing_phase(&self) -> bool {
        self.state_type == 0x06 && self.phase_type == 0x01
    }

    pub const fn is_waiting_phase(&self) -> bool {
        self.state_type == 0x06 && self.phase_type == 0x00 && self.phase_number == 0x0000
    }

    pub const fn is_printing_completed(&self) -> bool {
        self.state_type == 0x01
    }

    pub const fn is_ready_for_print(&self) -> bool {
        !self.has_error() && !self.is_busy_phase() && self.media_type != 0x00
    }

    pub fn matches_expected_media(&self, expected: &ExpectedBrotherMedia) -> bool {
        self.model_code == expected.model_code
            && self.media_type == expected.media_type
            && self.media_width_code == expected.media_width_code
            && self.media_length_mm == expected.media_length_mm
            && self.tape_color == expected.tape_color
            && self.text_color == expected.text_color
    }

    /// True when this 32-byte status comes from a dual-bay PVC industrial tube model
    /// (`PT-E800T` `0x6B`, `PT-E800TK` `0x6C`, `PT-E850TKW` `0x6D`).
    pub const fn is_dual_bay_pvc_model(&self) -> bool {
        self.series_code == 0x30 && matches!(self.model_code, 0x6B..=0x6D)
    }

    pub const fn pvc_tube_present(&self) -> bool {
        self.tube_code != 0
    }

    pub const fn pvc_ribbon_present(&self) -> bool {
        self.tube_ribbon_code != 0
    }

    pub const fn pvc_ribbon_depleted(&self) -> bool {
        matches!(self.tube_ribbon_level, 3 | 4)
    }

    /// True when a dual-bay PVC tube printer reports both tube and non-depleted tube ribbon ready.
    pub const fn is_pvc_tube_bay_ready(&self) -> bool {
        self.is_dual_bay_pvc_model()
            && self.pvc_tube_present()
            && self.pvc_ribbon_present()
            && !self.pvc_ribbon_depleted()
    }

    /// Validates Brother P-touch media readiness, matching LAN direct behavior for dual-bay PVC
    /// tube models (`PT-E800T` / `PT-E800TK` / `PT-E850TKW`) while leaving all other jobs and
    /// models unchanged.
    pub const fn pt_media_precheck_error(&self, is_pvc_tube_job: bool) -> Option<&'static str> {
        if is_pvc_tube_job && self.is_dual_bay_pvc_model() {
            if !self.pvc_tube_present() {
                return Some(if self.media_type == 0x00 {
                    "未装标签带"
                } else {
                    "未装 PVC 套管"
                });
            }
            if !self.pvc_ribbon_present() {
                return Some("未装套管碳带");
            }
            if self.pvc_ribbon_depleted() {
                return Some("套管碳带已用完");
            }
            return None;
        }
        if self.media_type == 0x00 {
            return Some("未装标签带");
        }
        if is_pvc_tube_job {
            return Some("该机型不支持 PVC 套管");
        }
        if self.media_type == 0x12 && self.is_dual_bay_pvc_model() {
            if !self.pvc_tube_present() {
                return Some("未装 PVC 套管");
            }
            if !self.pvc_ribbon_present() {
                return Some("未装套管碳带");
            }
            if self.pvc_ribbon_depleted() {
                return Some("套管碳带已用完");
            }
        }
        None
    }

    /// Compares whether two Brother P-touch status frames report the same loaded cassette/bay
    /// identity (matching LAN direct `same_media`).
    pub const fn same_pt_media(&self, other: &Self) -> bool {
        self.series_code == other.series_code
            && self.model_code == other.model_code
            && self.media_type == other.media_type
            && self.media_width_code == other.media_width_code
            && self.media_length_mm == other.media_length_mm
            && self.tape_color == other.tape_color
            && self.text_color == other.text_color
    }

    /// Normalized Brother QL media kind from status byte 11 (`0x0A`/`0x4A` continuous DK,
    /// `0x0B`/`0x4B` die-cut DK, `0x8A` continuous direct-thermal, `0x8B` die-cut direct-thermal).
    pub const fn ql_media_kind(&self) -> Option<BrotherQlMediaKind> {
        BrotherQlMediaKind::from_status_byte(self.media_type)
    }

    /// True when this 32-byte status comes from a legacy Brother QL model supporting direct-thermal
    /// rolls (`QL-1115NWB`, `series_code = 0x34`, `model_code = 0x45`).
    pub const fn ql_supports_dt_media(&self) -> bool {
        self.series_code == 0x34 && self.model_code == 0x45
    }

    /// True when a Brother QL 32-byte status carries a non-recoverable pre-start error.
    pub const fn has_ql_fatal_error(&self) -> bool {
        (self.error_1 & !0x10) != 0
            || (self.error_2 & !0x02) != 0
            || self.extended_error != 0
            || matches!(self.state_type, 0x02 | 0x04)
            || !matches!(self.state_type, 0x00 | 0x01 | 0x05 | 0x06)
            || !matches!(
                (self.phase_type, self.phase_number),
                (0x00, 0x0000) | (0x01, 0x0000)
            )
            || !matches!(self.notification_number, 0x00 | 0x03 | 0x04)
    }

    /// True when a Brother QL 32-byte status indicates a transient busy state before printing.
    pub const fn is_ql_busy(&self) -> bool {
        !self.has_ql_fatal_error()
            && (self.phase_type != 0
                || self.phase_number != 0
                || self.notification_number == 0x03
                || self.error_1 & 0x10 != 0
                || self.error_2 & 0x02 != 0
                || matches!(self.state_type, 0x01 | 0x05 | 0x06))
    }

    /// Whether status byte 25 bit 7 (`0x80`, stored in `text_color`) reports a hardware-detected
    /// Brother QL-8xx black/red two-color roll.
    pub const fn ql_is_two_color_roll(&self) -> bool {
        self.text_color & 0x80 != 0
    }

    /// Compares the loaded Brother QL roll geometry (`series_code`, `model_code`, normalized kind,
    /// width code, length code) against `expected`.
    pub fn matches_expected_ql_roll(&self, expected: &ExpectedBrotherQlMedia) -> bool {
        let Some(actual_kind) = self.ql_media_kind() else {
            return false;
        };
        let Some(expected_kind) = BrotherQlMediaKind::from_status_byte(expected.media_type) else {
            return false;
        };
        if actual_kind.is_dt() && !self.ql_supports_dt_media() {
            return false;
        }
        self.series_code == expected.series_code
            && self.model_code == expected.model_code
            && actual_kind == expected_kind
            && self.media_width_code == expected.media_width_code
            && self.media_length_mm == expected.media_length_code
    }

    /// Compares a Brother QL status frame against a frozen [`ExpectedBrotherQlMedia`] snapshot,
    /// including hardware two-color detection when `require_two_color_detected` is set.
    pub fn matches_expected_ql_media(&self, expected: &ExpectedBrotherQlMedia) -> bool {
        self.matches_expected_ql_roll(expected)
            && (!expected.require_two_color_detected || self.ql_is_two_color_roll())
    }

    /// Compares whether two Brother QL status frames describe the same loaded roll (DK or DT).
    pub fn same_ql_media(&self, other: &Self) -> bool {
        let Some(k1) = self.ql_media_kind() else {
            return false;
        };
        let Some(k2) = other.ql_media_kind() else {
            return false;
        };
        if k1.is_dt() && (!self.ql_supports_dt_media() || !other.ql_supports_dt_media()) {
            return false;
        }
        k1 == k2
            && self.media_width_code == other.media_width_code
            && self.media_length_mm == other.media_length_mm
    }

    /// True when a Brother TD / RJ 32-byte status carries a non-recoverable pre-start error.
    pub const fn has_tdrj_fatal_error(&self) -> bool {
        (self.error_1 & !0x10) != 0
            || (self.error_2 & !0x02) != 0
            || self.extended_error != 0
            || matches!(self.state_type, 0x02 | 0x04)
            || !matches!(self.state_type, 0x00 | 0x01 | 0x05 | 0x06)
            || !matches!(
                (self.phase_type, self.phase_number),
                (0x00, 0x0000) | (0x01, 0x0000)
            )
            || self.notification_number == 0x01
            || !matches!(
                self.notification_number,
                0x00 | 0x01 | 0x02 | 0x03 | 0x04 | 0x05 | 0x07
            )
    }

    /// True when a Brother TD / RJ 32-byte status indicates a transient busy state before printing.
    pub const fn is_tdrj_busy(&self) -> bool {
        !self.has_tdrj_fatal_error()
            && (self.phase_type != 0
                || self.phase_number != 0
                || self.error_1 & 0x10 != 0
                || self.error_2 & 0x02 != 0
                || matches!(self.notification_number, 0x03 | 0x05 | 0x07)
                || matches!(self.state_type, 0x01 | 0x05 | 0x06))
    }

    /// Compares a Brother TD / RJ status frame against a frozen [`ExpectedBrotherTdRjMedia`] identity.
    pub const fn matches_expected_tdrj(&self, expected: &ExpectedBrotherTdRjMedia) -> bool {
        self.series_code == expected.series_code && self.model_code == expected.model_code
    }
}

/// Normalized Brother QL media kind reported by status byte 11 (`0x0A`/`0x4A` continuous DK,
/// `0x0B`/`0x4B` die-cut DK, `0x8A` continuous direct-thermal, `0x8B` die-cut direct-thermal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrotherQlMediaKind {
    Continuous,
    DieCut,
    DtContinuous,
    DtDieCut,
}

impl BrotherQlMediaKind {
    pub const fn from_status_byte(code: u8) -> Option<Self> {
        match code {
            0x0A | 0x4A => Some(Self::Continuous),
            0x0B | 0x4B => Some(Self::DieCut),
            0x8A => Some(Self::DtContinuous),
            0x8B => Some(Self::DtDieCut),
            _ => None,
        }
    }

    /// True for `QL-1115NWB` direct-thermal wire media codes (`0x8A` / `0x8B`).
    pub const fn is_dt(self) -> bool {
        matches!(self, Self::DtContinuous | Self::DtDieCut)
    }
}

/// Parses a 32-byte Brother status block (`80 20 42 <series> <model> ...`).
pub fn parse_brother_status(frame: &[u8]) -> Result<BrotherRawStatus, StatusParseError> {
    if frame.len() != 32 {
        return Err(StatusParseError::InvalidLength);
    }
    if frame[0] != 0x80 || frame[1] != 0x20 || frame[2] != 0x42 {
        return Err(StatusParseError::InvalidHeader);
    }
    if frame[23] != 0x00 {
        return Err(StatusParseError::UnsupportedFormat);
    }
    Ok(BrotherRawStatus {
        series_code: frame[3],
        model_code: frame[4],
        country_code: frame[5],
        battery_level: frame[6],
        extended_error: frame[7],
        error_1: frame[8],
        error_2: frame[9],
        media_width_code: frame[10],
        media_type: frame[11],
        mode: frame[15],
        media_length_mm: frame[17],
        state_type: frame[18],
        phase_type: frame[19],
        phase_number: u16::from_be_bytes([frame[20], frame[21]]),
        notification_number: frame[22],
        tape_color: frame[24],
        text_color: frame[25],
        tube_ink_color: frame[26],
        tube_code: frame[27],
        tube_ribbon_code: frame[28],
        tube_ribbon_level: frame[29],
    })
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
