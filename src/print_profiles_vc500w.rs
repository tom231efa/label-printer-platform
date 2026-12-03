//! Brother VC-500W (`vc-zink`) print profiles, strict option validation, capabilities, and
//! media signature.
//!
//! Only official VC-500W options are opened:
//! - `mode`: `vivid` (default) or `standard` (wire `color`); `bw` and all other modes are rejected.
//! - `brightness`: `-3..=3` (default `0`).
//! - `color_balance`: `[r, g, b]` each `-3..=3` (default `[0, 0, 0]`).
//! - `cut_mode`: `each_label` with `half_cut: false` (`full`) or `half_cut: true` (`half`).
//! - `copies`: `1..=99` (collated; non-last physical labels forced to `half`).
use crate::{
    imaging::{ColorCapability, MAX_COLOR_SOURCE_BYTES, MAX_EDGE},
    label_types,
    model::Printer,
    native_payload,
    print_profiles::{
        LabelShape, LabelShapeKind, ManualCutLineShape, ManualCutLinesSpec, OptionSupport,
        PrintOptionField, PrintProfile, copies_max,
    },
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_vc500w::{
        self, VC500W_MAX_ADJUSTMENT_STEP, VC500W_MIN_ADJUSTMENT_STEP, Vc500wConfig, Vc500wCutMode,
        Vc500wOrientation, Vc500wPrintMode, Vc500wPrintOptions, Vc500wRoll, Vc500wStatus,
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

const NOMINAL_DPI: u32 = 313;
const VC500W_CUT_LINE_MIN_EDGE_INSET_MM: f64 = 1.0;

pub(crate) fn model_option_support() -> OptionSupport {
    use PrintOptionField::*;
    OptionSupport::from_fields(&[HalfCut, Brightness, ColorBalance])
}

fn vc500w_label_shape() -> LabelShape {
    LabelShape {
        manual_cut_lines: Some(ManualCutLinesSpec {
            supported: true,
            shapes: vec![
                ManualCutLineShape::Rectangle,
                ManualCutLineShape::RoundedRectangle,
                ManualCutLineShape::Circle,
                ManualCutLineShape::Triangle,
                ManualCutLineShape::Hexagon,
                ManualCutLineShape::Star,
                ManualCutLineShape::Line,
            ],
            min_edge_inset_mm: Some(VC500W_CUT_LINE_MIN_EDGE_INSET_MM),
        }),
        ..LabelShape::new(LabelShapeKind::Continuous)
    }
}

/// Reads the last observed `/config.xml` snapshot from `printer.capabilities`, if synced.
pub fn live_config(printer: &Printer) -> Option<Vc500wConfig> {
    serde_json::from_value(printer.capabilities["config"].clone()).ok()
}

/// Reads the last observed `/status.xml` snapshot from `printer.capabilities`, if synced.
pub fn live_status(printer: &Printer) -> Option<Vc500wStatus> {
    serde_json::from_value(printer.capabilities.clone()).ok()
}

/// Resolves the active CZ roll from live `/config.xml`, falling back to configured `media_width_mm`
/// or the default 50 mm roll (`CZ-1005`) before the first sync.
pub fn active_roll(printer: &Printer) -> &'static Vc500wRoll {
    if let Some(cfg) = live_config(printer)
        && let Some(roll) = cfg.loaded_roll()
    {
        return roll;
    }
    if let Some(width) = printer.config.media_width_mm
        && let Some(roll) = brother_vc500w::find_roll_by_width_mm(width)
    {
        return roll;
    }
    brother_vc500w::find_roll_by_width_mm(brother_vc500w::VC_500W.default_width_mm)
        .expect("default VC-500W roll exists")
}

/// Infers `(orientation, includes_overprint_bleed)` for one source PNG of dimensions `(w, h)`
/// against the live roll and device resolution.
pub fn infer_page_geometry_hint(
    src_width: u32,
    src_height: u32,
    roll: &'static Vc500wRoll,
    crossweb_dpi: u32,
    lpi: u32,
) -> (Vc500wOrientation, bool) {
    let base_dpi = crossweb_dpi.max(lpi);
    let wire_width = (roll.effective_width_inches() * base_dpi as f32) as u32;
    if wire_width > 0 {
        if src_height == wire_width {
            return (Vc500wOrientation::Landscape, true);
        }
        if src_width == wire_width {
            return (Vc500wOrientation::Portrait, true);
        }
    }
    let orientation = if src_height > src_width {
        Vc500wOrientation::Portrait
    } else {
        Vc500wOrientation::Landscape
    };
    (orientation, false)
}

/// Strictly validates `settings` for Brother VC-500W and builds wire [`Vc500wPrintOptions`].
/// Unsupported options are explicitly rejected rather than silently ignored.
pub fn vc500w_options(settings: &PrintSettings) -> Result<Vc500wPrintOptions> {
    settings.validate_shape()?;
    model_option_support().validate_unsupported(settings)?;
    ensure!(
        settings.cut_mode == CutMode::EachLabel,
        "该机型仅支持全切或半切"
    );

    let mode = match settings.mode {
        PrintMode::Vivid => Vc500wPrintMode::Vivid,
        PrintMode::Standard => Vc500wPrintMode::Standard,
        _ => bail!("该机型仅支持鲜艳或标准模式"),
    };
    let brightness_step = settings.brightness.unwrap_or(0);
    let [red_step, green_step, blue_step] = settings.color_balance.unwrap_or([0, 0, 0]);
    let cut_mode = if settings.half_cut {
        Vc500wCutMode::Half
    } else {
        Vc500wCutMode::Full
    };
    let options = Vc500wPrintOptions {
        mode,
        brightness_step,
        red_step,
        green_step,
        blue_step,
        cut_mode,
        copies: 1,
    };
    options.validate()?;
    Ok(options)
}

fn mode_dpi(printer: &Printer, mode: Vc500wPrintMode) -> (u32, u32) {
    if let Some(cfg) = live_config(printer)
        && cfg.crossweb_dpi > 0
        && let Ok(resolved) = cfg.resolve_mode(mode)
    {
        return (cfg.crossweb_dpi, resolved.lpi);
    }
    (NOMINAL_DPI, NOMINAL_DPI)
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let options = vc500w_options(settings)?;
    let roll = active_roll(printer);
    let (head_dpi, feed_dpi) = mode_dpi(printer, options.mode);
    let base_dpi = head_dpi.max(feed_dpi);
    let wire_width = ((roll.effective_width_inches() * base_dpi as f32) as u32).max(1);
    let min_len = ((roll.min_length_mm / 25.4) * f64::from(feed_dpi))
        .floor()
        .max(1.0) as u32;
    let max_len = (((roll.max_length_mm / 25.4) * f64::from(feed_dpi)).floor() as u32)
        .min(MAX_EDGE)
        .max(min_len);
    let label = match settings.mode {
        PrintMode::Vivid => "鲜艳",
        PrintMode::Standard => "标准",
        _ => unreachable!(),
    };
    Ok(PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: settings.mode,
        label: label.into(),
        feed_dpi,
        head_dpi,
        printable_height_points: wire_width,
        min_length_dots: min_len,
        max_length_dots: max_len,
        total_max_length_dots: max_len,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        actual_margin_mm: 0.0,
        tape_width_mm: roll.physical_width_mm,
        cross_min_margin_mm: 0.0,
        limitations: vec!["多张打印时非末张自动半切".into()],
        upright_bitmap: false,
        dots_per_mm: None,
        label_width_mm: Some(roll.physical_width_mm),
        label_length_mm: None,
        media_code: Some(roll.part_number.to_owned()),
        media_shape: Some("continuous".into()),
        length_offset_mm: None,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: Some(MAX_EDGE),
        max_bitmap_height_dots: Some(MAX_EDGE),
        color_capability: ColorCapability::FullColorRgb24,
        dynamic_geometry: true,
        label_shape: Some(vc500w_label_shape()),
    })
}

