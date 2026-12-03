//! Static catalog entries for Brother TD / RJ thermal raster printers (`td-g-2000`, `td-g-modern`,
//! `rj-g`).
//!
//! Covers all 54 confirmed TD / RJ models across three protocol families and 3 confirmed regional /
//! factory-cutter aliases (`TD-2020A`, `TD-4420DNFC`, `TD-4550DNWBFC`).
use crate::{
    models::{ADAPTER_BROTHER_TDRJ, BrotherFamily, Model, Profile, Proof},
    protocol::brother_tdrj::{
        self, MediaSensorMode, NETWORK_PRINT_PORT, TdModernSubseries, TdRjFamily, TdRjModel,
    },
};
use serde_json::{Value, json};

const SRC_TD2000: &str = "Brother TD-2000 Raster Command Reference v1.01";
const SRC_TD4000: &str = "Brother TD-4000 / TD-4100N 官方规格与指令参考";
const SRC_TD23XX: &str = "Brother TD-23xxD Raster Command Reference v1.00";
const SRC_TD4XXX: &str = "Brother TD-4000D Raster Command Reference v1.03";
const SRC_RJ4000: &str = "Brother RJ-4030 / RJ-4040 Raster Command Reference v1.03";
const SRC_RJ: &str = "Brother RJ Raster Command Reference v1.06";

pub fn protocol_family(model: &TdRjModel) -> BrotherFamily {
    match model.family {
        TdRjFamily::TdG2000 => BrotherFamily::TdG2000,
        TdRjFamily::TdG4000 => BrotherFamily::TdG4000,
        TdRjFamily::TdGModern => BrotherFamily::TdGModern,
        TdRjFamily::RjG => BrotherFamily::RjG,
    }
}

pub fn hardware_group(model: &TdRjModel) -> &'static str {
    match model.family {
        TdRjFamily::TdG2000 => "TD-2000",
        TdRjFamily::TdG4000 => "TD-4000",
        TdRjFamily::TdGModern => match model.modern_subseries {
            TdModernSubseries::Td23xx => "TD-2300D",
            TdModernSubseries::Td4xxxGen1 | TdModernSubseries::Td4xxxGen2 => "TD-4000D",
            TdModernSubseries::None => "TD",
        },
        TdRjFamily::RjG => {
            if model.short_name.starts_with("RJ-2") {
                "RJ-2000"
            } else if model.short_name.starts_with("RJ-30") {
                "RJ-3000"
            } else if model.short_name.starts_with("RJ-31") {
                "RJ-3100"
            } else if model.short_name.starts_with("RJ-32") {
                "RJ-3200"
            } else if model.short_name.starts_with("RJ-40") {
                "RJ-4000"
            } else {
                "RJ-4200"
            }
        }
    }
}

pub fn series_label(model: &TdRjModel) -> &'static str {
    hardware_group(model)
}

pub fn source_for(model: &TdRjModel) -> &'static str {
    match model.family {
        TdRjFamily::TdG2000 => SRC_TD2000,
        TdRjFamily::TdG4000 => SRC_TD4000,
        TdRjFamily::TdGModern => match model.modern_subseries {
            TdModernSubseries::Td23xx => SRC_TD23XX,
            _ => SRC_TD4XXX,
        },
        TdRjFamily::RjG => {
            if model.short_name.starts_with("RJ-40") {
                SRC_RJ4000
            } else {
                SRC_RJ
            }
        }
    }
}

pub fn note_for(model: &TdRjModel) -> Option<&'static str> {
    if !model.can_use_network() {
        Some("需通过代理接入")
    } else if !model.has_builtin_network() && model.optional_connections.wired_lan_cradle {
        Some("需配合以太网底座使用")
    } else {
        None
    }
}

pub fn aliases_for(model: &TdRjModel) -> Vec<&'static str> {
    brother_tdrj::all_aliases()
        .iter()
        .filter(|alias| alias.base_model == model.short_name)
        .map(|alias| alias.short_name)
        .collect()
}

