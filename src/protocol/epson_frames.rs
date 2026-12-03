//! Epson LabelWorks maintenance / auxiliary frame codecs.
//!
//! - Device setting frames (`U`, `f`, `w`, `CF;`, `CR;`): verified on real LW-Z5000 over Ethernet
//!   TCP/UDP 9100 on 2026-11-29 and wired into `src/protocol/epson_settings.rs`.
//! - Die-cut label alignment command `l` (`0x6C`): wired into `epson_codec.rs` (`L4_78b` die-cut
//!   and explicit offsets) and `epson_codec_z900.rs` (`Usb20bZ900`).
use crate::models::{Epson, EpsonFamily, Model};
use anyhow::{Result, ensure};

/// Appends one ESC/LW framed command (`1B 7B <len> <opcode> <params...> <checksum> 7D`).
pub(crate) fn command(output: &mut Vec<u8>, opcode: u8, parameters: &[u8]) {
    output.extend_from_slice(&[0x1b, b'{', (parameters.len() + 3) as u8, opcode]);
    output.extend_from_slice(parameters);
    output.push(
        parameters
            .iter()
            .fold(opcode, |sum, b| sum.wrapping_add(*b)),
    );
    output.push(b'}');
}

/// Setting session start command `U` (`1B 7B 04 55 01 56 7D`).
/// Verified on LW-Z5000 over Ethernet (2026-11-29).
pub const DEVICE_SETTING_SESSION_START: [u8; 7] = [0x1b, b'{', 0x04, b'U', 0x01, 0x56, b'}'];

/// Setting session end command `U` (`1B 7B 04 55 00 55 7D`).
/// Verified on LW-Z5000 over Ethernet (2026-11-29).
pub const DEVICE_SETTING_SESSION_END: [u8; 7] = [0x1b, b'{', 0x04, b'U', 0x00, 0x55, b'}'];

/// Write prefix sent before a `CF;` device setting record (`1B 7B 03 77 77 7D`).
/// Expects no direct reply; followed immediately by the 12-byte `CF;` record
/// (verified on LW-Z5000 over Ethernet, 2026-11-29).
pub const DEVICE_SETTING_WRITE_PREFIX: [u8; 6] = [0x1b, b'{', 0x03, b'w', b'w', b'}'];

/// Upper bound on `CF;` / `CR;` reply payload length.
pub const MAX_SETTING_REPLY_BODY: usize = 0x100;

/// In-band soft-reset command `!` (`1B 7B 03 21 21 7D`, no reply).
///
/// Official mobile apps invoke this command on Bluetooth links during print start, cancel, and
/// error recovery, and the official desktop driver sends it over Bluetooth except on power-off
/// cancel (`ER == 0x23`) and internal transport fault states. Because sending `!` during normal
/// Bluetooth printing drops the RFCOMM link and stalls some printers until power-cycled, local
/// agents omit it during normal printing and consult [`bluetooth_inband_reset_frame`] instead.
pub const INBAND_SOFT_RESET: [u8; 6] = [0x1b, b'{', 0x03, b'!', b'!', b'}'];

/// Context under which a Bluetooth Classic or BLE local agent decides whether to send
/// [`INBAND_SOFT_RESET`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BluetoothResetContext {
    /// Normal status polling or pre-print / post-print flow: never send `!` on Bluetooth links.
    NormalPrint,
    /// Explicit cancellation or fault recovery with the last observed device error code (`ER`).
    /// Skips `!` when `error_code == 0x23` (`PowerOffCancel`, per official desktop driver behavior).
    CancelOrFaultRecovery { error_code: u8 },
}

/// Returns the in-band soft-reset frame for a Bluetooth Classic / BLE link only when appropriate
/// for `context`: omitted on normal print flows and on `PowerOffCancel` (`0x23`).
pub const fn bluetooth_inband_reset_frame(
    context: BluetoothResetContext,
) -> Option<&'static [u8; 6]> {
    match context {
        BluetoothResetContext::NormalPrint => None,
        BluetoothResetContext::CancelOrFaultRecovery { error_code: 0x23 } => None,
        BluetoothResetContext::CancelOrFaultRecovery { .. } => Some(&INBAND_SOFT_RESET),
    }
}

