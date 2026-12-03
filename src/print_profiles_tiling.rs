//! Vendor- and media-specific restrictions for tiled printing.
//!
//! Follows official software behavior: tiling is disallowed on fixed-length die-cut labels,
//! heat-shrink tubes, self-laminating cable tapes, and folded folder/index tapes.
use crate::{
    model::Printer,
    print_settings::PrintSettings,
    protocol::{brother, brother_ql, brother_ql2, brother_tdrj, epson},
};
use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TilingSupport {
    pub supported: bool,
    pub reason: Option<&'static str>,
}

impl TilingSupport {
    const ALLOWED: Self = Self {
        supported: true,
        reason: None,
    };

    const fn denied(reason: &'static str) -> Self {
        Self {
            supported: false,
            reason: Some(reason),
        }
    }
}

/// Epson protocol media type codes that correspond to die-cut labels.
fn is_epson_die_cut(media_type: u8) -> bool {
    matches!(media_type, 84..=88 | 96..=98 | 151)
}

/// Epson protocol media type codes that correspond to heat-shrink / marker tubes.
fn is_epson_tube(media_type: u8) -> bool {
    matches!(media_type, 82 | 112..=118)
}

/// Evaluates whether tiled printing is allowed on `printer` with `settings`.
pub fn tiling_support(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_raster_tiling(printer, settings),
        "brother_ql" => brother_ql_tiling(printer, settings),
        "brother_ql2" => brother_ql2_tiling(printer, settings),
        "brother_fbpl" => brother_fbpl_tiling(printer, settings),
        "brother_tdrj" => brother_tdrj_tiling(printer, settings),
        "brother_vc500w" => TilingSupport::denied("彩色连续卷不支持分片"),
        "epson_labelworks" => epson_tiling(printer, settings),
        _ => TilingSupport::ALLOWED,
    }
}

fn brother_raster_tiling(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    let series = crate::models::brother_series(&printer.config.model);
    let status =
        serde_json::from_value::<brother::BrotherStatus>(printer.capabilities.clone()).ok();
    let kind = settings
        .expected_media_type
        .or_else(|| status.as_ref().map(|s| s.media_type));
    if kind == Some(0x12) {
        return TilingSupport::denied("PVC 套管不支持分片");
    }
    if status.as_ref().is_some_and(|s| s.media_length_mm != 0) {
        return TilingSupport::denied("模切标签不支持分片");
    }
    if let Some(kind) = kind {
        if matches!(kind, 0x11 | 0x17) {
            return TilingSupport::denied("热缩管不支持分片");
        }
        if kind == 0x13 {
            return TilingSupport::denied("模切标签不支持分片");
        }
        if kind == 0x16 {
            return TilingSupport::denied("自覆膜带不支持分片");
        }
        if let Some(series) = series {
            match brother::options::handling(series, kind) {
                Some(brother::options::Handling::Tube) => {
                    return TilingSupport::denied("热缩管不支持分片");
                }
                Some(brother::options::Handling::Flag) => {
                    return TilingSupport::denied("模切标签不支持分片");
                }
                Some(brother::options::Handling::SelfLaminating) => {
                    return TilingSupport::denied("自覆膜带不支持分片");
                }
                Some(brother::options::Handling::PvcTube) => {
                    return TilingSupport::denied("PVC 套管不支持分片");
                }
                _ => {}
            }
        }
    }
    TilingSupport::ALLOWED
}

fn brother_ql_tiling(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    let media = super::ql_resolve_media(printer, settings).ok();
    if media.is_some_and(brother_ql::QlMedia::is_die_cut) {
        return TilingSupport::denied("模切标签不支持分片");
    }
    if printer.capabilities["loaded_media"]["kind"].as_str() == Some("die_cut")
        && settings.media_code.is_none()
    {
        return TilingSupport::denied("模切标签不支持分片");
    }
    TilingSupport::ALLOWED
}

