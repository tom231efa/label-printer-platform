use crate::{
    model::Printer,
    print_settings::{PrintMode, PrintSettings},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[path = "print_profiles_brother.rs"]
mod brother_profiles;
#[path = "print_profiles_epson.rs"]
mod epson_profiles;
#[path = "print_profiles_fbpl.rs"]
mod fbpl_profiles;
#[path = "print_profiles_ql2.rs"]
mod ql2_profiles;
#[path = "print_profiles_ql.rs"]
mod ql_profiles;
#[path = "print_profiles_shape.rs"]
mod shape;
#[path = "print_profiles_signature.rs"]
mod signature;
#[path = "print_profiles_support.rs"]
mod support;
#[path = "print_profiles_tdrj.rs"]
mod tdrj_profiles;
#[path = "print_profiles_tiling.rs"]
mod tiling_profiles;
#[path = "print_profiles_vc500w.rs"]
mod vc500w_profiles;

pub use brother_profiles::brother_options;
pub use epson_profiles::epson_options;
pub(crate) use epson_profiles::pre_print_cut_support as epson_pre_print_cut_support;
pub use fbpl_profiles::{fbpl_options, parse_speed as fbpl_parse_speed};
pub use ql_profiles::{
    color_capability as ql_color_capability,
    is_roll_media_confirmable as ql_is_roll_media_confirmable, ql_options,
    ql_options_with_two_color, resolve_media as ql_resolve_media,
    roll_media_kind as ql_roll_media_kind,
};
pub use ql2_profiles::{
    color_capability as ql2_color_capability, ql2_options, ql2_options_with_two_color,
    resolve_media as ql2_resolve_media,
};
pub use shape::{
    CenterHole, FoldLine, FoldLineStyle, FolderTabSpec, KeepoutEnforcement, KeepoutZone,
    KeepoutZoneKind, LabelShape, LabelShapeKind, LabelTails, LaminateZone, ManualCutLineShape,
    ManualCutLinesSpec, MultiColumnLayout, ShapeAxis, ShapeCircle, ShapeEdge, ShapeRect,
};
pub use signature::media_signature;
pub(crate) use signature::validate_media_signature;
pub use support::{
    OptionSupport, PrintOptionField, adapt_for_model, adapt_for_printer, adapt_for_queued,
    is_effectively_set, is_effectively_unset,
};
pub use tdrj_profiles::tdrj_options;
pub use tiling_profiles::{TilingSupport, tiling_field, tiling_support, validate_tiling};
pub use vc500w_profiles::{
    infer_page_geometry_hint as vc500w_infer_page_geometry_hint, live_config as vc500w_live_config,
    live_status as vc500w_live_status, vc500w_options,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintProfile {
    pub adapter: String,
    pub model: String,
    pub id: PrintMode,
    pub label: String,
    pub feed_dpi: u32,
    pub head_dpi: u32,
    pub printable_height_points: u32,
    pub min_length_dots: u32,
    pub max_length_dots: u32,
    pub total_max_length_dots: u32,
    pub margin_dots: u16,
    pub min_margin_dots: u16,
    pub max_margin_dots: u16,
    pub actual_margin_mm: f64,
    pub tape_width_mm: f64,
    pub cross_min_margin_mm: f64,
    pub limitations: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upright_bitmap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dots_per_mm: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_width_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_length_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_offset_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_hole_no_print_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bitmap_width_dots: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bitmap_height_dots: Option<u32>,
    #[serde(default)]
    pub color_capability: crate::imaging::ColorCapability,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dynamic_geometry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_shape: Option<LabelShape>,
}

/// Concise Chinese warning emitted when live-probed tape width differs from registered config.
pub const REGISTERED_WIDTH_MISMATCH_WARNING: &str = "装载与登记带宽不符";

pub fn width(printer: &Printer) -> Result<u8> {
    printer.config.media_width_mm.context("缺少带宽配置")
}

fn brother_width_supported(
    model: &str,
    series: &crate::models::Series,
    media_type: Option<u8>,
    w: u8,
) -> bool {
    use crate::protocol::brother;
    if w == 0 {
        return false;
    }
    if series.tape(w).is_ok() {
        return true;
    }
    if (media_type.is_none() || media_type == Some(0x13))
        && series.fle.is_some_and(|fle| fle.width_code == w)
    {
        return true;
    }
    if (media_type.is_none() || media_type == Some(0x12))
        && brother::options::supports_pvc_tube_model(model)
        && brother::options::pvc_tube_size(w).is_some()
    {
        return true;
    }
    if let Some(kind @ (0x11 | 0x17)) = media_type {
        return brother::options::supports_tube_model(model, kind) && series.tube(kind, w).is_ok();
    }
    if media_type.is_none() {
        return series.tubes.iter().any(|tubes| {
            brother::options::supports_tube_model(model, tubes.media_type)
                && tubes.size(w).is_some()
        });
    }
    false
}

/// Live-probed tape width code for tape-cassette adapters (`brother_raster`, `epson_labelworks`)
/// when the device reported a valid consumable for this model.
pub fn observed_width(printer: &Printer) -> Option<u8> {
    match printer.config.adapter.as_str() {
        "brother_raster" => {
            let series = crate::models::brother_series(&printer.config.model)?;
            if printer.capabilities["source"] == "brother_web" {
                let w_mm = printer.capabilities["width_mm"].as_f64()?;
                if !w_mm.is_finite() || w_mm <= 0.0 {
                    return None;
                }
                let model = crate::models::find("brother_raster", &printer.config.model)?;
                let code = model.widths.iter().copied().find(|&c| {
                    (crate::models::width_mm("brother_raster", c) - w_mm).abs() < 0.05
                })?;
                return brother_width_supported(&printer.config.model, series, None, code)
                    .then_some(code);
            }
            let status = serde_json::from_value::<crate::protocol::brother::BrotherStatus>(
                printer.capabilities.clone(),
            )
            .ok()?;
            // Dual-bay PVC models (PT-E800T/E800TK/E850TKW) report the TZe tape bay on
            // `media_width_code` even while the PVC tube bay is ready and configured for PVC.
            if status.media_type != 0x12
                && printer.config.media_width_mm.is_some_and(|cfg| {
                    crate::protocol::brother::options::supports_pvc_tube_model(
                        &printer.config.model,
                    ) && crate::protocol::brother::options::pvc_tube_size(cfg).is_some()
                })
                && crate::protocol::brother::status::tube_bay_status(&status)
                    .is_some_and(|bay| bay.ready_for_pvc())
            {
                return None;
            }
            let code = status.media_width_code;
            brother_width_supported(&printer.config.model, series, Some(status.media_type), code)
                .then_some(code)
        }
        "epson_labelworks" => {
            let status = serde_json::from_value::<crate::protocol::epson::EpsonStatus>(
                printer.capabilities.clone(),
            )
            .ok()?;
            if status.model != printer.config.model {
                return None;
            }
            let w = status.media_width_mm?;
            status.validate_width(w).ok()?;
            Some(w)
        }
        _ => None,
    }
}

/// Single source of truth for editing/capability tape width: prefers live-probed consumable width
/// when valid for the model, falling back to registered `printer.config.media_width_mm`.
pub fn effective_width(printer: &Printer) -> Result<u8> {
    match observed_width(printer) {
        Some(w) => Ok(w),
        None => width(printer),
    }
}

/// Returns `Some((observed, registered))` when live-probed width conflicts with registered config.
pub fn registered_width_mismatch(printer: &Printer) -> Option<(u8, u8)> {
    let observed = observed_width(printer)?;
    let registered = printer.config.media_width_mm?;
    (observed != registered).then_some((observed, registered))
}

/// Copies one job may ask for: the platform's limit, or the model's where its official software
/// stops earlier.
pub fn copies_max(printer: &Printer) -> u16 {
    crate::models::find(&printer.config.adapter, &printer.config.model)
        .map_or(crate::models::MAX_COPIES, crate::models::Model::copies_max)
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::profile(printer, settings),
        "epson_labelworks" => epson_profiles::profile(printer, settings),
        "brother_ql" => ql_profiles::profile(printer, settings),
        "brother_ql2" => ql2_profiles::profile(printer, settings),
        "brother_fbpl" => fbpl_profiles::profile(printer, settings),
        "brother_tdrj" => tdrj_profiles::profile(printer, settings),
        "brother_vc500w" => vc500w_profiles::profile(printer, settings),
        _ => bail!("该接入方式不支持高级打印"),
    }
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::defaults(printer),
        "epson_labelworks" => epson_profiles::defaults(printer),
        "brother_ql" => ql_profiles::defaults(printer),
        "brother_ql2" => ql2_profiles::defaults(printer),
        "brother_fbpl" => fbpl_profiles::defaults(printer),
        "brother_tdrj" => tdrj_profiles::defaults(printer),
        "brother_vc500w" => vc500w_profiles::defaults(printer),
        _ => bail!("该接入方式不支持高级打印"),
    }
}

