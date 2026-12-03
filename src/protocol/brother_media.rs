//! Media facts of the PT-P900 series (PT-P900W, PT-P950NW) from Raster Reference 1.02, printed pp.24–31.
//! A known status code is evidence of its meaning, not hardware calibration.
use super::{BrotherStatus, options};
use crate::models;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

#[path = "../media_brother_web.rs"]
mod web;
pub use web::web_status;

pub fn media_name(code: u8) -> Option<&'static str> {
    match code {
        0x00 => Some("未装标签带"),
        0x01 => Some("覆膜带"),
        0x03 => Some("非覆膜带"),
        0x04 => Some("布带"),
        0x09 => Some("HG 标签带"),
        0x11 => Some("热缩管 2:1"),
        0x12 => Some("PVC 套管"),
        0x13 => Some("FLe 模切旗帜"),
        0x14 => Some("柔性标识带"),
        0x15 => Some("缎带"),
        0x16 => Some("自覆膜带"),
        0x17 => Some("热缩管 3:1"),
        0xff => Some("不兼容标签带"),
        _ => None,
    }
}

pub fn tape_color_name(code: u8) -> Option<&'static str> {
    match code {
        0x01 => Some("白色"),
        0x02 => Some("其他"),
        0x03 => Some("透明"),
        0x04 => Some("红色"),
        0x05 => Some("蓝色"),
        0x06 => Some("黄色"),
        0x07 => Some("绿色"),
        0x08 => Some("黑色"),
        0x09 => Some("透明（白字）"),
        0x20 => Some("哑光白"),
        0x21 => Some("哑光透明"),
        0x22 => Some("哑光银"),
        0x23 => Some("缎面金"),
        0x24 => Some("缎面银"),
        0x30 => Some("蓝色（D）"),
        0x31 => Some("红色（D）"),
        0x40 => Some("荧光橙"),
        0x41 => Some("荧光黄"),
        0x50 => Some("莓果粉（S）"),
        0x51 => Some("浅灰（S）"),
        0x52 => Some("青柠绿（S）"),
        0x60 => Some("黄色（F）"),
        0x61 => Some("粉色（F）"),
        0x62 => Some("蓝色（F）"),
        0x70 => Some("白色（热缩管）"),
        0x71 => Some("其他（热缩管）"),
        0x80 => Some("白色（自覆膜）"),
        0x90 => Some("白色（柔性）"),
        0x91 => Some("黄色（柔性）"),
        0xf0 => Some("清洁带"),
        0xf1 => Some("模板带"),
        0xff => Some("不兼容"),
        _ => None,
    }
}

pub fn text_color_name(code: u8) -> Option<&'static str> {
    match code {
        0x01 => Some("白色"),
        0x02 => Some("其他"),
        0x04 => Some("红色"),
        0x05 => Some("蓝色"),
        0x08 => Some("黑色"),
        0x0a => Some("金色"),
        0x62 => Some("蓝色（F）"),
        0xf0 => Some("清洁带"),
        0xf1 => Some("模板带"),
        0xff => Some("不兼容"),
        _ => None,
    }
}

/// A physical width is interpreted with the media type; never just cast byte 10.
pub fn physical_size(kind: u8, width: u8, length: u8) -> (Option<f64>, Option<f64>, Option<bool>) {
    if kind == 0x13 {
        return if (width, length) == (0x15, 0x2d) {
            (Some(21.0), Some(45.0), Some(false))
        } else {
            (None, None, None)
        };
    }
    if length != 0 {
        return (None, None, None);
    }
    let value = match kind {
        // Raster Reference 1.02 p.26 documents these width codes for HS 2:1.
        0x11 => match width {
            6 => Some(5.8),
            9 => Some(8.8),
            12 => Some(11.7),
            18 => Some(17.7),
            24 => Some(23.6),
            _ => None,
        },
        // HS 3:1 status width codes: 5/9/11/21/31 (PT-P900) and 05h/09h/11h/21h (PT-E310BT/E510/E560BT
        // Raster Reference v1.00 p.34).
        0x17 => match width {
            5 => Some(5.2),
            9 => Some(9.0),
            11 | 0x11 => Some(11.2),
            21 | 0x21 => Some(21.0),
            31 => Some(31.0),
            _ => None,
        },
        // PVC industrial tube diameter codes (0.1 mm units: 2.5 to 6.5 mm).
        0x12 => options::pvc_tube_size(width).map(|size| f64::from(size.diameter_mm)),
        // Self-laminating cable tape (SL 24 / 36 mm).
        0x16 => match width {
            24 | 36 => Some(f64::from(width)),
            _ => None,
        },
        0x01 | 0x03 | 0x04 | 0x09 | 0x14 | 0x15 => match width {
            4 => Some(3.5),
            6 | 9 | 12 | 18 | 24 | 36 => Some(f64::from(width)),
            _ => None,
        },
        _ => None,
    };
    (value, None, value.map(|_| true))
}

