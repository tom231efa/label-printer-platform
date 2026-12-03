//! Lightweight pure helpers for Brother next-generation QL2 (`brother_ql2` / `ql2-bson`)
//! 32-byte status evaluation, DC1 media-chip response header parsing, and cancel command framing.
//!
//! Used by the local agent for real-time USB pre-check, completion tracking, and read-only
//! media-chip probing while forwarding untouched raw bytes to the platform.

use crate::{
    messages::ExpectedBrotherQl2Media,
    status::{BrotherQlMediaKind, BrotherRawStatus, StatusParseError},
};

/// Status frame byte 3 identifying the Brother QL2 series (`'D'`, `0x44`).
pub const QL2_SERIES_CODE: u8 = 0x44;
/// Leading `0x00` invalidate byte count sent before `ESC @` and before `ESC i CAN`.
pub const QL2_INVALIDATE_BYTES: usize = 661;
/// 8-byte DC1 media-chip read request sent over local links (USB).
pub const QL2_MEDIA_CHIP_REQUEST: [u8; 8] = [0x1B, 0x69, 0x11, 0x49, 0x4C, 0x00, 0x00, 0x00];
/// Length of the 5-byte DC1 media-chip response header (`49 4C <res> <len_u16_le>`).
pub const QL2_DC1_HEADER_LEN: usize = 5;
/// First DC1 command echo byte (`'I'`).
pub const QL2_DC1_CMD1: u8 = 0x49;
/// Second DC1 command echo byte (`'L'`).
pub const QL2_DC1_CMD2: u8 = 0x4C;
/// DC1 result byte indicating a valid BSON payload follows.
pub const QL2_DC1_RESULT_OK: u8 = 0x00;
/// DC1 result byte indicating media-chip query failure.
pub const QL2_DC1_RESULT_ERROR: u8 = 0x01;
/// Expected BSON document length for QL2 v1 media-chip records.
pub const QL2_DC1_BSON_DOC_LEN: usize = 154;
/// Total wire length of a normal DC1 + BSON media-chip response (`5 + 154 = 159` bytes).
pub const QL2_DC1_RESPONSE_LEN: usize = QL2_DC1_HEADER_LEN + QL2_DC1_BSON_DOC_LEN;
/// Upper bound accepted for DC1 response payload length to guard against malformed streams.
pub const QL2_DC1_MAX_PAYLOAD_LEN: usize = 4096;

/// Builds the official QL2 cancel sequence: 661 `0x00` invalidate bytes followed by `ESC i CAN`
/// (`1B 69 18`).
pub fn ql2_cancel_command() -> Vec<u8> {
    let mut out = vec![0x00; QL2_INVALIDATE_BYTES + 3];
    out[QL2_INVALIDATE_BYTES] = 0x1B;
    out[QL2_INVALIDATE_BYTES + 1] = 0x69;
    out[QL2_INVALIDATE_BYTES + 2] = 0x18;
    out
}

/// Parsed 5-byte DC1 media-chip response header (`49 4C <res> <len_u16_le>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ql2Dc1Header {
    pub ok: bool,
    pub payload_len: u16,
}

/// Parses a 5-byte DC1 media-chip response header (`49 4C <00=ok|01=err> <len_u16_le>`).
pub fn parse_ql2_dc1_header(bytes: &[u8]) -> Result<Ql2Dc1Header, StatusParseError> {
    if bytes.len() < QL2_DC1_HEADER_LEN {
        return Err(StatusParseError::InvalidLength);
    }
    if bytes[0] != QL2_DC1_CMD1 || bytes[1] != QL2_DC1_CMD2 {
        return Err(StatusParseError::InvalidHeader);
    }
    let ok = match bytes[2] {
        QL2_DC1_RESULT_OK => true,
        QL2_DC1_RESULT_ERROR => false,
        _ => return Err(StatusParseError::UnsupportedFormat),
    };
    let payload_len = u16::from_le_bytes([bytes[3], bytes[4]]);
    if usize::from(payload_len) > QL2_DC1_MAX_PAYLOAD_LEN {
        return Err(StatusParseError::InvalidLength);
    }
    Ok(Ql2Dc1Header { ok, payload_len })
}

