//! The model table: every printer model with a native connection, what distinguishes it from its
//! siblings, and how far each entry has been proven.
//!
//! Nothing outside this table names a model. An entry marked `Official` is built only from the
//! manufacturer's own references and is waiting for someone with the device to confirm it.
use crate::protocol::{brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w};
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::OnceLock;

pub mod brother;
pub mod brother_fbpl_catalog;
pub mod brother_ql2_catalog;
pub mod brother_ql_catalog;
pub mod brother_tdrj_catalog;
pub mod brother_vc500w_catalog;
pub mod epson;
pub mod transport;

pub const ADAPTER_BROTHER_RASTER: &str = "brother_raster";
pub const ADAPTER_EPSON_LABELWORKS: &str = "epson_labelworks";
pub const ADAPTER_BROTHER_QL: &str = "brother_ql";
pub const ADAPTER_BROTHER_QL2: &str = "brother_ql2";
pub const ADAPTER_BROTHER_FBPL: &str = "brother_fbpl";
pub const ADAPTER_BROTHER_TDRJ: &str = "brother_tdrj";
pub const ADAPTER_BROTHER_VC500W: &str = "brother_vc500w";

/// Every native printer adapter integrated into the platform.
/// Adding another module registers its adapter name here.
pub const NATIVE_ADAPTERS: &[&str] = &[
    ADAPTER_BROTHER_RASTER,
    ADAPTER_EPSON_LABELWORKS,
    ADAPTER_BROTHER_QL,
    ADAPTER_BROTHER_QL2,
    ADAPTER_BROTHER_FBPL,
    ADAPTER_BROTHER_TDRJ,
    ADAPTER_BROTHER_VC500W,
];

/// Whether `adapter` is one of the platform's native label-printer adapters.
pub fn is_native_adapter(adapter: &str) -> bool {
    NATIVE_ADAPTERS.contains(&adapter)
}

/// Whether `adapter` participates in multi-device print pools and copy distribution.
pub fn supports_print_pool(adapter: &str) -> bool {
    matches!(adapter, ADAPTER_BROTHER_RASTER | ADAPTER_EPSON_LABELWORKS)
}

/// Whether `adapter` supports `cut_first_group_n` for mid-interval cut continuation.
pub fn supports_cut_first_group(adapter: &str) -> bool {
    matches!(adapter, ADAPTER_BROTHER_RASTER | ADAPTER_EPSON_LABELWORKS)
}

pub use crate::imaging::ColorCapability;
pub use brother::{
    BatteryFormat, Brother, BrotherFamily, Feed, LISTED, Listed, Series, StatusMask,
};
pub use epson::{Epson, EpsonFamily, EpsonHardware, EpsonSpeedSupport, EpsonStatusLayout};
pub use transport::{
    AgentIdentifiers, BleIdentifier, BluetoothClassicIdentifier, BrotherAgentIdentifiers,
    BrotherBleIdentifier, BrotherBluetoothClassicIdentifier, BrotherStatusIdentifier,
    BrotherUsbIdentifier, Connections, EpsonAgentIdentifiers, EpsonUsbIdentifier, UsbIdentifier,
    WifiDirectIdentifier, WifiDirectPasswordPolicy, WifiDirectProtocol,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    /// Printed on the real device through this platform.
    Device,
    /// Parameters from official references only; not yet confirmed on a device.
    Official,
}