/// Restrict native output to the already implemented continuous TZe contract.
/// Rejects non-printable cartridge colour codes (`0xF0` cleaning, `0xF1` stencil, `0xFF`
/// incompatible) with concise user-facing Chinese messages.
pub(crate) fn check_printable_color(status: &BrotherStatus) -> Result<()> {
    if status.tape_color == 0xf1 || status.text_color == 0xf1 {
        bail!("暂不支持模板带打印");
    }
    if status.tape_color == 0xf0 || status.text_color == 0xf0 {
        bail!("清洁带无法打印");
    }
    if status.tape_color == 0xff || status.text_color == 0xff {
        bail!("不兼容耗材无法打印");
    }
    Ok(())
}

/// Unknown color IDs are retained as unknown; known cleaning/stencil media are
/// rejected rather than treated as ordinary printable TZe tape.
pub fn validate_native_media(status: &BrotherStatus, requested_width: u8) -> Result<()> {
    let model = models::brother_by_status_codes(status.series_code, status.model_code)
        .context("设备型号不在支持列表中")?;
    let series = model.brother().map(|brother| brother.series);
    ensure!(
        series.and_then(|series| options::handling(series, status.media_type))
            == Some(options::Handling::Tape),
        "请选择对应的耗材类型"
    );
    ensure!(status.media_length_mm == 0, "不支持定长耗材");
    ensure!(
        series.is_some_and(|series| series.tape(requested_width).is_ok())
            && status.media_width_code == requested_width,
        "装载带宽与所选不符或不支持"
    );
    check_printable_color(status)?;
    Ok(())
}

fn byte(cap: &Value, name: &str) -> Option<u8> {
    cap[name].as_u64().and_then(|v| u8::try_from(v).ok())
}
fn model_name(series_code: u8, code: u8) -> Option<&'static str> {
    models::brother_by_status_codes(series_code, code).map(|model| model.name)
}

fn battery_name(series_code: u8, model: u8, value: u8) -> Option<&'static str> {
    let format = models::brother_by_status_codes(series_code, model)
        .and_then(|entry| entry.brother())
        .map(|brother| brother.series.battery_format)?;
    match format {
        models::BatteryFormat::None => None,
        models::BatteryFormat::P900AcCode4 => match value {
            0 => Some("满电"),
            1 => Some("约半电"),
            2 => Some("低电量"),
            3 => Some("需充电"),
            4 => Some("使用交流适配器"),
            255 => Some("未知"),
            _ => None,
        },
        models::BatteryFormat::P910bt => match value {
            0x20 => Some("满电，未连接适配器"),
            0x22 => Some("约半电，未连接适配器"),
            0x23 => Some("低电量，未连接适配器"),
            0x24 => Some("需充电，未连接适配器"),
            0x30 => Some("满电，已连接适配器"),
            0x32 => Some("约半电，已连接适配器"),
            0x33 => Some("低电量，已连接适配器"),
            0x34 => Some("需充电，已连接适配器"),
            0x37 => Some("未安装电池，已连接适配器"),
            _ => None,
        },
        models::BatteryFormat::E3e5 => match value {
            0x20 => Some("满电，未连接适配器"),
            0x21 => Some("高电量，未连接适配器"),
            0x22 => Some("约半电，未连接适配器"),
            0x23 => Some("低电量，未连接适配器"),
            0x24 => Some("需充电，未连接适配器"),
            0x30 => Some("满电，已连接适配器"),
            0x31 => Some("高电量，已连接适配器"),
            0x32 => Some("约半电，已连接适配器"),
            0x33 => Some("低电量，已连接适配器"),
            0x34 => Some("需充电，已连接适配器"),
            0x37 => Some("未安装电池，已连接适配器"),
            _ => None,
        },
    }
}

