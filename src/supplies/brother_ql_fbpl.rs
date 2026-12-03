//! Brother QL (DK rolls & die-cut labels) and Brother FBPL consumables catalogue & device look.
use crate::{
    model::Printer,
    models,
    protocol::{
        brother_fbpl::{self, FbplConsumableLevel, FbplProbeStatus},
        brother_ql::{self, QlMediaKind, QlMediaShape},
    },
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn ql_kind_key(kind: QlMediaKind, shape: QlMediaShape) -> &'static str {
    match (kind, shape) {
        (QlMediaKind::Continuous, _) => "tape",
        (QlMediaKind::DieCut, QlMediaShape::Round) => "die_cut_round",
        (QlMediaKind::DieCut, _) => "die_cut",
    }
}

type QlMediaEntry<'a> = (
    &'a brother_ql::QlMedia,
    Vec<&'static str>,
    serde_json::Map<String, Value>,
);

/// Consumable catalogue section for Brother QL (`brother_ql`).
pub fn ql_catalogue() -> Value {
    let mut by_code: BTreeMap<&'static str, QlMediaEntry<'_>> = BTreeMap::new();
    let std_opts = brother_ql::QlPrintOptions::default();
    for ql in brother_ql::MODELS {
        let f = ql.standard_feed;
        for media in brother_ql::supported_media(ql) {
            let entry = by_code
                .entry(media.code)
                .or_insert_with(|| (media, Vec::new(), serde_json::Map::new()));
            entry.1.push(ql.name);
            let (min_len, max_len, margin, max_margin) =
                if let Some(len) = media.printable_length_dots_300 {
                    let fixed_margin = std_opts.resolved_margin_dots(ql, media).unwrap_or(0);
                    (len, len, fixed_margin, fixed_margin)
                } else {
                    (
                        f.length_dots.0,
                        (f.length_dots.1 - 2 * u32::from(f.margin_dots.0))
                            .min(crate::imaging::MAX_EDGE),
                        f.margin_dots.0,
                        f.margin_dots.1,
                    )
                };
            let cross_mm = f64::from(media.width_offset_dots) * 25.4 / f64::from(ql.head_dpi);
            entry.2.insert(
                ql.name.to_owned(),
                json!({
                    "media_code": media.code,
                    "media_type": media.kind.wire_code(),
                    "head_dpi": ql.head_dpi,
                    "feed_dpi": f.feed_dpi,
                    "printable_height_points": media.printable_pins,
                    "width_offset_dots": media.width_offset_dots,
                    "min_length_dots": min_len,
                    "max_length_dots": max_len,
                    "margin_dots": margin,
                    "max_margin_dots": max_margin,
                    "continuous_min_margin_dots": f.margin_dots.0,
                    "continuous_max_margin_dots": f.margin_dots.1,
                    "device_margin_supported": true,
                    "tape_width_mm": media.width_mm,
                    "cross_min_margin_mm": cross_mm,
                }),
            );
        }
    }
    let media: Vec<Value> = by_code
        .into_values()
        .map(|(m, model_names, specs)| {
            json!({
                "id": m.id,
                "code": m.code,
                "name": brother_ql::media_display_name(m),
                "kind": ql_kind_key(m.kind, m.shape),
                "shape": m.shape,
                "width_mm": m.width_mm,
                "length_mm": m.length_mm,
                "center_hole_no_print_mm": brother_ql::media_center_hole_no_print_mm(m.code),
                "media_type": m.kind.wire_code(),
                "models": model_names,
                "native_models": model_names,
                "native_specs": specs,
            })
        })
        .collect();
    json!({
        "manufacturer": "Brother QL",
        "adapter": models::ADAPTER_BROTHER_QL,
        "source": "Brother 标签卷规格",
        "tape_colors": [],
        "text_colors": [],
        "kinds": [
            {"code": 0x0A, "kind": "tape", "name": "连续卷"},
            {"code": 0x0B, "kind": "die_cut", "name": "模切标签"},
        ],
        "combinations": [],
        "media": media,
    })
}

