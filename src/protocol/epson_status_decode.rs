//! Pure connection-independent status decoders for all documented Epson LabelWorks status layouts.
//!
//! Supported layouts:
//! - 20-byte and 78-byte binary (`parse_status_20_78`)
//! - 8-byte binary USB (`parse_status_8b`, including bitmask error translation)
//! - 64-byte ASCII `@BDC ST` Bluetooth Classic (`parse_status_ascii_bdc_st`)
//! - 22-byte binary BLE/USB (`parse_status_22b`, where `ER2` is at offset 3, `TW` at 6, `TR` at 7,
//!   and `TO`/`TS` share byte 8)
//! - `@BDC ST2` framed binary (`bdc_st2_frame_len` + `parse_status_bdc_st2`, framing dynamically by
//!   the 2-byte LE declared length: 36B BLE -> 22B and 92B/91B BT2 -> 78B)
//! - 12-byte binary wide-format Pro100 (`parse_status_12b`, including bitmask error translation)
use super::{EpsonStatus, media_name, profile, status, width_mm};
use crate::models::EpsonStatusLayout;
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

fn base_warnings(
    st: u8,
    er: u8,
    tw: u8,
    tr: u8,
    wa: u8,
    is_big_roll: bool,
    nonzero_reserved: bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if width_mm(tw).is_none() {
        eprintln!("epson unknown TW width code: 0x{tw:02X} ({tw})");
        warnings.push("未识别带宽".to_owned());
    }
    if media_name(tr).is_none() {
        eprintln!("epson unknown TR media type code: 0x{tr:02X} ({tr})");
        warnings.push("未识别耗材".to_owned());
    }
    if !status::is_known_st(st) {
        eprintln!("epson unknown ST status code: 0x{st:02X} ({st})");
        warnings.push("未知状态".to_owned());
    }
    if nonzero_reserved {
        warnings.push("设备状态异常".to_owned());
    }
    if is_big_roll {
        warnings.push("当前为大卷耗材，暂不支持打印".to_owned());
    }
    if er != 0 {
        if let Some(rule) = status::lookup_er(er) {
            warnings.push(rule.label.to_owned());
        } else {
            eprintln!("epson unknown ER error code: 0x{er:02X} ({er})");
            warnings.push("设备故障".to_owned());
        }
    }
    if wa != 0 {
        eprintln!("epson warning WA code: 0x{wa:02X} ({wa})");
        warnings.push("设备告警".to_owned());
    }
    warnings
}

/// Decodes a 20-byte or 78-byte binary status frame.
pub fn parse_status_20_78(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    ensure!(
        matches!(
            p.status_layout,
            EpsonStatusLayout::Binary20 | EpsonStatusLayout::Binary78
        ),
        "设备状态数据无效"
    );
    let expected = usize::from(p.status_length);
    ensure!(
        matches!(expected, 20 | 78) && data.len() == expected && usize::from(data[0]) == expected,
        "设备状态数据无效"
    );
    let read = |index: usize, size: usize| {
        data.get(index..index + size)
            .map(|bytes| bytes.iter().fold(0, |value, b| value << 8 | u32::from(*b)))
    };
    let byte = |index| read(index, 1).unwrap_or(0) as u8;
    let mut raw_fields = BTreeMap::new();
    for (key, index, size) in [
        ("ST", 1, 1),
        ("ER", 2, 1),
        ("TW", 3, 1),
        ("TR", 4, 1),
        ("EI", 5, 1),
        ("TO", 8, 1),
        ("IR", 9, 1),
        ("RR", 10, 1),
        ("EJ", 11, 1),
        ("PP", 12, 2),
        ("ER2", 14, 1),
        ("EI2", 15, 1),
        ("EJ2", 16, 1),
        ("TC", 17, 1),
        ("RC", 18, 1),
        ("JI", 19, 1),
        ("TS", 20, 1),
        ("T8S", 21, 1),
        ("T8O", 22, 1),
        ("T8T", 23, 1),
        ("T8B", 24, 1),
        ("RB", 25, 4),
        ("WA", 29, 1),
        ("PPN", 30, 2),
        ("TWS", 32, 1),
        ("BR", 33, 1),
        ("BTLM", 34, 4),
        ("BTLI", 38, 4),
        ("BTUL", 42, 4),
        ("BLT", 46, 2),
        ("BLC", 48, 2),
        ("BTR", 50, 4),
        ("BRR", 54, 4),
        ("BTW", 58, 1),
        ("BTK", 59, 2),
        ("BPS", 61, 1),
        ("BO", 62, 1),
        ("BPD", 63, 1),
        ("BHD", 64, 1),
        ("RES3", 65, 1),
    ] {
        if let Some(value) = read(index, size) {
            raw_fields.insert(key.to_owned(), value);
        }
    }
    let is_big_roll = byte(33) != 0;
    let warning_code = byte(29);
    let nonzero_reserved = [6, 7, 65].into_iter().any(|index| byte(index) != 0);
    let mut decoded = EpsonStatus {
        model: model.to_owned(),
        media_width_mm: width_mm(data[3]),
        media_width_code: data[3],
        media_type: data[4],
        media_type_name: media_name(data[4]).unwrap_or("Unknown").to_owned(),
        status: data[1],
        error: data[2],
        error_remain: data[14],
        completed_pages: read(12, 2).unwrap_or(0) as u16,
        printing_page: read(30, 2).unwrap_or(0) as u16,
        job_id: data[19],
        tape_color: data[17],
        ribbon_color: data[18],
        is_big_roll,
        receive_buffer_bytes: read(25, 4).unwrap_or(0),
        warning_code,
        raw_fields,
        warnings: Vec::new(),
    };
    let unsupported_big_roll = super::options::is_unsupported_big_roll(&decoded);
    decoded.warnings = base_warnings(
        data[1],
        data[2],
        data[3],
        data[4],
        warning_code,
        unsupported_big_roll,
        nonzero_reserved,
    );
    Ok(decoded)
}