pub fn describe(cap: &Value, requested_width: Option<u8>) -> Value {
    let (kind, width, length) = (
        byte(cap, "media_type"),
        byte(cap, "media_width_code").or_else(|| byte(cap, "media_width_mm")),
        byte(cap, "media_length_mm"),
    );
    let size = match (kind, width, length) {
        (Some(k), Some(w), Some(l)) => physical_size(k, w, l),
        _ => (None, None, None),
    };
    let series_code = byte(cap, "series_code").unwrap_or(0x30);
    let model = byte(cap, "model_code");
    let tape = byte(cap, "tape_color");
    let text = byte(cap, "text_color");
    let issues = super::status::describe_errors_json(cap);
    let parsed_status = serde_json::from_value::<BrotherStatus>(cap.clone()).ok();
    let device_state = parsed_status.as_ref().map(super::status::evaluate);
    let listed = model.and_then(|code| models::brother_by_status_codes(series_code, code));
    let series = listed.and_then(|model| model.brother()).map(|b| b.series);
    let handled = series
        .zip(kind)
        .and_then(|(series, kind)| options::handling(series, kind));
    // The default flow prints plain continuous tape; other media need their dedicated strategy.
    let encoding_supported = handled == Some(options::Handling::Tape)
        && length == Some(0)
        && width.is_some_and(|v| series.is_some_and(|series| series.tape(v).is_ok()))
        && !matches!(tape, Some(0xf0 | 0xf1 | 0xff))
        && !matches!(text, Some(0xf0 | 0xf1 | 0xff));
    let print_ready = encoding_supported
        && device_state.as_ref().is_some_and(|state| !state.blocking)
        && requested_width.is_some()
        && requested_width == width;
    let mut warnings = Vec::new();
    match handled {
        Some(options::Handling::Scissors) => {
            warnings.push("该耗材禁用切刀，请用剪刀裁切");
        }
        Some(options::Handling::Tube) => {
            warnings.push("该耗材禁用切刀，请用剪刀裁切");
        }
        Some(options::Handling::Flag) => {
            warnings.push("FLe 模切旗帜仅支持标准模式和全切");
        }
        Some(options::Handling::SelfLaminating) => {
            if listed.is_some_and(|m| options::supports_self_laminating_model(m.name)) {
                warnings.push("自覆膜带请选对应类型，仅标准模式");
            } else {
                warnings.push("该机型不支持自覆膜带");
            }
        }
        Some(options::Handling::PvcTube) => {
            warnings.push("PVC 套管请选对应类型，不自动全切");
        }
        _ if matches!(kind, Some(0x11 | 0x17)) => {
            warnings.push("该机型不支持该热缩管");
        }
        _ if kind == Some(0x12) => {
            warnings.push("该机型不支持 PVC 套管");
        }
        _ if matches!(tape, Some(0xf1)) || matches!(text, Some(0xf1)) => {
            warnings.push("暂不支持模板带打印");
        }
        _ if !encoding_supported => {
            warnings.push("当前耗材不支持普通连续带打印");
        }
        _ => {}
    }
    if kind.and_then(media_name).is_none() || size.0.is_none() {
        warnings.push("耗材信息未完全识别");
    }
    let tube_bay = parsed_status
        .as_ref()
        .and_then(super::status::tube_bay_status)
        .map(|bay| {
            json!({
                "tube_present": bay.tube_present(),
                "ribbon_present": bay.ribbon_present(),
                "ribbon_depleted": bay.ribbon_depleted(),
                "ready": bay.ready_for_pvc(),
                "ink_color_code": bay.ink_color_code,
                "ink_color_name": text_color_name(bay.ink_color_code),
                "tube_code": bay.tube_code,
                "ribbon_code": bay.ribbon_code,
                "ribbon_level": bay.ribbon_level,
            })
        });
    let phase_number = cap["phase_number"]
        .as_u64()
        .and_then(|v| u16::try_from(v).ok());
    json!({"source":"brother_status","recognized":kind.and_then(media_name).is_some(),
        "model_code":model,"model_name":model.and_then(|code| model_name(series_code, code)),"media_type":kind,"media_name":kind.and_then(media_name),
        "media_width_code":width,"media_length_code":length,"width_mm":size.0,"length_mm":size.1,"continuous":size.2,
        "shrink_ratio":match kind {Some(0x11)=>Some(2),Some(0x17)=>Some(3),_=>None},
        "tape_color_code":tape,"tape_color_name":tape.and_then(tape_color_name),
        "text_color_code":text,"text_color_name":text.and_then(text_color_name),
        "battery_level_code":byte(cap,"battery_level"),"battery_status":model.zip(byte(cap,"battery_level")).and_then(|(m,b)|battery_name(series_code, m, b)),
        "phase_type":byte(cap,"phase_type"),"phase_number":cap["phase_number"],"notification_number":byte(cap,"notification_number"),
        "phase_name":byte(cap,"phase_type").zip(phase_number).and_then(|(k,n)|super::status::phase_name(k,n)),
        "notification_name":byte(cap,"notification_number").and_then(super::status::notification_name),
        "status_name":byte(cap,"state_type").and_then(super::status::status_type_name),
        "status_type":byte(cap,"state_type"),"mode_flags":byte(cap,"mode"),"errors":issues,
        "device_state":device_state,"tube_bay":tube_bay,
        "native_encoding_supported":encoding_supported,"native_print_allowed":print_ready,"hardware_calibrated":false,
        "sku":null,"pattern":null,"pattern_repeat_mm":null,"pattern_registration_supported":false,
        "configured_width_code":requested_width,"raw":cap,"warnings":warnings})
}