/// Whether the platform can synthesize a 127-byte media block for `model` without importing
/// external official media data (`false` only for `td-g-2000` 300 dpi models).
pub fn supports_media_synthesis(model: &TdRjModel) -> bool {
    brother_tdrj::default_energy_rank(model, MediaSensorMode::Continuous).is_some()
}

pub fn agent_identifiers_json(model: &TdRjModel) -> Value {
    json!({
        "status": {
            "series_code": model.series_code,
            "model_code": model.model_code,
        },
        "usb": model.identifiers.usb,
        "bluetooth_classic": model.identifiers.bluetooth_classic,
        "ble": model.identifiers.ble,
        "mdns_service": model.identifiers.mdns_service,
        "wifi_direct": model.identifiers.wifi_direct,
        "optional_connections": model.optional_connections,
    })
}

/// Standard RD / linerless paper entries serialized for `/api/models`.
pub fn supported_media_json(model: &TdRjModel) -> Value {
    let items: Vec<Value> = brother_tdrj::papers_for_model(model)
        .iter()
        .map(|p| {
            let width_mm = f64::from(p.width_01mm) / 10.0;
            let length_mm = (p.length_01mm > 0).then(|| f64::from(p.length_01mm) / 10.0);
            json!({
                "paper_id": p.paper_id,
                "code": p.paper_id.to_string(),
                "name": p.name_mm,
                "name_inch": p.name_inch,
                "sensor_mode": p.sensor_mode,
                "width_mm": width_mm,
                "length_mm": length_mm,
                "printable_pins": p.printable_pins,
                "printable_length_dots": (p.printable_length_dots > 0).then_some(p.printable_length_dots),
                "paper_length_dots": (p.paper_length_dots > 0).then_some(p.paper_length_dots),
                "pin_offset_left": p.pin_offset_left,
                "pin_offset_right": p.pin_offset_right,
                "top_margin_dots": p.top_margin_dots,
                "bottom_margin_dots": p.bottom_margin_dots,
                "synthesis_supported": p.energy_rank.is_some(),
            })
        })
        .collect();
    Value::Array(items)
}

pub fn hardware_json(model: &TdRjModel) -> Value {
    json!({
        "max_width_mm": model.max_width_mm(),
        "head_pins": model.head_pins,
        "min_raster_lines": model.limits.min_raster_lines,
        "max_raster_lines": model.limits.max_raster_lines,
        "min_peeler_lines": model.limits.min_peeler_lines,
        "min_cutter_lines": model.limits.min_cutter_lines,
        "min_continuous_margin_dots": model.limits.min_continuous_margin_dots,
        "max_continuous_margin_dots": model.limits.max_continuous_margin_dots,
        "supports_continuous": model.capabilities.supports_continuous,
        "supports_die_cut": model.capabilities.supports_die_cut,
        "supports_black_mark": model.capabilities.supports_black_mark,
        "linerless": model.capabilities.linerless,
        "supports_auto_cut": model.capabilities.supports_auto_cut,
        "supports_cut_every_n": model.capabilities.supports_cut_every_n,
        "supports_cut_at_end": model.capabilities.supports_cut_at_end,
        "supports_peeler": model.capabilities.supports_peeler,
        "supports_rotate_180": model.capabilities.supports_rotate_180,
        "supports_quality_priority": model.capabilities.supports_quality_priority,
        "supports_wait_time": model.capabilities.supports_wait_time,
        "supports_media_synthesis": supports_media_synthesis(model),
        "optional_wired_lan_cradle": model.optional_connections.wired_lan_cradle,
    })
}

/// All 54 Brother TD / RJ models, derived directly from `protocol::brother_tdrj::all_models()`.
pub fn models() -> Vec<Model> {
    brother_tdrj::all_models()
        .iter()
        .map(|spec| Model {
            adapter: ADAPTER_BROTHER_TDRJ,
            manufacturer: "Brother",
            name: spec.short_name,
            port: if spec.can_use_network() {
                NETWORK_PRINT_PORT
            } else {
                0
            },
            widths: &[],
            default_width: 0,
            proof: Proof::Official,
            source: source_for(spec),
            profile: Profile::BrotherTdRj(spec),
        })
        .collect()
}