pub fn defaults(_printer: &Printer) -> Result<PrintSettings> {
    Ok(PrintSettings {
        mode: PrintMode::Vivid,
        cut_mode: CutMode::EachLabel,
        half_cut: false,
        collate: true,
        brightness: Some(0),
        color_balance: Some([0, 0, 0]),
        ..Default::default()
    })
}

/// Resolves defaults (`Default -> Vivid`, `brightness -> 0`, `color_balance -> [0,0,0]`,
/// `collate -> true`) while strictly rejecting every unsupported option.
pub fn resolve(
    printer: &Printer,
    mut settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    if settings.mode == PrintMode::Default {
        settings.mode = PrintMode::Vivid;
    }
    if settings.brightness.is_none() {
        settings.brightness = Some(0);
    }
    if settings.color_balance.is_none() {
        settings.color_balance = Some([0, 0, 0]);
    }
    settings.collate = true;
    let p = profile(printer, &settings)?;
    model_option_support().normalize_unset_unsupported(&mut settings);
    Ok((settings, p))
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    let options = vc500w_options(settings)?;
    let cfg = live_config(printer).context("请先同步设备状态")?;
    let status = live_status(printer).context("请先同步设备状态")?;
    ensure!(
        brother_vc500w::matches_model_name(&cfg.model_name)
            || brother_vc500w::matches_mdns_name(&cfg.model_name),
        "设备型号与登记机型不符"
    );
    brother_vc500w::check_ready(&status, Some(&cfg))?;
    let _ = cfg.loaded_roll().context("未装标签卷或不支持该卷规格")?;
    let _ = cfg.resolve_mode(options.mode)?;
    let mut warnings = Vec::new();
    if status.is_low_media() {
        warnings.push("标签卷余量不足，请及时备卷".into());
    }
    Ok(warnings)
}