/// Encodes the die-cut label alignment job command `l` (`0x6C`).
///
/// Format: `1B 7B 05 6C {width+5} {length+5} {checksum} 7D`, where both `width_offset`
/// (tape-width direction) and `length_offset` (longitudinal direction) are in `-5..=5`
/// (wire values `0..=10`), and `checksum` is the low 8 bits of `0x6C + (width+5) + (length+5)`.
/// Default `(0, 0)` encodes to `1B 7B 05 6C 05 05 76 7D`.
pub fn encode_die_cut_alignment(width_offset: i8, length_offset: i8) -> Result<[u8; 8]> {
    ensure!(
        (-5..=5).contains(&width_offset) && (-5..=5).contains(&length_offset),
        "模切对齐偏移须在 -5 到 5 之间"
    );
    let width = (width_offset + 5) as u8;
    let length = (length_offset + 5) as u8;
    let checksum = b'l'.wrapping_add(width).wrapping_add(length);
    Ok([0x1b, b'{', 0x05, b'l', width, length, checksum, b'}'])
}

/// Printable white-zone cross-axis height (in mm, starting at `cross = 0`) for continuous
/// self-laminating cable tape (`TR = 16`, 24 mm or 36 mm), matching official software geometry.
pub(crate) fn self_lam_white_mm(profile: &Epson, tape_width_mm: u8) -> Option<f64> {
    let dots = super::printable_height(profile, tape_width_mm).ok()?;
    let printable_mm = f64::from(dots) * 25.4 / f64::from(profile.resolution_dpi);
    match tape_width_mm {
        24 => Some(if printable_mm >= 19.5 { 5.1 } else { 4.0 }),
        36 => Some(if profile.resolution_dpi == 300 {
            9.3
        } else {
            7.5
        }),
        _ => None,
    }
}

/// Printable white-zone cross-axis height in head dots for continuous self-laminating tape (`TR = 16`).
pub(crate) fn self_lam_white_dots(profile: &Epson, tape_width_mm: u8) -> Option<u32> {
    let white_mm = self_lam_white_mm(profile, tape_width_mm)?;
    Some((white_mm * f64::from(profile.resolution_dpi) / 25.4).round() as u32)
}

/// Returns `true` when landscape pixel `(x, y)` lies inside the physical printable outline of
/// `media_type` (masks the transparent laminate strip on `TR = 16` and corners outside the
/// inscribed circle/ellipse on `TR = 96 / 97`).
pub(crate) fn pixel_printable_for_media(
    profile: &Epson,
    tape_width_mm: u8,
    media_type: u8,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
) -> bool {
    match media_type {
        16 => self_lam_white_dots(profile, tape_width_mm).is_none_or(|white_dots| y < white_dots),
        96 | 97 => {
            let rx = f64::from(width) / 2.0;
            let ry = f64::from(height) / 2.0;
            if rx <= 0.0 || ry <= 0.0 {
                return false;
            }
            let dx = (f64::from(x) + 0.5 - rx) / rx;
            let dy = (f64::from(y) + 0.5 - ry) / ry;
            dx * dx + dy * dy <= 1.0
        }
        _ => true,
    }
}