/// Translates the low error-flag byte (`[5]`, `EI`) shared by 8-byte and 12-byte USB status frames
/// into standard LW-Print error codes (per official desktop driver behavior) when `ER` is nonzero.
fn translate_usb_error_flags_lo(tw: u8, flags_lo: u8) -> Option<u8> {
    if flags_lo & 0x02 != 0 {
        return Some(0x01); // CutterError
    }
    if flags_lo & 0x80 != 0 {
        return Some(0x21); // CoverOpen
    }
    if tw == 0 {
        return Some(0x06); // NoTapeCartridge
    }
    if flags_lo & 0x20 != 0 {
        return Some(0x23); // PowerOffCancel
    }
    if flags_lo & 0x10 != 0 {
        return Some(0x20); // PrinterCancel
    }
    if flags_lo & 0x08 != 0 {
        return Some(0x22); // LowVoltage
    }
    if flags_lo & 0x01 != 0 {
        return Some(0x30); // TapeFeedError
    }
    if flags_lo & 0x04 != 0 {
        return Some(0x15); // HeadOverheated
    }
    None
}

fn translate_8b_error(raw_er: u8, tw: u8, ei: u8) -> u8 {
    if raw_er == 0 {
        return 0;
    }
    translate_usb_error_flags_lo(tw, ei).unwrap_or(raw_er)
}

/// Decodes an 8-byte binary USB status frame (Command Level 1 USB models).
/// Layout: `[0]=0x08, [1]=ST, [2]=ER, [3]=TW, [4]=TR, [5]=EI, [6..7]=reserved`.
/// When `ER` is nonzero, applies the official driver `EI` bitmask priority translation and records
/// the original wire value under `ER_RAW` if translated. Carries no `PP` page counter and no `TO`.
pub fn parse_status_8b(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    ensure!(
        p.status_layout == EpsonStatusLayout::Binary8 && p.connections.usb,
        "设备状态数据无效"
    );
    ensure!(data.len() == 8 && data[0] == 8, "设备状态数据无效");
    let st = data[1];
    let raw_er = data[2];
    let tw = data[3];
    let tr = data[4];
    let ei = data[5];
    let er = translate_8b_error(raw_er, tw, ei);
    let mut raw_fields = BTreeMap::new();
    for (key, value) in [("ST", st), ("ER", er), ("TW", tw), ("TR", tr), ("EI", ei)] {
        raw_fields.insert(key.to_owned(), u32::from(value));
    }
    if raw_er != er {
        raw_fields.insert("ER_RAW".to_owned(), u32::from(raw_er));
    }
    let warnings = base_warnings(st, er, tw, tr, 0, false, data[6] != 0 || data[7] != 0);
    Ok(EpsonStatus {
        model: model.to_owned(),
        media_width_mm: width_mm(tw),
        media_width_code: tw,
        media_type: tr,
        media_type_name: media_name(tr).unwrap_or("Unknown").to_owned(),
        status: st,
        error: er,
        error_remain: 0,
        completed_pages: 0,
        printing_page: 0,
        job_id: 0,
        tape_color: 0,
        ribbon_color: 0,
        is_big_roll: false,
        receive_buffer_bytes: 0,
        warning_code: 0,
        raw_fields,
        warnings,
    })
}