/// Consumable catalogue section for Brother FBPL (`brother_fbpl`).
pub fn fbpl_catalogue() -> Value {
    let all_models: Vec<&str> = brother_fbpl::MODELS.iter().map(|m| m.name).collect();
    let gap_models: Vec<&str> = brother_fbpl::MODELS
        .iter()
        .filter(|m| m.hardware.standard_gap_sensor)
        .map(|m| m.name)
        .collect();
    let ribbon_models: Vec<&str> = brother_fbpl::MODELS
        .iter()
        .filter(|m| m.hardware.thermal_transfer)
        .map(|m| m.name)
        .collect();
    let rfid_models: Vec<&str> = brother_fbpl::MODELS
        .iter()
        .filter(|m| m.hardware.rfid)
        .map(|m| m.name)
        .collect();
    json!({
        "manufacturer": "Brother 工业/桌面标签纸",
        "adapter": models::ADAPTER_BROTHER_FBPL,
        "source": "Brother 标签纸规格",
        "tape_colors": [],
        "text_colors": [],
        "kinds": [
            {"code": 1, "kind": "tape", "name": "连续纸（自由尺寸）"},
            {"code": 2, "kind": "die_cut", "name": "间隙模切标签（自由尺寸）"},
            {"code": 3, "kind": "die_cut", "name": "黑标标签（自由尺寸）"},
            {"code": 4, "kind": "die_cut", "name": "超高频 RFID 标签（自由尺寸）"},
        ],
        "combinations": [],
        "media": [
            {"id": null, "name": "连续纸（自由设定宽 × 长）", "kind": "tape", "shape": "continuous", "width_mm": null, "length_mm": null, "media_type": 1, "models": all_models, "native_models": all_models, "native_specs": {}},
            {"id": null, "name": "间隙标签纸（自由设定宽 × 长）", "kind": "die_cut", "shape": "rectangular", "width_mm": null, "length_mm": null, "media_type": 2, "models": gap_models, "native_models": gap_models, "native_specs": {}},
            {"id": null, "name": "黑标标签纸（自由设定宽 × 长）", "kind": "die_cut", "shape": "rectangular", "width_mm": null, "length_mm": null, "media_type": 3, "models": all_models, "native_models": all_models, "native_specs": {}},
            {"id": null, "name": "超高频 RFID 标签（间隙/黑标，最小节距 15.875 mm）", "kind": "die_cut", "shape": "rectangular", "rfid": true, "min_pitch_mm": 15.875, "width_mm": null, "length_mm": null, "media_type": 4, "models": rfid_models, "native_models": rfid_models, "native_specs": {}},
            {"id": null, "name": "热转印碳带（配合热转印机型）", "kind": "ribbon", "width_mm": null, "length_mm": null, "media_type": null, "models": ribbon_models, "native_models": ribbon_models, "native_specs": {}},
        ],
    })
}

/// Visual consumable summary for a Brother QL printer based on its last status block.
pub fn ql_look(printer: &Printer) -> Option<Value> {
    let loaded = &printer.capabilities["loaded_media"];
    if loaded.is_object() {
        let kind_str = loaded["kind"].as_str().unwrap_or("");
        if kind_str == "no_media" {
            return None;
        }
        let shape = loaded["shape"].as_str().unwrap_or("");
        let kind = match (kind_str, shape) {
            ("die_cut", "round") => "die_cut_round",
            ("die_cut", _) => "die_cut",
            _ => "tape",
        };
        let width = loaded["width_mm"]
            .as_f64()
            .filter(|w| *w > 0.0)
            .or_else(|| printer.config.media_width_mm.map(f64::from))?;
        let roll_kind = crate::print_profiles::ql_roll_media_kind(printer);
        let two_color = loaded["two_color_detected"] == true || roll_kind == "dk_2251_bicolor";
        let center_hole = loaded["center_hole_no_print_mm"]
            .as_f64()
            .filter(|v| *v > 0.0)
            .or_else(|| {
                loaded["matched_code"]
                    .as_str()
                    .and_then(brother_ql::media_center_hole_no_print_mm)
            });
        return Some(json!({
            "kind": kind,
            "kind_name": loaded["display_name"].as_str(),
            "media_code": loaded["matched_code"].as_str(),
            "width_mm": width,
            "length_mm": loaded["length_mm"].as_f64(),
            "center_hole_no_print_mm": center_hole,
            "two_color_detected": loaded["two_color_detected"] == true,
            "roll_media_kind": roll_kind,
            "tape": {"code": 1, "name": "白色", "rgb": "#ffffff", "finish": "plain"},
            "text": if two_color {
                json!({"code": 4, "name": "黑 / 红", "rgb": "#d62828", "finish": "plain"})
            } else {
                json!({"code": 8, "name": "黑色", "rgb": "#111111", "finish": "plain"})
            },
        }));
    }
    let width = printer.config.media_width_mm.map(f64::from)?;
    Some(json!({
        "kind": "tape",
        "kind_name": null,
        "width_mm": width,
        "tape": null,
        "text": null,
    }))
}

fn consumable_level_text(level: FbplConsumableLevel) -> &'static str {
    match level {
        FbplConsumableLevel::Ok => "正常",
        FbplConsumableLevel::Low => "余量低",
        FbplConsumableLevel::Empty => "缺耗材",
        FbplConsumableLevel::Jam => "卡纸/异常",
    }
}

/// Visual consumable summary for a Brother FBPL printer (paper & optional ribbon levels).
pub fn fbpl_look(printer: &Printer) -> Option<Value> {
    let spec = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(models::Model::brother_fbpl)?;
    let probe: FbplProbeStatus = serde_json::from_value(printer.capabilities.clone()).ok()?;
    let paper_text = match probe.consumables.paper {
        FbplConsumableLevel::Empty => "缺纸",
        FbplConsumableLevel::Jam => "卡纸",
        other => consumable_level_text(other),
    };
    let ribbon_text = spec
        .hardware
        .thermal_transfer
        .then(|| match probe.consumables.ribbon {
            FbplConsumableLevel::Empty => "缺碳带",
            other => consumable_level_text(other),
        });
    let summary = match ribbon_text {
        Some(r) => format!("纸张：{paper_text} · 碳带：{r}"),
        None => format!("纸张：{paper_text}"),
    };
    Some(json!({
        "kind": "tape",
        "kind_name": summary,
        "paper": probe.consumables.paper,
        "ribbon": spec.hardware.thermal_transfer.then_some(probe.consumables.ribbon),
        "width_mm": null,
        "tape": null,
        "text": null,
    }))
}
