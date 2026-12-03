//! Static catalog entries for Brother Series 0x43 FBPL label printers.
//!
//! Covers all 23 confirmed FBPL models across RJ-x035B/x055WB (4), TD-4T (6), TJ-40xx/41xx (8),
//! and TJ-44xx/45xx/46xx (5).
use crate::{
    models::{ADAPTER_BROTHER_FBPL, Model, Profile, Proof},
    protocol::brother_fbpl::{self, FbplAppendixGroup, FbplModelSpec},
};

const SRC_FBPL: &str = "Brother 桌面/工业系列规格";
const SRC_FBPL_RJ: &str = "Brother RJ-2035B/2055WB/3035B/3055WB 规格";

pub fn hardware_group(spec: &FbplModelSpec) -> &'static str {
    match spec.commands.appendix_group {
        FbplAppendixGroup::RjX035B | FbplAppendixGroup::RjX055WB => "RJ-2035B/3035B",
        FbplAppendixGroup::Td4420Td4520 | FbplAppendixGroup::Td4650Td4750 => "TD-4T",
        FbplAppendixGroup::Tj4005Dn | FbplAppendixGroup::Tj4010To4121 => "TJ-4000/4100",
        FbplAppendixGroup::Tj4420To4620 => {
            if spec.name.starts_with("TJ-6") {
                "TJ-6400/6500"
            } else {
                "TJ-4400/4500/4600"
            }
        }
    }
}

pub fn series_label(spec: &FbplModelSpec) -> &'static str {
    hardware_group(spec)
}

/// Free-size bounds and FBPL hardware flags serialized for `/api/models`.
pub fn size_bounds_json(spec: &FbplModelSpec) -> serde_json::Value {
    serde_json::json!({
        "min_width_mm": brother_fbpl::MIN_LABEL_WIDTH_001MM as f64 / 100.0,
        "max_width_mm": spec.confirmed_width_ceiling_001mm as f64 / 100.0,
        "max_width_confirmed": spec.max_print_width_001mm.is_some(),
        "min_length_mm": spec.min_length_001mm as f64 / 100.0,
        "max_length_mm": spec.max_length_001mm as f64 / 100.0,
        "dots_per_mm": spec.dots_per_mm,
        "max_width_dots": spec.confirmed_max_width_dots(),
    })
}

pub fn hardware_json(spec: &FbplModelSpec) -> serde_json::Value {
    serde_json::json!({
        "direct_thermal": spec.hardware.direct_thermal,
        "thermal_transfer": spec.hardware.thermal_transfer,
        "optional_cutter": spec.hardware.optional_cutter,
        "optional_partial_cutter": spec.hardware.optional_partial_cutter,
        "optional_peeler": spec.hardware.optional_peeler,
        "tear_off": spec.hardware.tear_off,
        "backfeed_control": spec.hardware.backfeed_control,
        "rfid": spec.hardware.rfid,
        "standard_gap_sensor": spec.hardware.standard_gap_sensor,
        "black_mark_sensor": spec.hardware.black_mark_sensor,
        "print_quality": spec.commands.set_printquality,
    })
}

fn source_for(spec: &FbplModelSpec) -> &'static str {
    match spec.commands.appendix_group {
        FbplAppendixGroup::RjX035B | FbplAppendixGroup::RjX055WB => SRC_FBPL_RJ,
        _ => SRC_FBPL,
    }
}

/// All 23 Brother FBPL (`fbpl-series43`) models, derived directly from `protocol::brother_fbpl::MODELS`.
pub fn models() -> Vec<Model> {
    brother_fbpl::MODELS
        .iter()
        .map(|spec| Model {
            adapter: ADAPTER_BROTHER_FBPL,
            manufacturer: "Brother",
            name: spec.name,
            port: if spec.supports_network_transport() {
                9100
            } else {
                0
            },
            widths: &[],
            default_width: 0,
            proof: Proof::Official,
            source: source_for(spec),
            profile: Profile::BrotherFbpl(spec),
        })
        .collect()
}