#[derive(Debug, Clone)]
pub struct Model {
    pub adapter: &'static str,
    pub manufacturer: &'static str,
    pub name: &'static str,
    /// TCP port of the native network connection, or 0 for local-agent-only models.
    pub port: u16,
    /// Tape widths in millimetres that the native encoder accepts for this model.
    pub widths: &'static [u8],
    pub default_width: u8,
    pub proof: Proof,
    pub source: &'static str,
    pub profile: Profile,
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Profile {
    Brother(Brother),
    Epson(&'static Epson),
    BrotherQl(&'static brother_ql::QlModel),
    BrotherQl2(&'static brother_ql2::Ql2Model),
    BrotherFbpl(&'static brother_fbpl::FbplModelSpec),
    BrotherTdRj(&'static brother_tdrj::TdRjModel),
    BrotherVc500w(&'static brother_vc500w::Vc500wModel),
}

/// Platform ceiling on copies per native job.
pub const MAX_COPIES: u16 = 1000;

impl Model {
    pub const fn color_capability(&self) -> ColorCapability {
        match &self.profile {
            Profile::BrotherVc500w(_) => ColorCapability::FullColorRgb24,
            Profile::BrotherQl(ql) if ql.options.two_color_black_red => {
                ColorCapability::BiColorBlackRed
            }
            Profile::BrotherQl2(ql2) if ql2.options.two_color_black_red => {
                ColorCapability::BiColorBlackRed
            }
            _ => ColorCapability::Monochrome1Bit,
        }
    }

    pub fn brother(&self) -> Option<&Brother> {
        match &self.profile {
            Profile::Brother(profile) => Some(profile),
            _ => None,
        }
    }

    pub fn epson(&self) -> Option<&'static Epson> {
        match &self.profile {
            Profile::Epson(profile) => Some(profile),
            _ => None,
        }
    }

    pub fn brother_ql(&self) -> Option<&'static brother_ql::QlModel> {
        match &self.profile {
            Profile::BrotherQl(profile) => Some(profile),
            _ => None,
        }
    }

    pub fn brother_ql2(&self) -> Option<&'static brother_ql2::Ql2Model> {
        match &self.profile {
            Profile::BrotherQl2(profile) => Some(profile),
            _ => None,
        }
    }

    pub fn brother_fbpl(&self) -> Option<&'static brother_fbpl::FbplModelSpec> {
        match &self.profile {
            Profile::BrotherFbpl(profile) => Some(profile),
            _ => None,
        }
    }

    pub fn brother_tdrj(&self) -> Option<&'static brother_tdrj::TdRjModel> {
        match &self.profile {
            Profile::BrotherTdRj(profile) => Some(profile),
            _ => None,
        }
    }

    pub fn brother_vc500w(&self) -> Option<&'static brother_vc500w::Vc500wModel> {
        match &self.profile {
            Profile::BrotherVc500w(profile) => Some(profile),
            _ => None,
        }
    }

    /// Whether the model has a LAN or Wi-Fi connection that the server can reach directly.
    pub fn has_network(&self) -> bool {
        match &self.profile {
            Profile::Brother(profile) => profile.connections.has_network(),
            Profile::Epson(profile) => profile.connections.has_network(),
            Profile::BrotherQl(ql) => ql.is_networked(),
            Profile::BrotherQl2(ql2) => ql2.is_networked(),
            Profile::BrotherFbpl(spec) => spec.supports_network_transport(),
            Profile::BrotherTdRj(spec) => spec.can_use_network(),
            Profile::BrotherVc500w(spec) => spec.connections.has_network(),
        }
    }

    /// High-level media sizing model for UI and validation (`continuous_tape`, `dk_roll`, `ql2_roll`, `free_size`, `rd_paper`, `cz_roll`).
    pub fn media_model(&self) -> &'static str {
        match &self.profile {
            Profile::Brother(_) | Profile::Epson(_) => "continuous_tape",
            Profile::BrotherQl(_) => "dk_roll",
            Profile::BrotherQl2(_) => "ql2_roll",
            Profile::BrotherFbpl(_) => "free_size",
            Profile::BrotherTdRj(_) => "rd_paper",
            Profile::BrotherVc500w(_) => "cz_roll",
        }
    }

