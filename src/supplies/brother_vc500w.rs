//! Brother VC-500W full-color ZINK (`vc-zink`) consumables catalogue & device look.
//!
//! Registers all 5 CZ continuous rolls (`CZ-1001` .. `CZ-1005`) using existing generic tape
//! rendering (`kind: "tape"`); no vendor artwork is stored or served.
use crate::{model::Printer, models, protocol::brother_vc500w};
use serde_json::{Value, json};

/// Consumable catalogue section for Brother VC-500W (`brother_vc500w`).
pub fn vc500w_catalogue() -> Value {
    let model_name = brother_vc500w::VC_500W.name;
    let media: Vec<Value> = brother_vc500w::ROLLS
        .iter()
        .map(|roll| {
            let mut specs = serde_json::Map::new();
            specs.insert(
                model_name.to_owned(),
                json!({
                    "part_number": roll.part_number,
                    "cassette_type": roll.cassette_type,
                    "nominal_width_mm": roll.nominal_width_mm,
                    "physical_width_mm": roll.physical_width_mm,
                    "min_length_mm": roll.min_length_mm,
                    "max_length_mm": roll.max_length_mm,
                    "device_margin_supported": false,
                    "cross_min_margin_mm": 0.0,
                    "dynamic_geometry": true,
                    "editor_media_id": roll.editor_media_id,
                    "editor_313dpi_width_px": roll.editor_313dpi_width_px,
                }),
            );
            json!({
                "id": roll.editor_media_id,
                "code": roll.part_number,
                "cassette_type": roll.cassette_type,
                "name": roll.display_name(),
                "kind": "tape",
                "width_mm": roll.physical_width_mm,
                "length_mm": null,
                "media_type": null,
                "models": [model_name],
                "native_models": [model_name],
                "native_specs": specs,
            })
        })
        .collect();
    json!({
        "manufacturer": "Brother VC-500W",
        "adapter": models::ADAPTER_BROTHER_VC500W,
        "source": "Brother 彩色连续卷规格",
        "tape_colors": [],
        "text_colors": [],
        "kinds": [
            {"code": 1, "kind": "tape", "name": "彩色连续卷"}
        ],
        "combinations": [],
        "media": media,
    })
}

/// Visual consumable summary for a Brother VC-500W printer based on its last `/config.xml` and
/// `/status.xml` observation.
pub fn vc500w_look(printer: &Printer) -> Option<Value> {
    let loaded = &printer.capabilities["loaded_roll"];
    if loaded.is_object() {
        if loaded["present"] == false {
            return None;
        }
        let width = loaded["nominal_width_mm"]
            .as_f64()
            .filter(|w| *w > 0.0)
            .or_else(|| printer.config.media_width_mm.map(f64::from))?;
        return Some(json!({
            "kind": "tape",
            "kind_name": "彩色连续卷",
            "media_code": loaded["part_number"].as_str(),
            "cassette_type": loaded["cassette_type"].as_str(),
            "width_mm": width,
            "remain_inches": loaded["remain_inches"].as_f64(),
            "low_media_warning": loaded["low_media_warning"] == true,
            "tape": {"code": 1, "name": "白色 ZINK", "rgb": "#ffffff", "finish": "plain"},
            "text": {"code": 0, "name": "彩色", "rgb": "#2563eb", "finish": "plain"},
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