fn brother_ql2_tiling(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    let media = super::ql2_resolve_media(printer, settings).ok();
    if media
        .as_ref()
        .is_some_and(brother_ql2::Ql2Media::is_die_cut)
    {
        return TilingSupport::denied("模切标签不支持分片");
    }
    if printer.capabilities["loaded_media"]["kind"].as_str() == Some("die_cut")
        && settings.media_code.is_none()
    {
        return TilingSupport::denied("模切标签不支持分片");
    }
    TilingSupport::ALLOWED
}

fn brother_fbpl_tiling(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    let effective_sense = settings.media_sense.as_deref().or_else(|| {
        crate::models::find("brother_fbpl", &printer.config.model)
            .and_then(|m| m.brother_fbpl())
            .map(|spec| {
                if spec.hardware.standard_gap_sensor {
                    "gap"
                } else {
                    "continuous"
                }
            })
    });
    match effective_sense {
        Some("continuous") | None => TilingSupport::ALLOWED,
        Some("gap" | "black_mark") => TilingSupport::denied("模切标签不支持分片"),
        Some(_) => TilingSupport::denied("当前耗材不支持分片"),
    }
}

fn parse_tdrj_raw_sensor_mode(raw_b64: &str) -> Option<brother_tdrj::MediaSensorMode> {
    let raw = STANDARD.decode(raw_b64.trim()).ok()?;
    let block = match raw.len() {
        brother_tdrj::MEDIA_BLOCK_LEN => {
            let arr: [u8; brother_tdrj::MEDIA_BLOCK_LEN] = raw.try_into().ok()?;
            brother_tdrj::parse_media_block(&arr).ok()?
        }
        brother_tdrj::MEDIA_COMMAND_LEN => {
            let arr: [u8; brother_tdrj::MEDIA_COMMAND_LEN] = raw.try_into().ok()?;
            brother_tdrj::parse_media_command(&arr).ok()?
        }
        _ => return None,
    };
    Some(block.sensor_mode)
}

fn brother_tdrj_tiling(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    let explicit_media = settings.media_code.is_some()
        || settings.media_sense.is_some()
        || settings.label_width_mm.is_some()
        || settings.label_length_mm.is_some()
        || settings.media_block_base64.is_some();
    match super::tdrj_options(settings, printer) {
        Ok((media, _)) if media.sensor_mode != brother_tdrj::MediaSensorMode::Continuous => {
            return TilingSupport::denied("模切标签不支持分片");
        }
        Ok(_) => {
            if !explicit_media
                && printer.capabilities["loaded_media"]["kind"].as_str() == Some("die_cut")
            {
                return TilingSupport::denied("模切标签不支持分片");
            }
            return TilingSupport::ALLOWED;
        }
        Err(_) => {}
    }
    if matches!(settings.media_sense.as_deref(), Some("gap" | "black_mark")) {
        return TilingSupport::denied("模切标签不支持分片");
    }
    if let Some(raw_b64) = settings.media_block_base64.as_deref()
        && let Some(mode) = parse_tdrj_raw_sensor_mode(raw_b64)
    {
        return if mode != brother_tdrj::MediaSensorMode::Continuous {
            TilingSupport::denied("模切标签不支持分片")
        } else {
            TilingSupport::ALLOWED
        };
    }
    let model = crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_tdrj);
    if let Some(code) = settings.media_code.as_deref() {
        if let (Some(model), Ok(id)) = (model, code.parse::<u16>())
            && brother_tdrj::find_paper(model, id)
                .is_some_and(|p| p.sensor_mode != brother_tdrj::MediaSensorMode::Continuous)
        {
            return TilingSupport::denied("模切标签不支持分片");
        }
        if code != "raw" {
            return TilingSupport::ALLOWED;
        }
    }
    if printer.capabilities["loaded_media"]["kind"].as_str() == Some("die_cut") {
        return TilingSupport::denied("模切标签不支持分片");
    }
    if let Some(model) = model
        && let Some(id) = printer.capabilities["loaded_media"]["matched_paper_id"]
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
        && brother_tdrj::find_paper(model, id)
            .is_some_and(|p| p.sensor_mode != brother_tdrj::MediaSensorMode::Continuous)
    {
        return TilingSupport::denied("模切标签不支持分片");
    }
    TilingSupport::ALLOWED
}

