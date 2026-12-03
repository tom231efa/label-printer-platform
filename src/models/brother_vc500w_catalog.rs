//! Static catalog entry for Brother VC-500W (`vc-zink`) full-color ZINK label printer.
//!
//! Parameters follow official application behavior and remain marked `Proof::Official` until
//! confirmed on real hardware.
use crate::{
    models::{ADAPTER_BROTHER_VC500W, Model, Profile, Proof},
    protocol::brother_vc500w::{self, Vc500wModel},
};
use serde_json::{Value, json};

pub fn hardware_group(_spec: &Vc500wModel) -> &'static str {
    "VC-500W"
}

pub fn series_label(_spec: &Vc500wModel) -> &'static str {
    "VC-500W"
}

/// Supported CZ full-color ZINK continuous rolls serialized for `/api/models`.
pub fn supported_media_json(spec: &Vc500wModel) -> Value {
    let items: Vec<Value> = spec
        .rolls
        .iter()
        .map(|roll| {
            json!({
                "id": roll.editor_media_id,
                "part_number": roll.part_number,
                "cassette_type": roll.cassette_type,
                "name": roll.display_name(),
                "nominal_width_mm": roll.nominal_width_mm,
                "physical_width_mm": roll.physical_width_mm,
                "inch_value": roll.inch_value,
                "overprint_margin_each_side_in": roll.overprint_margin_each_side_in,
                "min_length_mm": roll.min_length_mm,
                "max_length_mm": roll.max_length_mm,
                "editor_313dpi_width_px": roll.editor_313dpi_width_px,
            })
        })
        .collect();
    Value::Array(items)
}

/// Hardware summary serialized on `/api/models` for VC-500W.
pub fn hardware_json(spec: &Vc500wModel) -> Value {
    json!({
        "dynamic_geometry": true,
        "color_modes": ["vivid", "standard"],
        "max_copies": spec.max_copies,
        "max_length_mm": spec.max_length_mm,
        "ews_url_template": spec.discovery.ews_port_enable_url_template,
        "mdns_service": spec.discovery.mdns_service,
    })
}

/// Brother VC-500W model table entry derived from `protocol::brother_vc500w::VC_500W`.
pub fn models() -> Vec<Model> {
    let spec = &brother_vc500w::VC_500W;
    vec![Model {
        adapter: ADAPTER_BROTHER_VC500W,
        manufacturer: spec.manufacturer,
        name: spec.name,
        port: spec.discovery.tcp_port,
        widths: &brother_vc500w::ROLL_WIDTHS_MM,
        default_width: spec.default_width_mm,
        proof: Proof::Official,
        source: "Brother VC-500W 规格",
        profile: Profile::BrotherVc500w(spec),
    }]
}
