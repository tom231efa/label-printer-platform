//! Media signatures: a digest of what is loaded in a device, used to match peers in a print pool
//! and to verify before printing that the loaded media has not changed since the preview.

use super::{fbpl_profiles, ql_profiles, ql2_profiles, tdrj_profiles, vc500w_profiles};
use crate::{
    model::Printer,
    protocol::{brother, epson},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

/// Observable media characteristics for peer matching and pre-print verification.
/// Timestamps and per-device record revisions are deliberately excluded for peer matching.
pub fn media_signature(printer: &Printer) -> Result<Option<String>> {
    let c = &printer.capabilities;
    if c["source"] == "brother_web" || c.is_null() {
        return Ok(None);
    }
    let fields = match printer.config.adapter.as_str() {
        "brother_raster" => {
            let s: brother::BrotherStatus =
                serde_json::from_value(c.clone()).context("缺少设备耗材状态，请先同步")?;
            if s.series_code == 0x30 {
                json!([
                    "brother",
                    s.model_code,
                    s.media_type,
                    s.media_width_code,
                    s.media_length_mm,
                    s.tape_color,
                    s.text_color
                ])
            } else {
                json!([
                    "brother",
                    s.series_code,
                    s.model_code,
                    s.media_type,
                    s.media_width_code,
                    s.media_length_mm,
                    s.tape_color,
                    s.text_color
                ])
            }
        }
        "epson_labelworks" => {
            let s: epson::EpsonStatus =
                serde_json::from_value(c.clone()).context("缺少设备耗材状态，请先同步")?;
            let mut parts = vec![
                json!("epson"),
                json!(s.model),
                json!(s.media_type),
                json!(s.media_width_code),
                json!(s.tape_color),
                json!(s.ribbon_color),
                json!(s.is_big_roll),
            ];
            for key in epson::LEGACY_MEDIA_RAW_KEYS {
                parts.push(json!(s.raw_fields.get(*key)));
            }
            // Keep frozen digests byte-identical for the 5 original networked Epson models;
            // hash extended keys (IR, PRO_OPT, TWS, BR, ...) on newly added local-agent models.
            let is_legacy_networked =
                epson::profile(&s.model).is_ok_and(|profile| profile.connections.has_network());
            if !is_legacy_networked {
                for key in epson::EXTRA_MEDIA_RAW_KEYS {
                    parts.push(json!(s.raw_fields.get(*key)));
                }
            }
            Value::Array(parts)
        }
        "brother_ql" => return ql_profiles::media_signature(printer),
        "brother_ql2" => return ql2_profiles::media_signature(printer),
        "brother_fbpl" => return fbpl_profiles::media_signature(printer),
        "brother_tdrj" => return tdrj_profiles::media_signature(printer),
        "brother_vc500w" => return vc500w_profiles::media_signature(printer),
        _ => bail!("不支持该设备类型"),
    };
    Ok(Some(crate::model::digest_hex(&serde_json::to_vec(
        &fields,
    )?)))
}

pub(crate) fn validate_media_signature(printer: &Printer, expected: Option<&str>) -> Result<()> {
    ensure!(
        media_signature(printer)?.as_deref() == expected,
        "装载耗材已变化，请重新预览"
    );
    Ok(())
}
