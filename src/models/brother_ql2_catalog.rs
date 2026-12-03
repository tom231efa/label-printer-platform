//! Static catalog entries for Brother next-generation QL2 (`ql2-bson`) label printers.
//!
//! Covers all 6 confirmed `ql2-bson` models (`QL-2010`, `QL-2110`, `QL-2140NW`, `QL-2150NWB`,
//! `QL-4110`, `QL-4150NWB`). All entries are marked [`Proof::Official`] pending real-device
//! verification.
use crate::{
    models::{ADAPTER_BROTHER_QL2, Model, Profile, Proof},
    protocol::brother_ql2::{self, Ql2Model},
};

const QL2_WIDTHS_2010: &[u8] = &[12, 29, 38, 50, 62];
const QL2_WIDTHS_720: &[u8] = &[12, 29, 38, 50, 54, 62];
const QL2_WIDTHS_1280: &[u8] = &[12, 29, 38, 50, 54, 62, 90, 104];

pub const QL2_SOURCE: &str = "Brother 新一代 QL 规格";

pub fn widths_for(ql2: &Ql2Model) -> &'static [u8] {
    if ql2.is_4inch() {
        QL2_WIDTHS_1280
    } else if ql2.media_support.supports_54mm {
        QL2_WIDTHS_720
    } else {
        QL2_WIDTHS_2010
    }
}

pub fn hardware_group(ql2: &Ql2Model) -> &'static str {
    if ql2.is_4inch() {
        "QL-4100"
    } else if ql2.options.two_color_black_red {
        "QL-2100"
    } else {
        "QL-2000"
    }
}

pub fn series_label(ql2: &Ql2Model) -> &'static str {
    hardware_group(ql2)
}

/// Supported single-pass continuous rolls and die-cut labels serialized for `/api/models`.
pub fn supported_media_json(ql2: &Ql2Model) -> serde_json::Value {
    let items: Vec<_> = brother_ql2::supported_media(ql2)
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "code": m.code,
                "name": m.name,
                "kind": m.kind,
                "kind_label": m.kind.label(),
                "shape": m.shape,
                "width_mm": m.width_mm,
                "length_mm": m.length_mm,
                "wire_width_mm": m.wire_width_mm,
                "wire_length_mm": m.wire_length_mm,
                "printable_pins": m.printable_pins,
                "printable_length_dots_300": m.printable_length_dots_300,
                "left_margin_pins": m.left_margin_pins,
                "right_margin_pins": m.right_margin_pins,
                "width_offset_dots": m.width_offset_dots,
                "length_offset_dots": m.length_offset_dots,
                "two_color_capable": m.two_color_capable && ql2.options.two_color_black_red,
                "energy_up": m.energy_up,
            })
        })
        .collect();
    serde_json::Value::Array(items)
}

/// Hardware, feed, cutter, option, and media-subset capabilities exposed on `/api/models`.
pub fn hardware_json(ql2: &Ql2Model) -> serde_json::Value {
    serde_json::json!({
        "head_pins": ql2.head_pins,
        "line_bytes": ql2.line_bytes,
        "head_dpi": ql2.head_dpi,
        "head_alignment": ql2.head_alignment,
        "standard_feed": ql2.standard_feed,
        "high_res_feed": ql2.high_res_feed,
        "cutter": ql2.cutter,
        "options": ql2.options,
        "media_support": ql2.media_support,
        "transport": {
            "tcp_port": ql2.transport.tcp_port,
            "snmp_status_oid": ql2.transport.snmp_status_oid.map(|_| brother_ql2::BROTHER_SNMP_STATUS_OID_STR),
            "snmp_media_chip_oid": ql2.transport.snmp_media_chip_oid.map(|_| brother_ql2::BROTHER_SNMP_MEDIA_CHIP_OID_STR),
            "ble_aux_uuids": ql2.transport.ble_aux_uuids,
        },
    })
}

/// All 6 Brother QL2 (`ql2-bson`) models, derived directly from `protocol::brother_ql2::MODELS`.
pub fn models() -> Vec<Model> {
    brother_ql2::MODELS
        .iter()
        .copied()
        .map(|ql2| Model {
            adapter: ADAPTER_BROTHER_QL2,
            manufacturer: "Brother",
            name: ql2.name,
            port: ql2.transport.tcp_port.unwrap_or(0),
            widths: widths_for(ql2),
            default_width: 62,
            proof: Proof::Official,
            source: QL2_SOURCE,
            profile: Profile::BrotherQl2(ql2),
        })
        .collect()
}
