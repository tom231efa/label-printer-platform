//! Static catalog entries for Brother QL (`ql-g`) label printers.
//!
//! Covers all 12 confirmed `ql-g` models (`QL-580N`, `QL-600`, `QL-700`, `QL-710W`, `QL-720NW`,
//! `QL-800`, `QL-810W`, `QL-820NWB`, `QL-1060N`, `QL-1100`, `QL-1110NWB`, `QL-1115NWB`).
//! Confirmed regional `c` aliases (`QL-810Wc`, `QL-820NWBc`, `QL-1100c`, `QL-1110NWBc`) map to
//! their base model through `models::identify()`.
use crate::{
    models::{ADAPTER_BROTHER_QL, Model, Profile, Proof},
    protocol::brother_ql::{self, QlModel},
};

const QL_WIDTHS_720: &[u8] = &[12, 29, 38, 50, 54, 62];
const QL_WIDTHS_1296: &[u8] = &[12, 29, 38, 50, 54, 62, 102, 103];
const QL_WIDTHS_1115: &[u8] = &[12, 29, 38, 50, 54, 62, 102];
/// Wide models that also take direct-thermal rolls, whose 90 mm roll has no standard counterpart.
const QL_WIDTHS_1115_DT: &[u8] = &[12, 29, 38, 50, 54, 62, 90, 102];

pub fn widths_for(ql: &QlModel) -> &'static [u8] {
    if ql.head_pins == 720 {
        QL_WIDTHS_720
    } else if ql.media_support.supports_103mm_media {
        QL_WIDTHS_1296
    } else if brother_ql::media::supported_media(ql)
        .iter()
        .any(|m| m.is_dt)
    {
        QL_WIDTHS_1115_DT
    } else {
        QL_WIDTHS_1115
    }
}

pub fn hardware_group(ql: &QlModel) -> &'static str {
    if ql.name.starts_with("QL-5") {
        "QL-500"
    } else if ql.name.starts_with("QL-7") {
        "QL-700"
    } else if ql.name.starts_with("QL-10") {
        "QL-1000"
    } else if ql.head_pins == 1_296 {
        "QL-1100"
    } else if ql.options.two_color_black_red {
        "QL-800"
    } else {
        "QL-600"
    }
}

pub fn series_label(ql: &QlModel) -> &'static str {
    hardware_group(ql)
}

/// Supported DK continuous rolls and die-cut labels serialized for `/api/models`.
pub fn supported_media_json(ql: &QlModel) -> serde_json::Value {
    let items: Vec<_> = brother_ql::supported_media(ql)
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "code": m.code,
                "name": m.name,
                "kind": m.kind,
                "shape": m.shape,
                "width_mm": m.width_mm,
                "length_mm": m.length_mm,
                "printable_pins": m.printable_pins,
                "printable_length_dots_300": m.printable_length_dots_300,
                "width_offset_dots": m.width_offset_dots,
                "length_offset_dots": m.length_offset_dots,
                "two_color_capable": m.two_color_capable && ql.options.two_color_black_red,
            })
        })
        .collect();
    serde_json::Value::Array(items)
}

/// All 7 Brother QL (`ql-g`) models, derived directly from `protocol::brother_ql::MODELS`.
pub fn models() -> Vec<Model> {
    brother_ql::MODELS
        .iter()
        .copied()
        .map(|ql| Model {
            adapter: ADAPTER_BROTHER_QL,
            manufacturer: "Brother",
            name: ql.name,
            port: ql.transport.tcp_port.unwrap_or(0),
            widths: widths_for(ql),
            default_width: 62,
            proof: Proof::Official,
            source: ql.source,
            profile: Profile::BrotherQl(ql),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::widths_for;
    use crate::protocol::brother_ql::{self, media::supported_media};

    /// A continuous roll the printer accepts must be a width the user can register for it.
    #[test]
    fn every_supported_continuous_roll_width_is_registrable() {
        for model in brother_ql::MODELS.iter().copied() {
            let widths = widths_for(model);
            for media in supported_media(model) {
                if media.is_continuous() {
                    // The 103 mm roll reports width code 104.
                    let nominal = if media.wire_width_mm == 104 {
                        103
                    } else {
                        media.wire_width_mm
                    };
                    assert!(
                        widths.contains(&nominal),
                        "{}: {nominal} mm ({}) is not registrable",
                        model.name,
                        media.code
                    );
                }
            }
        }
    }
}
