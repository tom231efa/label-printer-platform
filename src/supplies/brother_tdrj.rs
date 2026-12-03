//! Brother TD / RJ (`td-g-2000`, `td-g-modern`, `rj-g`) consumables catalogue & device look.
use crate::{
    model::Printer,
    models,
    protocol::brother_tdrj::{self, MediaSensorMode, StandardPaper},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

type TdRjMediaEntry<'a> = (
    &'a StandardPaper,
    Vec<&'static str>,
    serde_json::Map<String, Value>,
);

fn kind_key(mode: MediaSensorMode) -> &'static str {
    match mode {
        MediaSensorMode::Continuous => "tape",
        MediaSensorMode::DieCut | MediaSensorMode::BlackMark => "die_cut",
    }
}

/// Consumable catalogue section for Brother TD / RJ (`brother_tdrj`).
pub fn tdrj_catalogue() -> Value {
    let mut by_key: BTreeMap<(u16, &'static str), TdRjMediaEntry<'_>> = BTreeMap::new();
    let all_models: Vec<&'static str> = brother_tdrj::all_models()
        .iter()
        .map(|m| m.short_name)
        .collect();

    for spec in brother_tdrj::all_models() {
        for paper in brother_tdrj::papers_for_model(spec) {
            let entry = by_key
                .entry((paper.paper_id, paper.name_mm))
                .or_insert_with(|| (paper, Vec::new(), serde_json::Map::new()));
            entry.1.push(spec.short_name);
            let (min_len, max_len, margin, max_margin) = if paper.printable_length_dots > 0 {
                let len = u32::from(paper.printable_length_dots);
                (len, len, 0, 0)
            } else {
                (
                    spec.limits.min_raster_lines,
                    spec.limits.max_raster_lines.min(crate::imaging::MAX_EDGE),
                    spec.limits.min_continuous_margin_dots,
                    spec.limits.max_continuous_margin_dots,
                )
            };
            let width_mm = f64::from(paper.width_01mm) / 10.0;
            let printable_mm =
                f64::from(paper.printable_pins) * 25.4 / f64::from(spec.resolution_dpi);
            let cross_mm = ((width_mm - printable_mm) / 2.0).max(0.0);
            entry.2.insert(
                spec.short_name.to_owned(),
                json!({
                    "paper_id": paper.paper_id,
                    "media_code": paper.paper_id.to_string(),
                    "media_type": paper.status_media_type,
                    "sensor_mode": paper.sensor_mode,
                    "head_dpi": spec.resolution_dpi,
                    "feed_dpi": spec.resolution_dpi,
                    "printable_height_points": paper.printable_pins,
                    "min_length_dots": min_len,
                    "max_length_dots": max_len,
                    "margin_dots": margin,
                    "max_margin_dots": max_margin,
                    "continuous_min_margin_dots": spec.limits.min_continuous_margin_dots,
                    "continuous_max_margin_dots": spec.limits.max_continuous_margin_dots,
                    "device_margin_supported": true,
                    "tape_width_mm": width_mm,
                    "cross_min_margin_mm": cross_mm,
                    "synthesis_supported": paper.energy_rank.is_some(),
                }),
            );
        }
    }

    let mut media: Vec<Value> = by_key
        .into_values()
        .map(|(paper, model_names, specs)| {
            let width_mm = f64::from(paper.width_01mm) / 10.0;
            let length_mm = (paper.length_01mm > 0).then(|| f64::from(paper.length_01mm) / 10.0);
            json!({
                "id": paper.paper_id,
                "code": paper.paper_id.to_string(),
                "name": paper.name_mm,
                "kind": kind_key(paper.sensor_mode),
                "width_mm": width_mm,
                "length_mm": length_mm,
                "media_type": paper.status_media_type,
                "models": model_names,
                "native_models": model_names,
                "native_specs": specs,
            })
        })
        .collect();

    media.push(json!({
        "id": null,
        "code": "custom",
        "name": "自定义尺寸（连续 / 模切 / 黑标）",
        "kind": "tape",
        "width_mm": null,
        "length_mm": null,
        "media_type": null,
        "models": all_models,
        "native_models": all_models,
        "native_specs": {},
    }));

    json!({
        "manufacturer": "Brother 便携/热敏标签纸",
        "adapter": models::ADAPTER_BROTHER_TDRJ,
        "source": "Brother 标准纸张规格",
        "tape_colors": [],
        "text_colors": [],
        "kinds": [
            {"code": 0x4A, "kind": "tape", "name": "连续卷 / 无底纸"},
            {"code": 0x4B, "kind": "die_cut", "name": "模切标签 / 黑标纸"},
        ],
        "combinations": [],
        "media": media,
    })
}

/// Visual consumable summary for a Brother TD / RJ printer.
///
/// TD / RJ hardware has no physical roll sensor; when status echoes the last host-registered
/// media (`width_mm > 0`), its dimensions are shown as reference, otherwise a paper-width summary
/// is returned with `width_mm: null` (matching FBPL).
pub fn tdrj_look(printer: &Printer) -> Option<Value> {
    let spec = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(models::Model::brother_tdrj)?;
    let loaded = &printer.capabilities["loaded_media"];
    if let Some(width) = loaded["width_mm"].as_f64().filter(|w| *w > 0.0) {
        let kind = if loaded["kind"].as_str() == Some("die_cut") {
            "die_cut"
        } else {
            "tape"
        };
        return Some(json!({
            "kind": kind,
            "kind_name": loaded["display_name"].as_str(),
            "media_code": loaded["matched_code"].as_str(),
            "width_mm": width,
            "length_mm": loaded["length_mm"].as_f64(),
            "sensor_reported": false,
            "tape": {"code": 1, "name": "白色", "rgb": "#ffffff", "finish": "plain"},
            "text": {"code": 8, "name": "黑色", "rgb": "#111111", "finish": "plain"},
        }));
    }
    Some(json!({
        "kind": "tape",
        "kind_name": format!("按打印设置纸张（最宽 {} mm）", spec.max_width_mm()),
        "width_mm": null,
        "length_mm": null,
        "sensor_reported": false,
        "tape": null,
        "text": null,
    }))
}