impl BrotherRawStatus {
    /// Whether status byte 15 bit 0 (`0x01`) indicates Mode 9 delta-row compression support.
    pub const fn ql2_supports_mode9(&self) -> bool {
        self.mode & 0x01 != 0
    }

    /// Whether status byte 25 (`text_color` slot in the shared 32-byte struct) reports a black/red
    /// two-color roll (`0x81`).
    pub const fn ql2_is_two_color_roll(&self) -> bool {
        self.text_color == 0x81
    }

    /// Whether a QL2 status frame reports the active printing phase (`(0x01, 0x0000)` or
    /// `(0x01, 0x0014)`).
    pub const fn is_ql2_printing_phase(&self) -> bool {
        self.state_type == 0x06
            && matches!(
                (self.phase_type, self.phase_number),
                (0x01, 0x0000) | (0x01, 0x0014)
            )
    }

    /// True when a Brother QL2 32-byte status carries a non-recoverable pre-start error.
    pub const fn has_ql2_fatal_error(&self) -> bool {
        self.extended_error != 0
            || (self.error_1 & !0x10) != 0
            || (self.error_2 & !0x02) != 0
            || !matches!(self.state_type, 0x00 | 0x01 | 0x05 | 0x06)
            || !matches!(
                (self.phase_type, self.phase_number),
                (0x00, 0x0000) | (0x01, 0x0000) | (0x01, 0x0014)
            )
            || !matches!(self.notification_number, 0x00 | 0x02..=0x07 | 0x0B | 0x0C)
    }

    /// True when a Brother QL2 32-byte status indicates a transient busy state before printing.
    pub const fn is_ql2_busy(&self) -> bool {
        !self.has_ql2_fatal_error()
            && (self.phase_type != 0
                || self.phase_number != 0
                || self.error_1 & 0x10 != 0
                || self.error_2 & 0x02 != 0
                || matches!(self.notification_number, 0x03 | 0x05 | 0x07 | 0x0B)
                || matches!(self.state_type, 0x01 | 0x05 | 0x06))
    }

    /// True when a QL2 automatic notification frame received mid-print indicates a fault.
    pub const fn has_ql2_mid_print_error(&self) -> bool {
        self.error_1 != 0
            || self.error_2 != 0
            || self.extended_error != 0
            || !matches!(self.state_type, 0x00 | 0x01 | 0x05 | 0x06)
            || !matches!(
                (self.phase_type, self.phase_number),
                (0x00, 0x0000) | (0x01, 0x0000) | (0x01, 0x0014)
            )
            || !matches!(self.notification_number, 0x00 | 0x02..=0x07 | 0x0B | 0x0C)
    }

    /// Normalized Brother QL2 media kind from status byte 11 (`0x0A`/`0x4A` continuous,
    /// `0x0B`/`0x4B` die-cut). QL2 does not support legacy `QL-1115NWB` DT codes (`0x8A`/`0x8B`).
    pub const fn ql2_media_kind(&self) -> Option<BrotherQlMediaKind> {
        match self.ql_media_kind() {
            Some(kind) if !kind.is_dt() => Some(kind),
            _ => None,
        }
    }

    /// Compares whether two Brother QL2 status frames describe the same loaded DK roll.
    pub fn same_ql2_media(&self, other: &Self) -> bool {
        let Some(k1) = self.ql2_media_kind() else {
            return false;
        };
        let Some(k2) = other.ql2_media_kind() else {
            return false;
        };
        k1 == k2
            && self.media_width_code == other.media_width_code
            && self.media_length_mm == other.media_length_mm
    }

    /// Compares the loaded QL2 roll geometry (`series_code`, `model_code`, normalized kind,
    /// width code, length code) against `expected`.
    pub fn matches_expected_ql2_roll(&self, expected: &ExpectedBrotherQl2Media) -> bool {
        let Some(actual_kind) = self.ql2_media_kind() else {
            return false;
        };
        let Some(expected_kind) =
            BrotherQlMediaKind::from_status_byte(expected.media_type).filter(|k| !k.is_dt())
        else {
            return false;
        };
        self.series_code == expected.series_code
            && self.model_code == expected.model_code
            && actual_kind == expected_kind
            && self.media_width_code == expected.media_width_code
            && self.media_length_mm == expected.media_length_code
    }