    /// Validates the static `media_width_mm` stored on a printer configuration.
    pub fn validate_configured_width(&self, width: Option<u8>) -> Result<()> {
        match &self.profile {
            Profile::Brother(_) | Profile::Epson(_) => {
                ensure!(
                    width.is_some_and(|w| self.widths.contains(&w)),
                    "请选择 {} 支持的带宽",
                    self.name
                );
                Ok(())
            }
            Profile::BrotherQl(ql) => {
                if let Some(w) = width {
                    let ok = self.widths.contains(&w)
                        || brother_ql::supported_media(ql)
                            .iter()
                            .any(|m| m.wire_width_mm == w || (m.width_mm.round() as u8) == w);
                    ensure!(ok, "请选择 {} 支持的带宽", self.name);
                }
                Ok(())
            }
            Profile::BrotherQl2(ql2) => {
                if let Some(w) = width {
                    let ok = self.widths.contains(&w)
                        || brother_ql2::find_continuous(ql2, w).is_ok()
                        || brother_ql2::supported_media(ql2)
                            .iter()
                            .any(|m| m.wire_width_mm == w || (m.width_mm.round() as u8) == w);
                    ensure!(ok, "请选择 {} 支持的带宽", self.name);
                }
                Ok(())
            }
            Profile::BrotherVc500w(_) => {
                if let Some(w) = width {
                    ensure!(self.widths.contains(&w), "请选择 {} 支持的带宽", self.name);
                }
                Ok(())
            }
            Profile::BrotherFbpl(_) => {
                ensure!(
                    width.is_none(),
                    "{} 按标签尺寸设定，无需配置固定带宽",
                    self.name
                );
                Ok(())
            }
            Profile::BrotherTdRj(_) => {
                ensure!(
                    width.is_none(),
                    "{} 按纸张规格设定，无需配置固定带宽",
                    self.name
                );
                Ok(())
            }
        }
    }

    /// Most copies one job may ask for on this model: the platform ceiling, or the series limit
    /// where the official software stops earlier.
    pub fn copies_max(&self) -> u16 {
        match &self.profile {
            Profile::Brother(brother) => brother.series.max_copies.min(MAX_COPIES),
            Profile::Epson(_) => MAX_COPIES,
            Profile::BrotherQl(ql) => ql.max_copies.min(MAX_COPIES),
            Profile::BrotherQl2(ql2) => ql2.max_copies.min(MAX_COPIES),
            Profile::BrotherFbpl(_) => brother_fbpl::MAX_COPIES.min(MAX_COPIES),
            Profile::BrotherTdRj(spec) => spec.limits.max_copies_spec.min(MAX_COPIES),
            Profile::BrotherVc500w(spec) => u16::from(spec.max_copies).min(MAX_COPIES),
        }
    }
}

pub fn all() -> &'static [Model] {
    static ALL: OnceLock<Vec<Model>> = OnceLock::new();
    ALL.get_or_init(|| {
        let ql = brother_ql_catalog::models();
        let ql2 = brother_ql2_catalog::models();
        let fbpl = brother_fbpl_catalog::models();
        let tdrj = brother_tdrj_catalog::models();
        let vc500w = brother_vc500w_catalog::models();
        let mut list = Vec::with_capacity(
            brother::MODELS.len()
                + ql.len()
                + ql2.len()
                + fbpl.len()
                + tdrj.len()
                + vc500w.len()
                + epson::MODELS.len(),
        );
        list.extend(brother::MODELS.iter().cloned());
        list.extend(ql);
        list.extend(ql2);
        list.extend(fbpl);
        list.extend(tdrj);
        list.extend(vc500w);
        list.extend(epson::MODELS.iter().cloned());
        list
    })
}

/// The entry for a configured printer.
pub fn find(adapter: &str, name: &str) -> Option<&'static Model> {
    all()
        .iter()
        .find(|model| model.adapter == adapter && model.name == name)
}