/// Clears fields belonging only to other adapter families (used exclusively on internal
/// adaptation paths such as print-pool candidate rerouting, auto-configuration, and legacy
/// preference/job recovery). Direct client submissions never call this; they reject unsupported
/// non-default options instead.
pub fn drop_foreign_options(adapter: &str, settings: &mut PrintSettings) {
    support::drop_foreign_for_adapter(adapter, settings);
}

/// Model-level [`OptionSupport`] derived from the same family rules as `capabilities`.
pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::model_option_support(printer),
        "epson_labelworks" => epson_profiles::model_option_support(printer),
        "brother_ql" => ql_profiles::model_option_support(printer),
        "brother_ql2" => ql2_profiles::model_option_support(printer),
        "brother_fbpl" => fbpl_profiles::model_option_support(printer),
        "brother_tdrj" => tdrj_profiles::model_option_support(printer),
        "brother_vc500w" => Ok(vc500w_profiles::model_option_support()),
        _ => bail!("该接入方式不支持高级打印"),
    }
}

/// Effective model + loaded/selected-media [`OptionSupport`] shared by `capabilities`, direct
/// validation, and internal preference adaptation.
pub(crate) fn effective_option_support(
    printer: &Printer,
    settings: &PrintSettings,
) -> Result<OptionSupport> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::effective_option_support(printer, settings),
        "epson_labelworks" => epson_profiles::effective_option_support(printer, settings),
        "brother_ql" => ql_profiles::effective_option_support(printer, settings),
        "brother_ql2" => ql2_profiles::effective_option_support(printer, settings),
        "brother_fbpl" => fbpl_profiles::effective_option_support(printer, settings),
        "brother_tdrj" => tdrj_profiles::effective_option_support(printer, settings),
        "brother_vc500w" => Ok(vc500w_profiles::model_option_support()),
        _ => bail!("该接入方式不支持高级打印"),
    }
}