/// Decodes a 64-byte ASCII `@BDC ST` Bluetooth Classic status response (in-band `Q` command).
/// Format: fixed 64 bytes starting with `@BDC ST` and terminated by `0xFF` at index 63.
/// Carries no `PP` page counter and no separate retained-error (`ER2`) byte.
pub fn parse_status_ascii_bdc_st(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    ensure!(p.connections.bluetooth_classic, "设备状态数据无效");
    ensure!(
        data.len() == 64 && data.starts_with(b"@BDC ST") && data[63] == 0xff,
        "设备状态数据无效"
    );
    let body = &data[..63];
    let text = std::str::from_utf8(body).context("设备状态数据无效")?;
    ensure!(text.is_ascii(), "设备状态数据无效");

    let mut parsed: BTreeMap<&str, u8> = BTreeMap::new();
    // Parse semicolon / newline separated `KEY:XX` tokens (last occurrence wins, per official app).
    for segment in text.split([';', '\r', '\n']) {
        let token = segment.trim();
        let Some((key, hex)) = token.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let hex = hex.trim();
        if hex.len() == 2
            && matches!(
                key,
                "ST" | "ER"
                    | "TW"
                    | "TR"
                    | "EI"
                    | "TO"
                    | "IR"
                    | "RR"
                    | "EJ"
                    | "WR"
                    | "RV"
                    | "CT"
                    | "OP"
            )
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            parsed.insert(key, val);
        }
    }
    let st = *parsed.get("ST").context("设备状态数据无效")?;
    let er = *parsed.get("ER").context("设备状态数据无效")?;
    let tw = *parsed.get("TW").context("设备状态数据无效")?;
    let tr = *parsed.get("TR").context("设备状态数据无效")?;

    let mut raw_fields = BTreeMap::new();
    for (&key, &val) in &parsed {
        raw_fields.insert(key.to_owned(), u32::from(val));
    }

    let warnings = base_warnings(st, er, tw, tr, 0, false, false);
    Ok(EpsonStatus {
        model: model.to_owned(),
        media_width_mm: width_mm(tw),
        media_width_code: tw,
        media_type: tr,
        media_type_name: media_name(tr).unwrap_or("Unknown").to_owned(),
        status: st,
        error: er,
        error_remain: 0,
        completed_pages: 0,
        printing_page: 0,
        job_id: 0,
        tape_color: 0,
        ribbon_color: 0,
        is_big_roll: false,
        receive_buffer_bytes: 0,
        warning_code: 0,
        raw_fields,
        warnings,
    })
}