/// The entry for what a device calls itself, e.g. "Brother PT-P950NW", "Brother QL-820NWBc",
/// "Brother TD-4420TN", "EPSON LW-Z5000", or an IEEE-1284 model string such as
/// "K-SUN LABELShop(R) GR" or "Brother PT-P950".
pub fn identify(reported: &str) -> Option<&'static Model> {
    let reported = reported.trim();
    if let Some(found) = all().iter().find(|model| {
        let candidate = bare(reported, model.manufacturer);
        candidate.eq_ignore_ascii_case(model.name)
            || model
                .epson()
                .and_then(|e| e.agent_identifiers.usb)
                .is_some_and(|usb| candidate.eq_ignore_ascii_case(usb.device_id_model))
            || model
                .brother()
                .and_then(|b| b.agent_identifiers.usb)
                .and_then(|usb| usb.device_id_model)
                .is_some_and(|mdl| candidate.eq_ignore_ascii_case(mdl))
            || (model.brother().is_some()
                && brother::ALIASES.iter().any(|(alias, base)| {
                    *base == model.name && candidate.eq_ignore_ascii_case(alias)
                }))
            || (model.epson().is_some()
                && epson::ALIASES.iter().any(|(alias, base)| {
                    *base == model.name && candidate.eq_ignore_ascii_case(alias)
                }))
            || model
                .brother_ql()
                .is_some_and(|ql| ql.aliases.iter().any(|a| candidate.eq_ignore_ascii_case(a)))
    }) {
        return Some(found);
    }
    brother_fbpl::identify_model(reported)
        .and_then(|spec| find(ADAPTER_BROTHER_FBPL, spec.name))
        .or_else(|| {
            brother_tdrj::find_model(reported)
                .and_then(|spec| find(ADAPTER_BROTHER_TDRJ, spec.short_name))
        })
        .or_else(|| {
            let candidate = bare(reported, brother_vc500w::VC_500W.manufacturer);
            let serial_prefixed = candidate
                .get(..brother_vc500w::VC_500W.name.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(brother_vc500w::VC_500W.name))
                && candidate[brother_vc500w::VC_500W.name.len()..].starts_with(' ');
            (brother_vc500w::matches_model_name(reported) || serial_prefixed)
                .then(|| find(ADAPTER_BROTHER_VC500W, brother_vc500w::VC_500W.name))
                .flatten()
        })
}

/// What a device calls itself without its manufacturer, when it starts with that manufacturer.
fn bare<'a>(reported: &'a str, manufacturer: &str) -> &'a str {
    reported
        .get(..manufacturer.len())
        .filter(|make| make.eq_ignore_ascii_case(manufacturer))
        .map_or(reported, |_| reported[manufacturer.len()..].trim_start())
}

/// A recognised model that has no native connection yet.
pub fn listed(reported: &str) -> Option<&'static Listed> {
    let reported = reported.trim();
    LISTED.iter().find(|group| {
        let name = bare(reported, group.manufacturer);
        group.names.iter().any(|n| n.eq_ignore_ascii_case(name))
    })
}

/// The width on paper, in millimetres, of a registered tape/special-medium width code.
/// Brother registers 3.5 mm tape as 4, HS 3:1 5.2 / 11.2 mm as 5 / 11 (PT-P900) or 5 / 0x11
/// (PT-E310BT/E510/E560BT), HS 3:1 21.0 mm as 21 (PT-P900) or 0x21 (PT-E510/E560BT),
/// FLe 21 × 45 mm and HS 3:1 31.0 mm as 21 / 31, and PVC tubes (2.5–6.5 mm diameter) as 25..=65.
pub fn width_mm(adapter: &str, width: u8) -> f64 {
    if adapter == "brother_raster" {
        if let Some(pvc) = crate::protocol::brother::options::pvc_tube_size(width) {
            return f64::from(pvc.diameter_mm);
        }
        match width {
            4 => 3.5,
            5 => 5.2,
            11 | 0x11 => 11.2,
            0x21 => 21.0,
            _ => f64::from(width),
        }
    } else if adapter == ADAPTER_BROTHER_QL2 && matches!(width, 103 | 104) {
        103.6
    } else {
        f64::from(width)
    }
}

/// The Brother series of a configured printer.
pub fn brother_series(name: &str) -> Option<&'static Series> {
    find("brother_raster", name)?.brother().map(|b| b.series)
}

/// The Brother P-touch entry (`series_code = 0x30`) whose status block carries this model code.
pub fn brother_by_code(code: u8) -> Option<&'static Model> {
    brother_by_status_codes(0x30, code)
}