    /// Compares a Brother QL2 status frame against all fields of [`ExpectedBrotherQl2Media`],
    /// including optional two-color roll, frozen `color_mode_code`, and Mode 9 requirements.
    pub fn matches_expected_ql2_media(&self, expected: &ExpectedBrotherQl2Media) -> bool {
        if !self.matches_expected_ql2_roll(expected) {
            return false;
        }
        if expected.require_two_color && self.text_color != 0x00 && !self.ql2_is_two_color_roll() {
            return false;
        }
        if let Some(expected_color) = expected.expected_color_mode_code
            && self.text_color != expected_color
        {
            return false;
        }
        !expected.require_mode9 || self.ql2_supports_mode9()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::parse_brother_status;

    fn sample_ql2_frame() -> [u8; 32] {
        let mut frame = [0u8; 32];
        frame[0] = 0x80;
        frame[1] = 0x20;
        frame[2] = 0x42;
        frame[3] = QL2_SERIES_CODE;
        frame[4] = 0x35; // QL-2150NWB
        frame[5] = 0x30;
        frame[10] = 62;
        frame[11] = 0x0A; // continuous
        frame[15] = 0x01; // Mode 9 supported
        frame[16] = 0x5F; // remaining level
        frame[25] = 0x01; // monochrome
        frame
    }

    #[test]
    fn ql2_cancel_command_matches_official_wire_layout() {
        let cmd = ql2_cancel_command();
        assert_eq!(cmd.len(), 664);
        assert!(cmd[..661].iter().all(|&b| b == 0x00));
        assert_eq!(&cmd[661..], &[0x1B, 0x69, 0x18]);
    }

    #[test]
    fn dc1_header_parser_handles_ok_err_and_invalid_frames() {
        let ok = parse_ql2_dc1_header(&[0x49, 0x4C, 0x00, 0x9A, 0x00]).unwrap();
        assert_eq!(
            ok,
            Ql2Dc1Header {
                ok: true,
                payload_len: 154
            }
        );

        let err = parse_ql2_dc1_header(&[0x49, 0x4C, 0x01, 0x00, 0x00]).unwrap();
        assert_eq!(
            err,
            Ql2Dc1Header {
                ok: false,
                payload_len: 0
            }
        );

        assert_eq!(
            parse_ql2_dc1_header(&[0x49, 0x4C, 0x00]),
            Err(StatusParseError::InvalidLength)
        );
        assert_eq!(
            parse_ql2_dc1_header(&[0x49, 0x4D, 0x00, 0x00, 0x00]),
            Err(StatusParseError::InvalidHeader)
        );
        assert_eq!(
            parse_ql2_dc1_header(&[0x49, 0x4C, 0x02, 0x00, 0x00]),
            Err(StatusParseError::UnsupportedFormat)
        );
    }

    #[test]
    fn ql2_status_error_busy_and_phase_rules() {
        let raw = sample_ql2_frame();
        let status = parse_brother_status(&raw).unwrap();
        assert!(!status.has_ql2_fatal_error());
        assert!(!status.is_ql2_busy());
        assert!(!status.has_ql2_mid_print_error());
        assert!(status.ql2_supports_mode9());
        assert!(!status.ql2_is_two_color_roll());

        // Phase (0x01, 0x0014) is valid Printing on QL2 (busy before print, valid mid-print).
        let mut printing14 = raw;
        printing14[18] = 0x06;
        printing14[19] = 0x01;
        printing14[20] = 0x00;
        printing14[21] = 0x14;
        let p14 = parse_brother_status(&printing14).unwrap();
        assert!(!p14.has_ql2_fatal_error());
        assert!(p14.is_ql2_busy());
        assert!(p14.is_ql2_printing_phase());
        assert!(!p14.has_ql2_mid_print_error());

        // Extended error (byte 7) is fatal both pre-start and mid-print.
        let mut ext = raw;
        ext[7] = 0x23;
        let ext_s = parse_brother_status(&ext).unwrap();
        assert!(ext_s.has_ql2_fatal_error());
        assert!(ext_s.has_ql2_mid_print_error());

        // error_1 bit 4 (in use) and error_2 bit 1 (buffer full) are recoverable busy pre-start.
        let mut in_use = raw;
        in_use[8] = 0x10;
        let in_use_s = parse_brother_status(&in_use).unwrap();
        assert!(!in_use_s.has_ql2_fatal_error());
        assert!(in_use_s.is_ql2_busy());

        // Undocumented error_2 bit 3 is fatal.
        let mut unk_err2 = raw;
        unk_err2[9] = 0x08;
        assert!(
            parse_brother_status(&unk_err2)
                .unwrap()
                .has_ql2_fatal_error()
        );

        // state_type 0x03 (OffLine) and notification 0x01 (CoverOpened) are fatal.
        let mut offline = raw;
        offline[18] = 0x03;
        assert!(
            parse_brother_status(&offline)
                .unwrap()
                .has_ql2_fatal_error()
        );
        let mut cover = raw;
        cover[18] = 0x05;
        cover[22] = 0x01;
        assert!(parse_brother_status(&cover).unwrap().has_ql2_fatal_error());
        assert!(
            parse_brother_status(&cover)
                .unwrap()
                .has_ql2_mid_print_error()
        );

        // Waiting for cutting (0x0B) is busy pre-start, allowed mid-print.
        let mut cut_wait = raw;
        cut_wait[18] = 0x05;
        cut_wait[22] = 0x0B;
        let cut_s = parse_brother_status(&cut_wait).unwrap();
        assert!(!cut_s.has_ql2_fatal_error());
        assert!(cut_s.is_ql2_busy());
        assert!(!cut_s.has_ql2_mid_print_error());
    }

    #[test]
    fn ql2_expected_media_checks_roll_mode9_and_two_color() {
        let mut raw = sample_ql2_frame();
        raw[11] = 0x4A; // continuous variant code
        let status = parse_brother_status(&raw).unwrap();
        let expected = ExpectedBrotherQl2Media {
            series_code: QL2_SERIES_CODE,
            model_code: 0x35,
            media_type: 0x0A,
            media_width_code: 62,
            media_length_code: 0,
            require_two_color: false,
            require_mode9: true,
            expected_color_mode_code: None,
        };
        assert!(status.matches_expected_ql2_media(&expected));

        let mut need_bicolor = expected.clone();
        need_bicolor.require_two_color = true;
        assert!(!status.matches_expected_ql2_media(&need_bicolor));

        raw[25] = 0x81;
        let bicolor_status = parse_brother_status(&raw).unwrap();
        assert!(bicolor_status.matches_expected_ql2_media(&need_bicolor));

        let mut frozen_bicolor = need_bicolor.clone();
        frozen_bicolor.expected_color_mode_code = Some(0x81);
        assert!(bicolor_status.matches_expected_ql2_media(&frozen_bicolor));

        raw[25] = 0x00;
        let unspecified_status = parse_brother_status(&raw).unwrap();
        assert!(unspecified_status.matches_expected_ql2_media(&need_bicolor));
        assert!(!unspecified_status.matches_expected_ql2_media(&frozen_bicolor));
        let mut frozen_unspec = need_bicolor;
        frozen_unspec.expected_color_mode_code = Some(0x00);
        assert!(unspecified_status.matches_expected_ql2_media(&frozen_unspec));

        raw[15] = 0x00;
        let no_mode9_status = parse_brother_status(&raw).unwrap();
        assert!(!no_mode9_status.matches_expected_ql2_media(&expected));
    }

    #[test]
    fn ql2_rejects_legacy_dt_media_codes() {
        for dt_code in [0x8Au8, 0x8B] {
            let mut raw = sample_ql2_frame();
            raw[11] = dt_code;
            let status = parse_brother_status(&raw).unwrap();
            assert_eq!(status.ql2_media_kind(), None);
            assert!(!status.same_ql2_media(&status));
            let exp_dt = ExpectedBrotherQl2Media {
                series_code: QL2_SERIES_CODE,
                model_code: 0x35,
                media_type: dt_code,
                media_width_code: 62,
                media_length_code: 0,
                require_two_color: false,
                require_mode9: false,
                expected_color_mode_code: None,
            };
            assert!(!status.matches_expected_ql2_roll(&exp_dt));
            assert!(!status.matches_expected_ql2_media(&exp_dt));
        }
    }
}