/// Resolve defaults BEFORE preview. The resolved settings travel with the queued job.
pub fn resolve(
    printer: &Printer,
    settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::resolve(printer, settings),
        "epson_labelworks" => epson_profiles::resolve(printer, settings),
        "brother_ql" => ql_profiles::resolve(printer, settings),
        "brother_ql2" => ql2_profiles::resolve(printer, settings),
        "brother_fbpl" => fbpl_profiles::resolve(printer, settings),
        "brother_tdrj" => tdrj_profiles::resolve(printer, settings),
        "brother_vc500w" => vc500w_profiles::resolve(printer, settings),
        _ => bail!("该接入方式不支持高级打印"),
    }
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::validate_media(printer, settings),
        "epson_labelworks" => epson_profiles::validate_media(printer, settings),
        "brother_ql" => ql_profiles::validate_media(printer, settings),
        "brother_ql2" => ql2_profiles::validate_media(printer, settings),
        "brother_fbpl" => fbpl_profiles::validate_media(printer, settings),
        "brother_tdrj" => tdrj_profiles::validate_media(printer, settings),
        "brother_vc500w" => vc500w_profiles::validate_media(printer, settings),
        _ => bail!("不支持该接入方式"),
    }
}

pub fn capabilities(printer: &Printer) -> Result<Value> {
    match printer.config.adapter.as_str() {
        "brother_raster" => brother_profiles::capabilities(printer),
        "epson_labelworks" => epson_profiles::capabilities(printer),
        "brother_ql" => ql_profiles::capabilities(printer),
        "brother_ql2" => ql2_profiles::capabilities(printer),
        "brother_fbpl" => fbpl_profiles::capabilities(printer),
        "brother_tdrj" => tdrj_profiles::capabilities(printer),
        "brother_vc500w" => vc500w_profiles::capabilities(printer),
        _ => bail!("该接入方式不支持高级打印"),
    }
}