/// The Brother entry whose status block carries both `series_code` (byte 3) and `model_code` (byte 4).
pub fn brother_by_status_codes(series_code: u8, model_code: u8) -> Option<&'static Model> {
    all().iter().find(|model| match &model.profile {
        Profile::Brother(b) => b.series_code == series_code && b.model_code == model_code,
        Profile::BrotherQl(ql) => ql.series_code == series_code && ql.model_code == model_code,
        Profile::BrotherQl2(ql2) => ql2.series_code == series_code && ql2.model_code == model_code,
        Profile::BrotherFbpl(spec) => {
            spec.identifiers.series_code == series_code && spec.identifiers.model_code == model_code
        }
        Profile::BrotherTdRj(spec) => {
            spec.series_code == series_code && spec.model_code == model_code
        }
        Profile::Epson(_) | Profile::BrotherVc500w(_) => false,
    })
}

/// The table as the web client and the community see it: the models with a native encoder, then
/// the recognised models without one (`"native": false`, grouped by family).
pub fn table() -> Value {
    let native = all().iter().map(|model| {
        let requires_local_agent = !model.has_network();
        let (
            hardware_group,
            protocol_family,
            connections,
            agent_identifiers,
            series,
            resolution_dpi,
            note,
        ) = match &model.profile {
            Profile::Brother(b) => (
                Some(b.hardware_group),
                Some(b.series.family.id()),
                Some(b.connections),
                serde_json::to_value(b.agent_identifiers).unwrap_or(Value::Null),
                Some(b.series.name),
                Some(b.series.head_dpi),
                requires_local_agent.then_some("需通过代理接入"),
            ),
            Profile::Epson(e) => (
                Some(e.hardware_group),
                Some(e.family.id()),
                Some(e.connections),
                serde_json::to_value(e.agent_identifiers).unwrap_or(Value::Null),
                Some(e.series_label),
                Some(u32::from(e.resolution_dpi)),
                requires_local_agent.then_some("需通过代理接入"),
            ),
            Profile::BrotherQl(ql) => (
                Some(brother_ql_catalog::hardware_group(ql)),
                Some(BrotherFamily::QlG.id()),
                Some(ql.connections),
                serde_json::to_value(ql.agent_identifiers).unwrap_or(Value::Null),
                Some(brother_ql_catalog::series_label(ql)),
                Some(ql.head_dpi),
                requires_local_agent.then_some("需通过代理接入"),
            ),
            Profile::BrotherQl2(ql2) => (
                Some(brother_ql2_catalog::hardware_group(ql2)),
                Some(BrotherFamily::Ql2Bson.id()),
                Some(ql2.connections),
                serde_json::to_value(ql2.agent_identifiers).unwrap_or(Value::Null),
                Some(brother_ql2_catalog::series_label(ql2)),
                Some(ql2.head_dpi),
                requires_local_agent.then_some("需通过代理接入"),
            ),
            Profile::BrotherFbpl(spec) => (
                Some(brother_fbpl_catalog::hardware_group(spec)),
                Some(BrotherFamily::FbplSeries43.id()),
                Some(spec.connections),
                serde_json::to_value(spec.identifiers).unwrap_or(Value::Null),
                Some(brother_fbpl_catalog::series_label(spec)),
                Some(u32::from(spec.resolution_dpi)),
                requires_local_agent.then_some("需通过代理接入"),
            ),
            Profile::BrotherTdRj(spec) => (
                Some(brother_tdrj_catalog::hardware_group(spec)),
                Some(brother_tdrj_catalog::protocol_family(spec).id()),
                Some(spec.connections),
                brother_tdrj_catalog::agent_identifiers_json(spec),
                Some(brother_tdrj_catalog::series_label(spec)),
                Some(u32::from(spec.resolution_dpi)),
                brother_tdrj_catalog::note_for(spec),
            ),
            Profile::BrotherVc500w(spec) => (
                Some(brother_vc500w_catalog::hardware_group(spec)),
                Some(BrotherFamily::VcZink.id()),
                Some(spec.connections),
                serde_json::to_value(spec.agent_identifiers).unwrap_or(Value::Null),
                Some(brother_vc500w_catalog::series_label(spec)),
                Some(313_u32),
                None,
            ),
        };
        let mut row = json!({
            "native": true,
            "adapter": model.adapter,
            "manufacturer": model.manufacturer,
            "model": model.name,
            "port": if model.has_network() { json!(model.port) } else { Value::Null },
            "widths": model.widths,
            // The same widths as they are on paper.
            "widths_mm": model.widths.iter().map(|width| width_mm(model.adapter, *width)).collect::<Vec<_>>(),
            // Clarifying labels for special-medium-only widths; null for plain tape widths.
            "width_labels": model.widths.iter().map(|width| {
                model.brother().and_then(|b| b.series.width_label(*width))
            }).collect::<Vec<_>>(),
            "default_width": model.default_width,
            "color_capability": model.color_capability(),
            "media_model": model.media_model(),
            "proof": model.proof,
            "source": model.source,
            "series": series,
            "copies_max": model.copies_max(),
            // Dots per inch across the tape.
            "resolution_dpi": resolution_dpi,
            "requires_local_agent": requires_local_agent,
            "note": note,
            "hardware_group": hardware_group,
            "protocol_family": protocol_family,
            "connections": connections,
            "agent_identifiers": agent_identifiers,
            "device_settings": model.epson().and_then(|e| {
                e.supports_device_settings().then(|| {
                    json!({
                        "half_cut_depth": e.device_setting_half_cut_depth,
                        "power_off": e.device_setting_power_off,
                        "half_cut_depth_guide": e.half_cut_depth_guide,
                        "half_cut_test_print": e.half_cut && e.device_setting_half_cut_depth,
                    })
                })
            }),
        });
        if model.brother().is_some() {
            let aliases: Vec<&str> = brother::ALIASES
                .iter()
                .filter(|(_, base)| *base == model.name)
                .map(|(alias, _)| *alias)
                .collect();
            if !aliases.is_empty() {
                row["aliases"] = json!(aliases);
            }
        }
        if model.epson().is_some() {
            let aliases: Vec<&str> = epson::ALIASES
                .iter()
                .filter(|(_, base)| *base == model.name)
                .map(|(alias, _)| *alias)
                .collect();
            if !aliases.is_empty() {
                row["aliases"] = json!(aliases);
            }
        }
        if let Some(ql) = model.brother_ql() {
            row["aliases"] = json!(ql.aliases);
            row["supported_media"] = brother_ql_catalog::supported_media_json(ql);
        }
        if let Some(ql2) = model.brother_ql2() {
            row["media_support"] = json!(ql2.media_support);
            row["supported_media"] = brother_ql2_catalog::supported_media_json(ql2);
            row["ql2_hardware"] = brother_ql2_catalog::hardware_json(ql2);
        }
        if let Some(spec) = model.brother_fbpl() {
            row["size_bounds"] = brother_fbpl_catalog::size_bounds_json(spec);
            row["fbpl_hardware"] = brother_fbpl_catalog::hardware_json(spec);
        }
        if let Some(spec) = model.brother_tdrj() {
            let aliases = brother_tdrj_catalog::aliases_for(spec);
            if !aliases.is_empty() {
                row["aliases"] = json!(aliases);
            }
            row["supported_media"] = brother_tdrj_catalog::supported_media_json(spec);
            row["tdrj_hardware"] = brother_tdrj_catalog::hardware_json(spec);
        }
        if let Some(spec) = model.brother_vc500w() {
            row["supported_media"] = brother_vc500w_catalog::supported_media_json(spec);
            row["vc500w_hardware"] = brother_vc500w_catalog::hardware_json(spec);
        }
        row
    });
    let listed = LISTED.iter().flat_map(|group| {
        group.names.iter().map(move |name| {
            json!({
                "native": false,
                "manufacturer": group.manufacturer,
                "model": name,
                "family": group.family,
                "note": group.note,
                "source": group.source,
            })
        })
    });
    native.chain(listed).collect()
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