/// Decodes a 22-byte binary status payload (Command Level 5 BLE / USB models: `LW-C630`,
/// `LW-Z730`, `LW-C650`).
///
/// Field offsets differ from the 20/78-byte layout (per official driver and mobile SDK behavior):
/// `[0]=0x16(22), [1]=ST, [2]=ER, [3]=ER2 (retained error), [4]=EI2, [5]=EJ2, [6]=TW, [7]=TR,
/// [8]=packed TO/TS (`TS = byte & 0x3F`, `TO = (byte & 0xC0) << 1`), [9]=T8S, [10]=T8O, [11]=T8T,
/// [12..13]=PP(u16 BE), [14..17]=RB(u32 BE), [18]=WA, [19]=VER, [20..21]=RES(u16 BE)`.
pub fn parse_status_22b(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    ensure!(
        p.status_layout == EpsonStatusLayout::Binary22,
        "设备状态数据无效"
    );
    ensure!(data.len() == 22 && data[0] == 22, "设备状态数据无效");
    let er = data[2];
    let er2 = data[3];
    let ts = data[8] & 0x3f;
    let to = (data[8] & 0xc0).wrapping_shl(1);
    let pp = u16::from_be_bytes([data[12], data[13]]);
    let rb = u32::from_be_bytes([data[14], data[15], data[16], data[17]]);
    let res = u16::from_be_bytes([data[20], data[21]]);
    let mut raw_fields = BTreeMap::new();
    for (key, value) in [
        ("ST", u32::from(data[1])),
        ("ER", u32::from(er)),
        ("ER2", u32::from(er2)),
        ("EI2", u32::from(data[4])),
        ("EJ2", u32::from(data[5])),
        ("TW", u32::from(data[6])),
        ("TR", u32::from(data[7])),
        ("TO", u32::from(to)),
        ("TS", u32::from(ts)),
        ("T8S", u32::from(data[9])),
        ("T8O", u32::from(data[10])),
        ("T8T", u32::from(data[11])),
        ("PP", u32::from(pp)),
        ("RB", rb),
        ("WA", u32::from(data[18])),
        ("VER", u32::from(data[19])),
        ("RES", u32::from(res)),
    ] {
        raw_fields.insert(key.to_owned(), value);
    }
    let mut decoded = EpsonStatus {
        model: model.to_owned(),
        media_width_mm: width_mm(data[6]),
        media_width_code: data[6],
        media_type: data[7],
        media_type_name: media_name(data[7]).unwrap_or("Unknown").to_owned(),
        status: data[1],
        error: er,
        error_remain: er2,
        completed_pages: pp,
        printing_page: 0,
        job_id: 0,
        tape_color: 0,
        ribbon_color: 0,
        is_big_roll: false,
        receive_buffer_bytes: rb,
        warning_code: data[18],
        raw_fields,
        warnings: Vec::new(),
    };
    let unsupported_big_roll = super::options::is_unsupported_big_roll(&decoded);
    decoded.warnings = base_warnings(
        data[1],
        er,
        data[6],
        data[7],
        data[18],
        unsupported_big_roll,
        false,
    );
    Ok(decoded)
}

/// Computes the expected total wire length (`12 + declared_len`) of a `@BDC ST2\r\n` status frame
/// from its 12-byte header (`"@BDC ST2\r\n"` + 2-byte little-endian body length).
/// Local agents should frame incoming BT2/BLE status streams dynamically using this length rather
/// than hardcoding 91 or 92 bytes.
pub fn bdc_st2_frame_len(prefix: &[u8]) -> Result<usize> {
    ensure!(
        prefix.len() >= 12 && prefix.starts_with(b"@BDC ST2\r\n"),
        "设备状态数据无效"
    );
    let declared = usize::from(u16::from_le_bytes([prefix[10], prefix[11]]));
    ensure!(declared >= 2, "设备状态数据无效");
    Ok(12 + declared)
}

/// Unwraps a `@BDC ST2\r\n` framed binary response from in-band `I` status queries using the
/// 2-byte little-endian declared length field (`12 + declared == data.len()`):
/// - 36-byte BLE frame (`declared = 24`: 1B lead + 22B payload + 1B trailer) for BLE models
/// - 92-byte BT2 frame (`declared = 80`: 1B lead + 78B payload + 1B trailer; or 91B with
///   `declared = 79` when the 1B trailer is omitted) for Command Level 5 BT Classic models
pub fn parse_status_bdc_st2(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    let expected_total = bdc_st2_frame_len(data)?;
    ensure!(data.len() == expected_total, "设备状态数据无效");
    let body = &data[12..];
    let payload_len = usize::from(body[1]);
    let payload_end = 1 + payload_len;
    ensure!(
        body.len() == payload_end || body.len() == payload_end + 1,
        "设备状态数据无效"
    );
    let payload = &body[1..payload_end];
    match (p.status_layout, payload_len) {
        (EpsonStatusLayout::Binary22, 22) if p.connections.ble && body.len() == 24 => {
            parse_status_22b(model, payload)
        }
        (EpsonStatusLayout::Binary78, 78)
            if p.connections.bluetooth_classic && p.command_level == 5 =>
        {
            parse_status_20_78(model, payload)
        }
        _ => bail!("设备状态数据无效"),
    }
}