/// Media types the series documents and how far the platform prints on each.
pub fn compatibility_table(series: &models::Series) -> Value {
    use options::{Handling, handling};
    // Fabric, flexible ID, satin and FLe media are only documented where fabric and satin are.
    let mut codes: Vec<u8> = if series.hg_tape {
        vec![0x01, 0x03, 0x09]
    } else if series.fabric_and_satin {
        vec![0x01, 0x03, 0x04, 0x11, 0x13, 0x14, 0x15, 0x17]
    } else {
        vec![0x01, 0x03, 0x11, 0x17]
    };
    if options::supports_self_laminating_series(series) {
        codes.push(0x16);
    }
    if options::supports_pvc_tube_series(series) {
        codes.push(0x12);
    }
    let widths = series
        .tapes
        .iter()
        .map(|tape| models::width_mm("brother_raster", tape.0).to_string())
        .collect::<Vec<_>>()
        .join("/");
    let plain_tape_only =
        !series.fabric_and_satin && series.tubes.is_empty() && series.fle.is_none();
    let rows: Vec<Value> = codes.iter().map(|&code| {
        let handled = handling(series, code);
        let explicit = handled.is_some_and(|handled| handled != Handling::Tape);
        let no_cut = matches!(handled, Some(Handling::Scissors | Handling::Tube));
        let tube_sizes = |tubes: models::brother::Tubes| {
            tubes
                .sizes
                .iter()
                .map(|size| size.1.to_string())
                .collect::<Vec<_>>()
                .join("/")
        };
        json!({
        "media_type":code,"media_name":media_name(code),"documented_for_series":true,
        "native_encoding_enabled":handled == Some(Handling::Tape),"hardware_calibrated":false,
        "native_options_supported":handled.is_some(),
        "requires_explicit_media_type":explicit,
        "requires_special_tape_no_cut":no_cut,
        "geometry":match code {
            0x13 => match series.fle {
                Some(fle) => format!(
                    "FLe {}×{} mm，标准模式、每张全切",
                    fle.width_code, fle.length_mm
                ),
                None => "21×45 mm，该系列暂不支持".to_owned(),
            },
            0x11 => match series.tubes_for(0x11) {
                Some(tubes) => format!("HS 2:1 {} mm，标准模式、不切割", tube_sizes(tubes)),
                None => "该系列暂不支持热缩管 2:1".to_owned(),
            },
            0x17 => match series.tubes_for(0x17) {
                Some(tubes) => format!("HS 3:1 {} mm，标准模式、不切割", tube_sizes(tubes)),
                None => "该系列暂不支持热缩管 3:1".to_owned(),
            },
            0x04 => {
                if series.tape(18).is_ok() {
                    "布带 12/18 mm，标准模式、不切割".to_owned()
                } else {
                    "布带 12 mm，标准模式、不切割".to_owned()
                }
            }
            0x15 => {
                if series.tape(24).is_ok() {
                    "缎带 12/24 mm，标准模式、不切割".to_owned()
                } else {
                    "缎带 12 mm，标准模式、不切割".to_owned()
                }
            }
            0x16 => {
                if series.tape(36).is_ok() {
                    "自覆膜带 24/36 mm，标准模式".to_owned()
                } else {
                    "自覆膜带 24 mm，标准模式".to_owned()
                }
            }
            0x12 => "2.5–6.5 mm，标准模式可选半切".to_owned(),
            _ => format!("连续带 {widths} mm"),
        }
    })}).collect();
    let note = if series.hg_tape {
        "该系列支持 TZ 连续带和 HG 标签带"
    } else if options::supports_pvc_tube_series(series) {
        "支持连续带、热缩管、旗帜、自覆膜与套管"
    } else if plain_tape_only {
        "该系列仅支持普通连续带"
    } else {
        "该系列不支持 PVC 套管"
    };
    json!({"source": series.name, "items": rows, "note": note})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame() -> [u8; 32] {
        let mut f = [0; 32];
        f[..4].copy_from_slice(&[0x80, 0x20, 0x42, 0x30]);
        f[4] = 0x70;
        f[5] = 0x30;
        f[6] = 4;
        f[10] = 12;
        f[11] = 1;
        f[24] = 1;
        f[25] = 8;
        f
    }
    #[test]
    fn complete_status_preserves_offsets_and_color_codes() {
        let mut bytes = frame();
        bytes[15] = 0x40;
        bytes[20] = 1;
        bytes[21] = 2;
        bytes[22] = 3;
        let status = super::super::parse_status(&bytes).unwrap();
        assert_eq!(status.battery_level, 4);
        assert_eq!(status.phase_number, 258);
        assert_eq!(status.notification_number, 3);
        assert_eq!(status.mode, 0x40);
        assert_eq!(status.tape_color, 1);
        assert_eq!(status.text_color, 8);
        assert_eq!(status.raw_status_hex.len(), 64);
        let view = describe(&serde_json::to_value(status).unwrap(), Some(12));
        assert_eq!(view["tape_color_name"], "白色");
        assert_eq!(view["text_color_name"], "黑色");
        assert_eq!(view["battery_status"], "使用交流适配器");
        assert_eq!(view["native_print_allowed"], false);
    }
    #[test]
    fn width_code_requires_material_context_and_fixed_length_is_not_invented() {
        assert_eq!(physical_size(1, 4, 0), (Some(3.5), None, Some(true)));
        assert_eq!(physical_size(1, 12, 0), (Some(12.0), None, Some(true)));
        assert_eq!(physical_size(0x11, 12, 0), (Some(11.7), None, Some(true)));
        assert_eq!(physical_size(0x17, 24, 0), (None, None, None));
        assert_eq!(
            physical_size(0x13, 21, 45),
            (Some(21.0), Some(45.0), Some(false))
        );
        for tuple in [
            (0x77, 12, 0),
            (1, 13, 0),
            (1, 12, 40),
            (0x13, 21, 44),
            (0xff, 12, 0),
        ] {
            assert_eq!(physical_size(tuple.0, tuple.1, tuple.2), (None, None, None));
        }
    }
    #[test]
    fn native_media_remains_restricted_and_unknown_values_stay_unknown() {
        let status = super::super::parse_status(&frame()).unwrap();
        validate_native_media(&status, 12).unwrap();
        let value = describe(&serde_json::to_value(&status).unwrap(), Some(12));
        assert_eq!(value["native_print_allowed"], true);
        assert_eq!(value["hardware_calibrated"], false);
        assert!(validate_native_media(&status, 18).is_err());
        for (offset, value) in [
            (11, 0x11),
            (11, 0x13),
            (17, 45),
            (24, 0xf0),
            (25, 0xf1),
            (24, 0xff),
            (4, 0xfe),
        ] {
            let mut bytes = frame();
            bytes[offset] = value;
            assert!(
                validate_native_media(&super::super::parse_status(&bytes).unwrap(), 12).is_err()
            );
        }
        // Stencil tape (0xF1) returns a concise explicit rejection across validation & describe.
        let mut stencil_bytes = frame();
        stencil_bytes[24] = 0xf1;
        stencil_bytes[25] = 0xf1;
        let stencil = super::super::parse_status(&stencil_bytes).unwrap();
        assert_eq!(
            validate_native_media(&stencil, 12).unwrap_err().to_string(),
            "暂不支持模板带打印"
        );
        let stencil_desc = describe(&serde_json::to_value(&stencil).unwrap(), Some(12));
        assert_eq!(stencil_desc["native_print_allowed"], false);
        assert_eq!(stencil_desc["warnings"], json!(["暂不支持模板带打印"]));
        let mut bytes = frame();
        bytes[11] = 0x77;
        bytes[24] = 0x99;
        bytes[25] = 0x99;
        bytes[7] = 0x77;
        let value = describe(
            &serde_json::to_value(super::super::parse_status(&bytes).unwrap()).unwrap(),
            Some(12),
        );
        assert!(value["media_name"].is_null());
        assert!(value["width_mm"].is_null());
        assert!(value["tape_color_name"].is_null());
        assert_eq!(value["media_type"], 0x77);
        assert_eq!(value["errors"][0]["known"], false);
        assert_eq!(value["native_print_allowed"], false);
    }
    #[test]
    fn feed_phase_is_rejected_before_native_print_and_old_snapshot_is_conservative() {
        let mut bytes = frame();
        bytes[21] = 1;
        let status = super::super::parse_status(&bytes).unwrap();
        assert!(super::super::ready_for_native_print(&bytes, &status, 12).is_err());
        let old = json!({"media_type":1,"media_width_mm":12,"model_code":0x70});
        let result = describe(&old, Some(12));
        assert!(result["width_mm"].is_null());
        assert!(result["battery_status"].is_null());
        assert_eq!(result["native_print_allowed"], false);
    }
    #[test]
    fn web_fallback_is_read_only_width_evidence_and_does_not_leak_hidden_values() {
        let html = r#"<!DOCTYPE html><html><head><title>Brother PT-P950NW</title><script>var token='synthetic-private-fixture';</script></head><body><input type="hidden" value="synthetic-private-fixture"><dt>Device Status</dt><dd>READY</dd><dt>Emulation</dt><dd>P-touch Template</dd><dt>Media Status</dt><dd>Not Empty</dd><dt>Media Type</dt><dd>12mm(0.47&quot;)</dd></body></html>"#;
        let view = web_status(html, "PT-P950NW").unwrap();
        assert_eq!(view["source"], "brother_web");
        assert_eq!(view["width_mm"], 12.0);
        assert!(view["media_type"].is_null());
        assert!(view["text_color_code"].is_null());
        assert_eq!(view["native_print_allowed"], false);
        assert!(!view.to_string().contains("synthetic-private-fixture"));
        assert!(
            web_status(
                &html.replace("Brother PT-P950NW", "Unverified model"),
                "PT-P950NW"
            )
            .is_err()
        );
        // The page of one model is no evidence about another, listed or not.
        assert!(web_status(html, "PT-P900W").is_err());
        assert!(web_status(html, "PT-0000").is_err());
        let sibling = html.replace("Brother PT-P950NW", "Brother PT-P900W");
        assert_eq!(
            web_status(&sibling, "PT-P900W").unwrap()["model_name"],
            "PT-P900W"
        );
        assert!(web_status(&html.replace("<dt>Media Type</dt>", ""), "PT-P950NW").is_err());
    }
}