/// Supported tape widths (mm) for a given Epson `TR` media type code on `model`/`profile`,
/// derived from the official driver paper tables and official software behavior.
pub(crate) fn supported_widths_for_media(model: &Model, profile: &Epson, code: u8) -> Vec<u8> {
    let intersect = |allowed: &[u8]| -> Vec<u8> {
        allowed
            .iter()
            .copied()
            .filter(|w| model.widths.contains(w))
            .collect()
    };
    if profile.family == EpsonFamily::L2Pro100_12b {
        return match code {
            0 => model.widths.to_vec(),
            82 => vec![24, 50],
            84..=87 => vec![100],
            88 => vec![50, 100],
            _ => vec![],
        };
    }
    let has_24 = model.widths.contains(&24);
    let has_tube_14 = has_24 && !matches!(model.name, "LW-900P" | "PEARLabel 360" | "OK900P");
    let has_tube_21 = matches!(
        profile.family,
        EpsonFamily::L4_78b | EpsonFamily::L3_20b | EpsonFamily::Usb20bZ900
    );
    match code {
        0 | 80 | 83 | 128 | 145 | 148 | 149 => model.widths.to_vec(),
        1 | 150 => intersect(&[12, 18, 24]),
        16 => intersect(&[24, 36]),
        17 => intersect(&[18, 24, 36]),
        96..=98 if profile.family == EpsonFamily::Usb20bZ900 => vec![36],
        113 | 114 => intersect(&[6]),
        115 | 116 if has_24 => vec![12],
        117 if has_tube_14 => vec![18],
        118 if has_tube_21 => vec![24],
        112 => {
            let mut out = intersect(&[6]);
            if has_24 {
                out.push(12);
            }
            if has_tube_14 {
                out.push(18);
            }
            if has_tube_21 {
                out.push(24);
            }
            out
        }
        146 => intersect(&[9, 12, 18, 24]),
        147 => intersect(&[12, 18, 24, 36]),
        151 if profile.family == EpsonFamily::L4_78b => vec![50],
        _ => vec![],
    }
}

pub(crate) fn media_evidence(code: u8, enabled: bool) -> &'static str {
    if !enabled {
        return "暂不支持打印该耗材";
    }
    match code {
        0 => "常规标签带",
        1 => super::options::TRANSFER_MIRROR_REASON,
        16 => "线缆自覆膜，关闭半切",
        17 => "文件夹对折索引带",
        82 | 112..=118 => "热缩管，关闭半切",
        84..=88 | 96..=98 | 151 => "模切标签，关闭半切",
        146 | 150 => super::options::SCISSORS_REASON,
        147 => super::options::MAGNETIC_CUT_REASON,
        149 => "优质纸质带，关闭半切",
        _ => "按连续标签带输出",
    }
}

/// Persistent device settings exposed on LW-Z5000 / LW-Z5010.
///
/// Channel verified on LW-Z5000 over Ethernet (2026-11-29).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceSetting {
    /// Half-cut depth setting (item `0x1011`), wire value `0..=6` (UI 1–7).
    HalfCutDepth,
    /// Auto power-off timer (item `0x1009`), wire value `0..=3`
    /// (Off / 5 min / 15 min / 60 min; exact wire-to-minutes mapping unverified on device).
    PowerOffTimer,
}

impl DeviceSetting {
    /// 16-bit item identifier transmitted little-endian in `f`, `CF;`, and `CR;` frames.
    pub const fn item_id(self) -> u16 {
        match self {
            Self::HalfCutDepth => 0x1011,
            Self::PowerOffTimer => 0x1009,
        }
    }

    /// Inclusive maximum wire value accepted for this setting.
    pub const fn max_value(self) -> u8 {
        match self {
            Self::HalfCutDepth => 6,
            Self::PowerOffTimer => 3,
        }
    }

    /// Stable REST API field name.
    pub const fn key(self) -> &'static str {
        match self {
            Self::HalfCutDepth => "half_cut_depth",
            Self::PowerOffTimer => "power_off",
        }
    }

    /// Official Simplified Chinese setting label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::HalfCutDepth => "半切深度设定",
            Self::PowerOffTimer => "自动关机",
        }
    }
}

/// Encodes the 8-byte read request frame `f` (`0x66`) for a device setting.
///
/// Format: `1B 7B 05 66 {item_lo} {item_hi} {checksum} 7D`.
/// - `HalfCutDepth` (`0x1011`): `1B 7B 05 66 11 10 87 7D`
/// - `PowerOffTimer` (`0x1009`): `1B 7B 05 66 09 10 7F 7D`
///
/// Verified on LW-Z5000 over Ethernet (2026-11-29).
pub fn encode_setting_read(setting: DeviceSetting) -> [u8; 8] {
    let [lo, hi] = setting.item_id().to_le_bytes();
    let checksum = b'f'.wrapping_add(lo).wrapping_add(hi);
    [0x1b, b'{', 0x05, b'f', lo, hi, checksum, b'}']
}