/// Translates Pro100 12-byte status error flag bytes (`[5]` and `[11]`) into standard LW-Print
/// error codes when byte `[2]` (`ER`) is nonzero (per official desktop driver behavior).
fn translate_pro100_error(raw_er: u8, tw: u8, flags_lo: u8, flags_hi: u8) -> u8 {
    if raw_er == 0 {
        return 0;
    }
    if let Some(code) = translate_usb_error_flags_lo(tw, flags_lo) {
        return code;
    }
    if flags_hi & 0x10 != 0 {
        return 0x44; // TemperatureError
    }
    if flags_hi & 0x08 != 0 {
        return 0x45; // InsufficientParameters
    }
    if flags_hi & 0x40 != 0 {
        return 0x42; // TapeEnd
    }
    if flags_hi & 0x80 != 0 {
        return 0x40; // InkRibbonSlack
    }
    if flags_hi & 0x20 != 0 {
        return 0x43; // CutLabelError
    }
    raw_er
}

/// Decodes a 12-byte binary Pro100 / PEARLabel 400iXL USB status frame.
/// Layout: `[0]=0x0C(12), [1]=ST, [2]=ER, [3]=TW, [4]=TR, [5]=EI/error flags,
/// [6..7]=reserved, [8]=PRO_OPT (bit 0x80 = pre-cut label), [9]=IR, [10]=reserved,
/// [11]=extended error flags`.
/// Carries no `PP` page counter and no standard `TO` width-confirmation byte.
pub fn parse_status_12b(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    ensure!(
        p.status_layout == EpsonStatusLayout::Binary12,
        "设备状态数据无效"
    );
    ensure!(data.len() == 12 && data[0] == 12, "设备状态数据无效");
    let st = data[1];
    let raw_er = data[2];
    let tw = data[3];
    let tr = data[4];
    let flags_lo = data[5];
    let pro_opt = data[8];
    let ir = data[9];
    let flags_hi = data[11];
    let er = translate_pro100_error(raw_er, tw, flags_lo, flags_hi);

    let mut raw_fields = BTreeMap::new();
    for (key, value) in [
        ("ST", st),
        ("ER", er),
        ("TW", tw),
        ("TR", tr),
        ("EI", flags_lo),
        ("PRO_OPT", pro_opt),
        ("IR", ir),
        ("ER_EX", flags_hi),
    ] {
        raw_fields.insert(key.to_owned(), u32::from(value));
    }
    if raw_er != er {
        raw_fields.insert("ER_RAW".to_owned(), u32::from(raw_er));
    }
    let nonzero_reserved = data[6] != 0 || data[7] != 0 || data[10] != 0;
    let warnings = base_warnings(st, er, tw, tr, 0, false, nonzero_reserved);
    Ok(EpsonStatus {
        model: model.to_owned(),
        media_width_mm: width_mm(tw),
        media_width_code: tw,
        media_type: tr,
        media_type_name: media_name(tr).unwrap_or("Unknown").to_owned(),
        status: st,
        error: er,
        error_remain: 0,
        completed_pages: 0,
        printing_page: 0,
        job_id: 0,
        tape_color: 0,
        ribbon_color: 0,
        is_big_roll: false,
        receive_buffer_bytes: 0,
        warning_code: 0,
        raw_fields,
        warnings,
    })
}

/// Dispatches raw status bytes strictly according to `model`'s declared status layout and
/// supported physical connections, rejecting cross-model or cross-transport frames.
pub fn parse_status_for_model(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    let p = profile(model)?;
    match p.status_layout {
        EpsonStatusLayout::Binary78 => {
            if p.connections.bluetooth_classic && p.command_level == 5 {
                if data.starts_with(b"@BDC ST2\r\n") {
                    return parse_status_bdc_st2(model, data);
                }
                if data.starts_with(b"@BDC ST") {
                    return parse_status_ascii_bdc_st(model, data);
                }
            }
            parse_status_20_78(model, data)
        }
        EpsonStatusLayout::Binary20 => parse_status_20_78(model, data),
        EpsonStatusLayout::Binary22 => {
            if p.connections.ble && data.starts_with(b"@BDC ST2\r\n") {
                parse_status_bdc_st2(model, data)
            } else {
                parse_status_22b(model, data)
            }
        }
        EpsonStatusLayout::Binary12 => parse_status_12b(model, data),
        EpsonStatusLayout::Binary8 => {
            if p.connections.bluetooth_classic && data.starts_with(b"@BDC ST") {
                parse_status_ascii_bdc_st(model, data)
            } else {
                parse_status_8b(model, data)
            }
        }
        EpsonStatusLayout::AsciiBdcSt => parse_status_ascii_bdc_st(model, data),
    }
}

#[cfg(test)]
#[path = "epson_status_decode_tests.rs"]
mod tests;