/// Media signature hashes loaded cassette identity and device resolution modes, deliberately
/// excluding dynamic `<remain>` inches so remaining-length changes never invalidate a preview.
pub fn media_signature(printer: &Printer) -> Result<Option<String>> {
    let Some(cfg) = live_config(printer) else {
        return Ok(None);
    };
    let Some(cassette_type) = cfg.media_feature.cassette_type.as_deref() else {
        return Ok(None);
    };
    if cassette_type.trim().is_empty() {
        return Ok(None);
    }
    let modes: Vec<Value> = cfg
        .media_modes
        .iter()
        .map(|m| json!([m.mode, m.speed, m.lpi]))
        .collect();
    let fields = json!(["brother_vc500w", cassette_type, cfg.crossweb_dpi, modes,]);
    Ok(Some(crate::model::digest_hex(&serde_json::to_vec(
        &fields,
    )?)))
}

fn available_modes(printer: &Printer) -> Vec<PrintMode> {
    if let Some(cfg) = live_config(printer) {
        let mut modes = Vec::new();
        for (wire, mode) in [
            (Vc500wPrintMode::Vivid, PrintMode::Vivid),
            (Vc500wPrintMode::Standard, PrintMode::Standard),
        ] {
            if cfg
                .media_modes
                .iter()
                .any(|entry| entry.mode.as_supported_print_mode() == Some(wire))
            {
                modes.push(mode);
            }
        }
        if !modes.is_empty() {
            return modes;
        }
    }
    vec![PrintMode::Vivid, PrintMode::Standard]
}

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let modes = available_modes(printer);
    let mut default_settings = defaults(printer)?;
    if !modes.contains(&default_settings.mode) {
        default_settings.mode = modes[0];
    }
    let mut profiles = Vec::with_capacity(modes.len());
    for mode in &modes {
        let s = PrintSettings {
            mode: *mode,
            ..default_settings.clone()
        };
        profiles.push(profile(printer, &s)?);
    }
    let status = live_status(printer);
    let cfg = live_config(printer);
    let mut warnings = Vec::new();
    if status.as_ref().is_some_and(Vc500wStatus::is_low_media) {
        warnings.push("标签卷余量不足，请及时备卷");
    }
    let remain_inches = status.as_ref().and_then(|s| s.remain_inches);
    let low_media_warning = status.as_ref().is_some_and(Vc500wStatus::is_low_media);
    let support = model_option_support();
    Ok(json!({
        "adapter": printer.config.adapter,
        "model": printer.config.model,
        "native": true,
        "color_capability": ColorCapability::FullColorRgb24,
        "dynamic_geometry": true,
        "crossweb_dpi": cfg.as_ref().map(|c| c.crossweb_dpi),
        "remain_inches": remain_inches,
        "low_media_warning": low_media_warning,
        "default_settings": default_settings,
        "modes": profiles,
        "loaded_media": label_types::media(printer),
        "device_maintenance": Value::Null,
        "recommendations": {"settings": {}, "requires_ack_if_overridden": false},
        "material_constraints": Value::Null,
        "warnings": warnings,
        "fields": {
            "mode": {"supported": true, "values": modes},
            "density": {"supported": support.supports(PrintOptionField::Density), "reason": "该机型不支持独立浓度设置"},
            "cut_mode": {"supported": true, "values": ["each_label"]},
            "cut_every_n": {"supported": support.supports(PrintOptionField::CutEveryN), "reason": "该机型不支持间隔切割"},
            "half_cut": {"supported": support.supports(PrintOptionField::HalfCut), "reason": "开启后使用手动滑动裁切"},
            "half_cut_continuous": {"supported": support.supports(PrintOptionField::ContinuousHalfCut), "reason": "该机型不支持连续半切"},
            "half_cut_error_detection": {"supported": support.supports(PrintOptionField::HalfCutErrorDetection), "reason": "该机型不支持半切异常检测"},
            "drop_stop": {"supported": support.supports(PrintOptionField::DropStop), "reason": "该机型不支持智能感应裁切"},
            "chain_print": {"supported": support.supports(PrintOptionField::ChainPrint), "reason": "该机型不支持链式打印"},
            "special_tape_no_cut": {"supported": support.supports(PrintOptionField::SpecialTapeNoCut), "reason": "该机型不支持特殊色带（不剪切）"},
            "margin_mm": {"supported": support.supports(PrintOptionField::MarginMm), "adjustable": false, "min": 0.0, "max": 0.0, "reason": "边距由画布自动处理"},
            "mirror": {"supported": support.supports(PrintOptionField::Mirror), "reason": "该机型不支持镜像打印"},
            "reverse_order": {"supported": support.supports(PrintOptionField::ReverseOrder), "reason": "该机型不支持逆序打印"},
            "collate": {"supported": true, "fixed": true},
            "brightness": {
                "supported": support.supports(PrintOptionField::Brightness),
                "min": VC500W_MIN_ADJUSTMENT_STEP,
                "max": VC500W_MAX_ADJUSTMENT_STEP,
                "step": 1,
            },
            "color_balance": {
                "supported": support.supports(PrintOptionField::ColorBalance),
                "min": VC500W_MIN_ADJUSTMENT_STEP,
                "max": VC500W_MAX_ADJUSTMENT_STEP,
                "step": 1,
            },
            "two_color": {"supported": support.supports(PrintOptionField::TwoColor), "reason": "VC-500W 为彩色机型"},
            "bicolor_dither": {"supported": support.supports(PrintOptionField::BicolorDither), "reason": "VC-500W 为彩色机型"},
            "tiling": {"supported": false, "reason": "彩色连续卷不支持分片"},
            "expected_media_type": {"supported": support.supports(PrintOptionField::ExpectedMediaType), "values": []},
            "acknowledge_media_recommendations": {"supported": support.supports(PrintOptionField::AcknowledgeMediaRecommendations), "reason": "当前耗材无额外要求，无需确认"},
        },
        "configuration_sources": ["device", "last_used", "current"],
        "copies": {"min": 1, "max": copies_max(printer), "max_output_pages": 1000},
        "limits": {
            "max_source_pages": native_payload::MAX_SOURCE_PAGES,
            "max_png_bytes": native_payload::max_page_bytes_for(ColorCapability::FullColorRgb24),
            "max_source_bytes": MAX_COLOR_SOURCE_BYTES,
            "max_encoded_bytes": brother_vc500w::MAX_JOB_UNIQUE_ENCODED_BYTES,
        },
    }))
}