/// Encodes the 12-byte `CF;` write record that follows [`DEVICE_SETTING_WRITE_PREFIX`].
///
/// Format: `43 46 3B 07 00 3B {item_lo} {item_hi} 3B {value} 3B {checksum}`.
/// `checksum` is the low 8 bits of the sum of the 6 bytes starting at the 6th byte `3B`
/// (indices `5..11`: `[0x3B, item_lo, item_hi, 0x3B, value, 0x3B]`).
///
/// Verified on LW-Z5000 over Ethernet (2026-11-29).
pub fn encode_setting_write_record(setting: DeviceSetting, value: u8) -> Result<[u8; 12]> {
    let max = setting.max_value();
    ensure!(value <= max, "{}须在 0 到 {max} 之间", setting.label());
    let [lo, hi] = setting.item_id().to_le_bytes();
    let mut record = [
        b'C', b'F', b';', 0x07, 0x00, b';', lo, hi, b';', value, b';', 0,
    ];
    record[11] = record_checksum(&record[5..11]);
    Ok(record)
}

/// Decodes and validates a 12-byte `CF;` read response frame for a 1-byte device setting.
///
/// Format: `43 46 3B 07 00 3B {item_lo} {item_hi} 3B {value} 3B {checksum}`.
/// Verified on LW-Z5000 over Ethernet (2026-11-29):
/// `0x1011`: `43 46 3B 07 00 3B 11 10 3B 01 3B D3`;
/// `0x1009`: `43 46 3B 07 00 3B 09 10 3B 00 3B CA`.
pub fn decode_setting_read_reply(setting: DeviceSetting, frame: &[u8]) -> Result<u8> {
    ensure!(
        frame.len() >= 5 && &frame[..3] == b"CF;",
        "设备设置响应格式异常"
    );
    let declared_len = usize::from(u16::from_le_bytes([frame[3], frame[4]]));
    ensure!(declared_len == frame.len() - 5, "设备设置响应长度异常");
    ensure!(
        frame.len() == 12 && frame[5] == b';' && frame[8] == b';' && frame[10] == b';',
        "设备设置响应格式异常"
    );
    let expected_sum = record_checksum(&frame[5..11]);
    ensure!(frame[11] == expected_sum, "设备设置响应校验失败");
    let actual_id = u16::from_le_bytes([frame[6], frame[7]]);
    ensure!(actual_id == setting.item_id(), "设备设置响应项不匹配");
    let value = frame[9];
    ensure!(
        value <= setting.max_value(),
        "设备返回的{}超出范围",
        setting.label()
    );
    Ok(value)
}

/// Decodes and validates a 13-byte `CR;` write response frame.
///
/// Format: `43 52 3B 08 00 3B {item_lo} {item_hi} 3B {res_lo} {res_hi} 3B {checksum}`.
/// Result code `0` indicates success.
/// Verified on LW-Z5000 over Ethernet (2026-11-29):
/// `0x1011`: `43 52 3B 08 00 3B 11 10 3B 00 00 3B D2`;
/// `0x1009`: `43 52 3B 08 00 3B 09 10 3B 00 00 3B CA`.
pub fn decode_setting_write_reply(setting: DeviceSetting, frame: &[u8]) -> Result<()> {
    ensure!(
        frame.len() >= 5 && &frame[..3] == b"CR;",
        "设备设置响应格式异常"
    );
    let declared_len = usize::from(u16::from_le_bytes([frame[3], frame[4]]));
    ensure!(declared_len == frame.len() - 5, "设备设置响应长度异常");
    ensure!(
        frame.len() == 13 && frame[5] == b';' && frame[8] == b';' && frame[11] == b';',
        "设备设置响应格式异常"
    );
    let expected_sum = record_checksum(&frame[5..12]);
    ensure!(frame[12] == expected_sum, "设备设置响应校验失败");
    let actual_id = u16::from_le_bytes([frame[6], frame[7]]);
    ensure!(actual_id == setting.item_id(), "设备设置响应项不匹配");
    let result_code = u16::from_le_bytes([frame[9], frame[10]]);
    ensure!(result_code == 0, "设备拒绝写入{}", setting.label());
    Ok(())
}