fn epson_tiling(printer: &Printer, settings: &PrintSettings) -> TilingSupport {
    let status = serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()).ok();
    if let Some(ref s) = status {
        let pro100_precut = epson::profile(&s.model)
            .is_ok_and(|p| p.status_layout == crate::models::EpsonStatusLayout::Binary12)
            && s.raw_fields.get("PRO_OPT").is_some_and(|v| v & 0x80 != 0);
        if pro100_precut {
            return TilingSupport::denied("模切标签不支持分片");
        }
    }
    let kind = settings
        .expected_media_type
        .or_else(|| status.as_ref().map(|s| s.media_type));
    if let Some(kind) = kind {
        if is_epson_die_cut(kind) {
            return TilingSupport::denied("模切标签不支持分片");
        }
        if is_epson_tube(kind) {
            return TilingSupport::denied("热缩管不支持分片");
        }
        if kind == 16 {
            return TilingSupport::denied("自覆膜带不支持分片");
        }
        if kind == 17 {
            return TilingSupport::denied("文件夹索引带不支持分片");
        }
    }
    TilingSupport::ALLOWED
}

pub fn validate_tiling(printer: &Printer, settings: &PrintSettings) -> Result<()> {
    let support = tiling_support(printer, settings);
    if !support.supported {
        bail!("{}", support.reason.unwrap_or("当前耗材不支持分片"));
    }
    Ok(())
}

pub fn tiling_field(printer: &Printer, settings: &PrintSettings) -> Value {
    let support = tiling_support(printer, settings);
    if support.supported {
        json!({"supported": true})
    } else {
        json!({
            "supported": false,
            "reason": support.reason.unwrap_or("当前耗材不支持分片"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PrinterInput;

    fn z5000_with_tr(tr: u8) -> Printer {
        let mut raw = [0u8; 78];
        raw[0] = 78;
        raw[3] = 5; // 24 mm
        raw[4] = tr;
        let status = epson::parse_status_20_78("LW-Z5000", &raw).unwrap();
        Printer {
            id: "test-z5000".into(),
            config: PrinterInput {
                name: "LW-Z5000".into(),
                manufacturer: "Epson".into(),
                model: "LW-Z5000".into(),
                location: "Test".into(),
                adapter: "epson_labelworks".into(),
                endpoint: "tcp://127.0.0.1:9100".into(),
                web_url: None,
                media_width_mm: Some(24),
                enabled: true,
            },
            capabilities: serde_json::to_value(&status).unwrap(),
            status: "ready".into(),
            last_seen: Some(1),
            last_error: None,
            created_at: 1,
        }
    }

    #[test]
    fn epson_self_laminating_and_folder_tapes_disable_tiling() {
        let normal = z5000_with_tr(0);
        let default_settings = PrintSettings::default();
        assert!(tiling_support(&normal, &default_settings).supported);
        assert!(validate_tiling(&normal, &default_settings).is_ok());

        for (tr, expected_reason) in [
            (16u8, "自覆膜带不支持分片"),
            (17u8, "文件夹索引带不支持分片"),
        ] {
            let loaded = z5000_with_tr(tr);
            let sup = tiling_support(&loaded, &default_settings);
            assert!(!sup.supported, "TR={tr} must disable tiling");
            assert_eq!(sup.reason, Some(expected_reason));
            assert_eq!(
                validate_tiling(&loaded, &default_settings)
                    .unwrap_err()
                    .to_string(),
                expected_reason
            );
            let caps = super::super::capabilities(&loaded).unwrap();
            assert_eq!(
                caps["fields"]["tiling"],
                json!({"supported": false, "reason": expected_reason})
            );

            // Also blocked when selected via expected_media_type on a normal-loaded printer.
            let explicit = PrintSettings {
                expected_media_type: Some(tr),
                ..Default::default()
            };
            assert!(!tiling_support(&normal, &explicit).supported);
            assert_eq!(
                validate_tiling(&normal, &explicit).unwrap_err().to_string(),
                expected_reason
            );
        }
    }
}