fn record_checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn die_cut_alignment_matches_driver_frames_and_bounds() {
        assert_eq!(
            encode_die_cut_alignment(0, 0).unwrap(),
            [0x1b, 0x7b, 0x05, 0x6c, 0x05, 0x05, 0x76, 0x7d]
        );
        assert_eq!(
            encode_die_cut_alignment(-5, -5).unwrap(),
            [0x1b, 0x7b, 0x05, 0x6c, 0x00, 0x00, 0x6c, 0x7d]
        );
        assert_eq!(
            encode_die_cut_alignment(5, 5).unwrap(),
            [0x1b, 0x7b, 0x05, 0x6c, 0x0a, 0x0a, 0x80, 0x7d]
        );
        assert_eq!(
            encode_die_cut_alignment(-2, 3).unwrap(),
            [0x1b, 0x7b, 0x05, 0x6c, 0x03, 0x08, 0x77, 0x7d]
        );
        for (width, length) in [(-6, 0), (6, 0), (0, -6), (0, 6)] {
            assert!(encode_die_cut_alignment(width, length).is_err());
        }
    }

    #[test]
    fn device_setting_session_read_and_write_frames_match_real_lw_z5000_bytes() {
        assert_eq!(
            DEVICE_SETTING_SESSION_START,
            [0x1b, 0x7b, 0x04, 0x55, 0x01, 0x56, 0x7d]
        );
        assert_eq!(
            DEVICE_SETTING_SESSION_END,
            [0x1b, 0x7b, 0x04, 0x55, 0x00, 0x55, 0x7d]
        );
        assert_eq!(
            encode_setting_read(DeviceSetting::HalfCutDepth),
            [0x1b, 0x7b, 0x05, 0x66, 0x11, 0x10, 0x87, 0x7d]
        );
        assert_eq!(
            encode_setting_read(DeviceSetting::PowerOffTimer),
            [0x1b, 0x7b, 0x05, 0x66, 0x09, 0x10, 0x7f, 0x7d]
        );
        assert_eq!(
            DEVICE_SETTING_WRITE_PREFIX,
            [0x1b, 0x7b, 0x03, 0x77, 0x77, 0x7d]
        );
    }

    #[test]
    fn device_setting_write_records_match_layout_checksum_and_bounds() {
        // Half-cut depth 0x1011, values 0..=6: sum([3B, 11, 10, 3B, val, 3B]) = 0xD2 + val.
        assert_eq!(
            encode_setting_write_record(DeviceSetting::HalfCutDepth, 0).unwrap(),
            [
                0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x00, 0x3b, 0xd2
            ]
        );
        assert_eq!(
            encode_setting_write_record(DeviceSetting::HalfCutDepth, 1).unwrap(),
            [
                0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x01, 0x3b, 0xd3
            ]
        );
        assert_eq!(
            encode_setting_write_record(DeviceSetting::HalfCutDepth, 6).unwrap(),
            [
                0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x06, 0x3b, 0xd8
            ]
        );
        assert!(encode_setting_write_record(DeviceSetting::HalfCutDepth, 7).is_err());

        // Auto power-off 0x1009, values 0..=3: sum([3B, 09, 10, 3B, val, 3B]) = 0xCA + val.
        assert_eq!(
            encode_setting_write_record(DeviceSetting::PowerOffTimer, 0).unwrap(),
            [
                0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x09, 0x10, 0x3b, 0x00, 0x3b, 0xca
            ]
        );
        assert_eq!(
            encode_setting_write_record(DeviceSetting::PowerOffTimer, 3).unwrap(),
            [
                0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x09, 0x10, 0x3b, 0x03, 0x3b, 0xcd
            ]
        );
        assert!(encode_setting_write_record(DeviceSetting::PowerOffTimer, 4).is_err());
    }

    #[test]
    fn setting_replies_decode_real_lw_z5000_bytes_and_reject_corruption() {
        // Real LW-Z5000 read replies (2026-11-29).
        let hcd = [
            0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x01, 0x3b, 0xd3,
        ];
        let po = [
            0x43, 0x46, 0x3b, 0x07, 0x00, 0x3b, 0x09, 0x10, 0x3b, 0x00, 0x3b, 0xca,
        ];
        assert_eq!(
            decode_setting_read_reply(DeviceSetting::HalfCutDepth, &hcd).unwrap(),
            1
        );
        assert_eq!(
            decode_setting_read_reply(DeviceSetting::PowerOffTimer, &po).unwrap(),
            0
        );
        // Mismatched item id.
        assert!(
            decode_setting_read_reply(DeviceSetting::HalfCutDepth, &po)
                .unwrap_err()
                .to_string()
                .contains("响应项不匹配")
        );
        // Bad checksum.
        let mut bad_sum = hcd;
        bad_sum[11] ^= 1;
        assert!(
            decode_setting_read_reply(DeviceSetting::HalfCutDepth, &bad_sum)
                .unwrap_err()
                .to_string()
                .contains("校验失败")
        );
        // Out-of-range value with valid checksum.
        let mut bad_val = hcd;
        bad_val[9] = 7;
        bad_val[11] = record_checksum(&bad_val[5..11]);
        assert!(decode_setting_read_reply(DeviceSetting::HalfCutDepth, &bad_val).is_err());

        // Real LW-Z5000 write replies (2026-11-29).
        let cr_hcd = [
            0x43, 0x52, 0x3b, 0x08, 0x00, 0x3b, 0x11, 0x10, 0x3b, 0x00, 0x00, 0x3b, 0xd2,
        ];
        let cr_po = [
            0x43, 0x52, 0x3b, 0x08, 0x00, 0x3b, 0x09, 0x10, 0x3b, 0x00, 0x00, 0x3b, 0xca,
        ];
        decode_setting_write_reply(DeviceSetting::HalfCutDepth, &cr_hcd).unwrap();
        decode_setting_write_reply(DeviceSetting::PowerOffTimer, &cr_po).unwrap();

        // Nonzero result code with valid checksum.
        let mut cr_fail = cr_hcd;
        cr_fail[9] = 0x02;
        cr_fail[12] = record_checksum(&cr_fail[5..12]);
        assert!(
            decode_setting_write_reply(DeviceSetting::HalfCutDepth, &cr_fail)
                .unwrap_err()
                .to_string()
                .contains("拒绝写入")
        );
        // Mismatched item id on CR;.
        assert!(
            decode_setting_write_reply(DeviceSetting::HalfCutDepth, &cr_po)
                .unwrap_err()
                .to_string()
                .contains("响应项不匹配")
        );
        // Bad checksum on CR;.
        let mut cr_bad_sum = cr_hcd;
        cr_bad_sum[12] ^= 0xff;
        assert!(
            decode_setting_write_reply(DeviceSetting::HalfCutDepth, &cr_bad_sum)
                .unwrap_err()
                .to_string()
                .contains("校验失败")
        );
    }

    #[test]
    fn bluetooth_inband_soft_reset_omits_normal_print_and_power_off_cancel() {
        assert_eq!(INBAND_SOFT_RESET, [0x1b, 0x7b, 0x03, 0x21, 0x21, 0x7d]);
        assert_eq!(
            bluetooth_inband_reset_frame(BluetoothResetContext::NormalPrint),
            None
        );
        assert_eq!(
            bluetooth_inband_reset_frame(BluetoothResetContext::CancelOrFaultRecovery {
                error_code: 0x23,
            }),
            None
        );
        for error_code in [0x01, 0x20, 0x21, 0x30] {
            assert_eq!(
                bluetooth_inband_reset_frame(BluetoothResetContext::CancelOrFaultRecovery {
                    error_code,
                }),
                Some(&INBAND_SOFT_RESET)
            );
        }
    }
}
