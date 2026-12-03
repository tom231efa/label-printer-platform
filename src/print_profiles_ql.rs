//! Brother QL (`ql-g`) print profiles, option validation, capabilities, and media signature.
//!
//! Black/red two-color printing (`w 01 / w 02`) is supported on QL-800 / QL-810W / QL-820NWB when
//! a 62 mm continuous black/red roll (`DK-2251`) is hardware-detected or operator-confirmed.
use crate::{
    imaging::{BicolorSeparationMode, ColorCapability},
    label_types,
    model::Printer,
    native_payload,
    print_profiles::{LabelShape, OptionSupport, PrintOptionField, PrintProfile, copies_max},
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_ql::{
        self, QlCompression, QlMedia, QlMediaKind, QlMediaShape, QlModel, QlPrintOptions,
        QlResolution, QlStatus,
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

pub(crate) fn ql_model(printer: &Printer) -> Result<&'static QlModel> {
    crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_ql)
        .context("不支持该机型")
}

pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let ql = ql_model(printer)?;
    let mut support = OptionSupport::from_fields(&[
        CutEveryN,
        MarginMm,
        Mirror,
        ReverseOrder,
        MediaCode,
        CutAtEnd,
    ]);
    support.set(TwoColor, ql.options.two_color_black_red);
    support.set(BicolorDither, ql.options.two_color_black_red);
    Ok(support)
}

pub(crate) fn effective_option_support(
    printer: &Printer,
    settings: &PrintSettings,
) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let mut support = model_option_support(printer)?;
    let media = resolve_media(printer, settings).ok();
    let two_color_supported = color_capability(printer) == ColorCapability::BiColorBlackRed
        && media.is_none_or(|m| m.two_color_capable);
    support.set(TwoColor, two_color_supported);
    support.set(BicolorDither, two_color_supported);
    support.set(MarginMm, !media.is_some_and(QlMedia::is_die_cut));
    Ok(support)
}

/// Active 62 mm roll classification for a Brother QL-8xx printer:
/// `"dk_2251_bicolor"`, `"dk_2205_mono"`, or `"unknown"`.
pub fn roll_media_kind(printer: &Printer) -> &'static str {
    let Some(ql) = ql_model(printer).ok() else {
        return "unknown";
    };
    if !ql.options.two_color_black_red {
        return "unknown";
    }
    let loaded = &printer.capabilities["loaded_media"];
    let is_62mm_continuous = loaded["kind"].as_str() == Some("continuous")
        && loaded["matched_code"].as_str() == Some("62");
    if !is_62mm_continuous {
        return "unknown";
    }
    if loaded["two_color_detected"] == true {
        return "dk_2251_bicolor";
    }
    match printer.capabilities["roll_media_kind"].as_str() {
        Some("dk_2251_bicolor") => "dk_2251_bicolor",
        Some("dk_2205_mono") => "dk_2205_mono",
        _ => "unknown",
    }
}

/// True when a QL-8xx printer currently has a 62 mm continuous roll loaded that hardware status
/// alone did not flag as two-color, allowing one-time operator confirmation (`DK-2251` vs `DK-2205`).
pub fn is_roll_media_confirmable(printer: &Printer) -> bool {
    let Some(ql) = ql_model(printer).ok() else {
        return false;
    };
    if !ql.options.two_color_black_red {
        return false;
    }
    let loaded = &printer.capabilities["loaded_media"];
    loaded["kind"].as_str() == Some("continuous")
        && loaded["matched_code"].as_str() == Some("62")
        && loaded["two_color_detected"] != true
}

/// Effective color capability of a Brother QL printer given its model and loaded 62 mm roll state.
pub fn color_capability(printer: &Printer) -> ColorCapability {
    if roll_media_kind(printer) == "dk_2251_bicolor" {
        ColorCapability::BiColorBlackRed
    } else {
        ColorCapability::Monochrome1Bit
    }
}

fn margin_to_dots(value: Option<f64>, dpi: u32, default: u16) -> Result<u16> {
    let dots = value.map_or(f64::from(default), |mm| {
        (mm * f64::from(dpi) / 25.4).round()
    });
    ensure!(
        dots.is_finite() && (0.0..=f64::from(u16::MAX)).contains(&dots),
        "设备边距超出范围"
    );
    Ok(dots as u16)
}

/// Resolves the active DK medium from explicit `settings.media_code`, live device `loaded_media`,
/// configured `media_width_mm`, or the 62 mm continuous fallback.
pub fn resolve_media(printer: &Printer, settings: &PrintSettings) -> Result<&'static QlMedia> {
    let ql = ql_model(printer)?;
    if let Some(code) = settings.media_code.as_deref() {
        return brother_ql::find_media(ql, code);
    }
    if let Some(code) = printer.capabilities["loaded_media"]["matched_code"]
        .as_str()
        .filter(|s| !s.is_empty())
        && let Ok(media) = brother_ql::find_media(ql, code)
    {
        return Ok(media);
    }
    if let Some(width) = printer.config.media_width_mm {
        if let Ok(media) = brother_ql::find_continuous(ql, width) {
            return Ok(media);
        }
        if let Some(media) = brother_ql::supported_media(ql)
            .into_iter()
            .find(|m| m.wire_width_mm == width || (m.width_mm.round() as u8) == width)
        {
            return Ok(media);
        }
    }
    brother_ql::find_media(ql, "62")
}

/// Public Brother QL option builder supporting monochrome and QL-8xx 62 mm black/red printing.
pub fn ql_options(
    settings: &PrintSettings,
    printer: &Printer,
) -> Result<(&'static QlMedia, QlPrintOptions)> {
    ql_options_with_two_color(settings, printer, settings.two_color == Some(true))
}

/// Brother QL option builder with explicit two-color control.
pub fn ql_options_with_two_color(
    settings: &PrintSettings,
    printer: &Printer,
    two_color: bool,
) -> Result<(&'static QlMedia, QlPrintOptions)> {
    let ql = ql_model(printer)?;
    let support = model_option_support(printer)?;
    settings.validate_shape()?;
    support.validate_unsupported(settings)?;
    if !two_color {
        ensure!(
            settings.two_color != Some(true) && settings.bicolor_dither != Some(true),
            "当前模式不支持黑红打印设置"
        );
    }

    let media = resolve_media(printer, settings)?;
    if two_color {
        ensure!(ql.options.two_color_black_red, "该机型不支持黑红打印");
        ensure!(media.two_color_capable, "仅 62 mm 连续卷支持黑红打印");
        match roll_media_kind(printer) {
            "dk_2251_bicolor" => {}
            "dk_2205_mono" => bail!("当前为黑白卷，不可黑红打印"),
            _ => bail!("请先确认已装载 62 mm 黑红卷"),
        }
    }
    let (resolution, quality_priority) = match settings.mode {
        PrintMode::Standard => (QlResolution::Standard, false),
        PrintMode::HighQuality => (QlResolution::Standard, true),
        PrintMode::HighResolution => (QlResolution::HighResolution, false),
        _ => bail!("该机型不支持该打印模式"),
    };
    let bicolor_mode = if two_color && settings.bicolor_dither == Some(true) {
        BicolorSeparationMode::Dither
    } else {
        BicolorSeparationMode::Threshold
    };
    let (auto_cut, cut_every, cut_at_end) = match settings.cut_mode {
        CutMode::EachLabel => (true, 1, settings.cut_at_end.unwrap_or(true)),
        CutMode::EveryN => {
            let max_n = ql.options.cut_every_max;
            let n = u8::try_from(settings.cut_every_n.context("缺少切割间隔")?)
                .ok()
                .filter(|&v| v >= 1 && v <= max_n)
                .with_context(|| format!("{}间隔切割须在 1 到 {max_n} 张之间", ql.name))?;
            (true, n, settings.cut_at_end.unwrap_or(true))
        }
        CutMode::AfterJob => {
            ensure!(settings.cut_at_end != Some(false), "结束后切断不能关闭切断");
            (false, 0, true)
        }
        CutMode::None => {
            ensure!(
                settings.cut_at_end != Some(true),
                "不切割不能开启结束后切断"
            );
            (false, 0, false)
        }
    };
    let compression = if ql.protocol.supports_compression {
        QlCompression::Tiff
    } else {
        QlCompression::None
    };
    let mut options = QlPrintOptions {
        resolution,
        auto_cut,
        cut_every,
        cut_at_end,
        two_color,
        bicolor_mode,
        quality_priority,
        mirror: settings.mirror,
        compression,
        margin_dots: None,
        auto_status_notify: true,
        reset_mode_at_job_end: ql.protocol.reset_mode_at_job_end,
        copies: 1,
    };
    let feed = options.feed(ql)?;
    if media.is_die_cut() {
        let required_dots = options.resolved_margin_dots(ql, media)?;
        let required_mm = f64::from(required_dots) * 25.4 / f64::from(feed.feed_dpi);
        if let Some(mm) = settings.margin_mm {
            if required_dots > 0 {
                ensure!(
                    mm == 0.0 || (mm - required_mm).abs() < 0.1,
                    "该标签边距固定为 {required_mm:.1} mm"
                );
            } else {
                ensure!(mm == 0.0, "模切标签边距固定为 0");
            }
        }
        options.margin_dots = Some(required_dots);
    } else {
        let dots = margin_to_dots(settings.margin_mm, feed.feed_dpi, feed.margin_dots.0)?;
        options.margin_dots = Some(dots);
    }
    options.validate(ql, media)?;
    Ok((media, options))
}

fn shape_str(shape: QlMediaShape) -> &'static str {
    match shape {
        QlMediaShape::Continuous => "continuous",
        QlMediaShape::Rectangular => "rectangular",
        QlMediaShape::Round => "round",
    }
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let ql = ql_model(printer)?;
    let (media, options) = ql_options(settings, printer)?;
    let feed = options.feed(ql)?;
    let (min_len, max_len) = options.raster_limits(ql, media)?;
    let margin_dots = options.resolved_margin_dots(ql, media)?;
    let (min_margin, max_margin) = if media.is_die_cut() {
        (margin_dots, margin_dots)
    } else {
        feed.margin_dots
    };
    let total_max = if media.is_die_cut() {
        max_len
    } else {
        feed.length_dots.1
    };
    let label = match settings.mode {
        PrintMode::Standard => "标准",
        PrintMode::HighQuality => "高品质",
        PrintMode::HighResolution => "高分辨率",
        _ => unreachable!(),
    };
    let cross_min_margin_mm = f64::from(media.width_offset_dots) * 25.4 / f64::from(ql.head_dpi);
    let length_offset_mm = media
        .is_die_cut()
        .then(|| f64::from(media.length_offset_dots) * 25.4 / f64::from(ql.head_dpi));
    let center_hole_no_print_mm = brother_ql::media_center_hole_no_print_mm(media.code);
    let label_shape = (media.shape == QlMediaShape::Round).then(|| {
        center_hole_no_print_mm.map_or_else(LabelShape::round, LabelShape::round_with_center_hole)
    });
    let mut limitations = Vec::new();
    if media.is_die_cut() {
        if margin_dots > 0 {
            let fixed_mm = f64::from(margin_dots) * 25.4 / f64::from(feed.feed_dpi);
            limitations.push(format!("固定尺寸，边距 {fixed_mm:.1} mm"));
        } else {
            limitations.push("固定尺寸模切，边距为 0".into());
        }
    }
    if let Some(hole) = center_hole_no_print_mm {
        limitations.push(format!("中心 {hole:.0} mm 为孔位禁印区"));
    }
    if settings.mode == PrintMode::HighResolution {
        limitations.push("高分辨率打印".into());
    }
    if options.two_color {
        limitations.push("黑红卷仅支持标准模式".into());
    }
    let profile_color = if options.two_color {
        ColorCapability::BiColorBlackRed
    } else {
        ColorCapability::Monochrome1Bit
    };
    Ok(PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: settings.mode,
        label: label.into(),
        feed_dpi: feed.feed_dpi,
        head_dpi: ql.head_dpi,
        printable_height_points: media.printable_pins,
        min_length_dots: min_len,
        max_length_dots: max_len.min(crate::imaging::MAX_EDGE),
        total_max_length_dots: total_max,
        margin_dots,
        min_margin_dots: min_margin,
        max_margin_dots: max_margin,
        actual_margin_mm: f64::from(margin_dots) * 25.4 / f64::from(feed.feed_dpi),
        tape_width_mm: media.width_mm,
        cross_min_margin_mm,
        limitations,
        upright_bitmap: false,
        dots_per_mm: None,
        label_width_mm: Some(media.width_mm),
        label_length_mm: media.length_mm,
        media_code: Some(media.code.to_owned()),
        media_shape: Some(shape_str(media.shape).to_owned()),
        length_offset_mm,
        center_hole_no_print_mm,
        max_bitmap_width_dots: None,
        max_bitmap_height_dots: None,
        color_capability: profile_color,
        dynamic_geometry: false,
        label_shape,
    })
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    let media = resolve_media(printer, &PrintSettings::default())?;
    let mut settings = PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: CutMode::EachLabel,
        cut_at_end: Some(true),
        media_code: Some(media.code.to_owned()),
        ..Default::default()
    };
    let prof = profile(printer, &settings)?;
    settings.margin_mm = Some(prof.actual_margin_mm);
    Ok(settings)
}

pub fn resolve(
    printer: &Printer,
    mut settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    if settings.mode == PrintMode::Default {
        settings.mode = PrintMode::Standard;
    }
    if settings.two_color == Some(true) {
        settings.bicolor_dither.get_or_insert(false);
    }
    if settings.media_code.is_none() {
        let media = resolve_media(printer, &settings)?;
        settings.media_code = Some(media.code.to_owned());
    }
    match settings.cut_mode {
        CutMode::EachLabel | CutMode::EveryN => {
            settings.cut_at_end.get_or_insert(true);
        }
        CutMode::AfterJob => {
            if settings.cut_at_end.is_none() {
                settings.cut_at_end = Some(true);
            }
        }
        CutMode::None => {
            if settings.cut_at_end.is_none() {
                settings.cut_at_end = Some(false);
            }
        }
    }
    let prof = profile(printer, &settings)?;
    let mut norm = effective_option_support(printer, &settings)?;
    norm.allow(PrintOptionField::MarginMm);
    norm.normalize_unset_unsupported(&mut settings);
    if settings.two_color != Some(true) && settings.bicolor_dither == Some(false) {
        settings.bicolor_dither = None;
    }
    settings.margin_mm = Some(prof.actual_margin_mm);
    Ok((settings, prof))
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    let ql = ql_model(printer)?;
    let (media, options) = ql_options(settings, printer)?;
    let status: QlStatus =
        serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
    brother_ql::check_ready_for(&status, ql, media)?;
    let mut warnings = Vec::new();
    if !options.two_color
        && (status.is_two_color_roll() || roll_media_kind(printer) == "dk_2251_bicolor")
    {
        warnings.push("当前装载黑红卷，将按黑白打印".into());
    }
    Ok(warnings)
}

pub fn media_signature(printer: &Printer) -> Result<Option<String>> {
    let cap = &printer.capabilities;
    if cap.is_null()
        || !matches!(
            cap["source"].as_str(),
            Some("brother_ql_status" | "brother_ql_agent_usb" | "brother_ql_agent_bt")
        )
    {
        return Ok(None);
    }
    let status: QlStatus =
        serde_json::from_value(cap.clone()).context("缺少设备耗材状态，请先同步")?;
    let Some(kind) = QlMediaKind::from_status_code(status.media_type) else {
        return Ok(None);
    };
    let kind_tag = roll_media_kind(printer);
    let is_dt = brother_ql::is_dt_status_code(status.media_type);
    let fields = if kind_tag != "unknown" {
        json!([
            "brother_ql",
            status.series_code,
            status.model_code,
            kind,
            status.media_width_code,
            status.media_length_code,
            kind_tag
        ])
    } else if is_dt {
        json!([
            "brother_ql",
            status.series_code,
            status.model_code,
            kind,
            status.media_width_code,
            status.media_length_code,
            "dt"
        ])
    } else {
        json!([
            "brother_ql",
            status.series_code,
            status.model_code,
            kind,
            status.media_width_code,
            status.media_length_code
        ])
    };
    Ok(Some(crate::model::digest_hex(&serde_json::to_vec(
        &fields,
    )?)))
}

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let ql = ql_model(printer)?;
    let default_settings = defaults(printer)?;
    let support = effective_option_support(printer, &default_settings)?;
    let eff_cap = color_capability(printer);
    let kind_tag = roll_media_kind(printer);
    let confirmable = is_roll_media_confirmable(printer);
    let two_color_supported = support.supports(PrintOptionField::TwoColor);
    let mut modes = vec![PrintMode::Standard, PrintMode::HighQuality];
    if ql.high_res_feed.is_some() {
        modes.push(PrintMode::HighResolution);
    }
    let mut profiles = Vec::with_capacity(modes.len());
    for mode in &modes {
        let base = PrintSettings {
            mode: *mode,
            margin_mm: None,
            ..default_settings.clone()
        };
        let mut prof = profile(printer, &base)?;
        if *mode == PrintMode::Standard && two_color_supported {
            prof.color_capability = ColorCapability::BiColorBlackRed;
        }
        profiles.push(prof);
    }
    let default_profile = profiles
        .iter()
        .find(|p| p.id == default_settings.mode)
        .context("默认模式缺失")?;
    let loaded_matched = printer.capabilities["loaded_media"]["matched_code"]
        .as_str()
        .is_some_and(|s| !s.is_empty());
    let two_color_detected = printer.capabilities["loaded_media"]["two_color_detected"] == true;
    let mut warnings: Vec<String> = Vec::new();
    if two_color_detected {
        warnings.push("检测到黑红卷，支持黑红或黑白打印".into());
    }
    let std_opts = QlPrintOptions::default();
    let std_feed_dpi = f64::from(ql.standard_feed.feed_dpi);
    let media_choices: Vec<Value> = brother_ql::supported_media(ql)
        .into_iter()
        .map(|m| {
            let fixed_margin_dots_300 = m
                .is_die_cut()
                .then(|| std_opts.resolved_margin_dots(ql, m).unwrap_or(0));
            let fixed_margin_mm =
                fixed_margin_dots_300.map(|dots| f64::from(dots) * 25.4 / std_feed_dpi);
            json!({
                "code": m.code,
                "name": m.name,
                "kind": m.kind,
                "kind_label": m.kind.label(),
                "shape": m.shape,
                "label_shape": (m.shape == QlMediaShape::Round).then(|| {
                    brother_ql::media_center_hole_no_print_mm(m.code)
                        .map_or_else(LabelShape::round, LabelShape::round_with_center_hole)
                }),
                "width_mm": m.width_mm,
                "length_mm": m.length_mm,
                "printable_pins": m.printable_pins,
                "printable_length_dots_300": m.printable_length_dots_300,
                "width_offset_dots": m.width_offset_dots,
                "length_offset_dots": m.length_offset_dots,
                "fixed_margin_dots_300": fixed_margin_dots_300,
                "fixed_margin_mm": fixed_margin_mm,
                "center_hole_no_print_mm": brother_ql::media_center_hole_no_print_mm(m.code),
            })
        })
        .collect();
    let continuous_min = f64::from(ql.standard_feed.margin_dots.0) * 25.4 / std_feed_dpi;
    let continuous_max =
        (f64::from(ql.standard_feed.margin_dots.1) * 25.4 / std_feed_dpi).min(127.0);
    let margin_field = if !support.supports(PrintOptionField::MarginMm) {
        let fixed_mm = default_profile.actual_margin_mm;
        let note = if default_profile.margin_dots > 0 {
            format!("该标签边距固定为 {fixed_mm:.1} mm")
        } else {
            "模切标签边距固定为 0".into()
        };
        json!({
            "supported": false,
            "adjustable": false,
            "fixed": fixed_mm,
            "min": fixed_mm,
            "max": fixed_mm,
            "continuous_min": continuous_min,
            "continuous_max": continuous_max,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "reason": note,
            "note": note
        })
    } else {
        let min_margin =
            f64::from(default_profile.min_margin_dots) * 25.4 / f64::from(default_profile.feed_dpi);
        let max_margin = (f64::from(default_profile.max_margin_dots) * 25.4
            / f64::from(default_profile.feed_dpi))
        .min(127.0);
        json!({
            "supported": true,
            "adjustable": true,
            "min": min_margin,
            "max": max_margin,
            "continuous_min": continuous_min,
            "continuous_max": continuous_max,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "note": "设备边距将自动调整"
        })
    };
    let two_color_reason = if !ql.options.two_color_black_red {
        "该机型不支持黑红打印"
    } else if kind_tag == "dk_2205_mono" {
        "当前为黑白卷，不可黑红打印"
    } else if confirmable {
        "请先确认已装载 62 mm 黑红卷"
    } else {
        "仅 62 mm 连续黑红卷支持黑红打印"
    };
    let fields = json!({
        "mode": {"supported": true, "values": modes},
        "two_color_modes": {
            "supported": two_color_supported,
            "values": if two_color_supported { json!(["standard"]) } else { json!([]) }
        },
        "two_color": if support.supports(PrintOptionField::TwoColor) {
            json!({"supported": true})
        } else {
            json!({"supported": false, "reason": two_color_reason})
        },
        "bicolor_dither": if support.supports(PrintOptionField::BicolorDither) {
            json!({"supported": true})
        } else {
            json!({"supported": false, "reason": two_color_reason})
        },
        "density": {"supported": support.supports(PrintOptionField::Density), "min": 0, "max": 0, "step": 1, "reason": "该机型不支持独立浓度设置"},
        "cut_mode": {"supported": true, "values": ["each_label", "after_job", "every_n", "none"]},
        "cut_every_n": {"supported": support.supports(PrintOptionField::CutEveryN), "min": 1, "max": ql.options.cut_every_max, "step": 1, "reason": "不支持间隔切割"},
        "cut_at_end": {"supported": support.supports(PrintOptionField::CutAtEnd)},
        "half_cut": {"supported": support.supports(PrintOptionField::HalfCut), "reason": "该机型不支持半切"},
        "half_cut_continuous": {"supported": support.supports(PrintOptionField::ContinuousHalfCut), "reason": "该机型不支持连续半切"},
        "half_cut_error_detection": {"supported": support.supports(PrintOptionField::HalfCutErrorDetection), "reason": "该机型不支持半切异常检测"},
        "drop_stop": {"supported": support.supports(PrintOptionField::DropStop), "reason": "该机型不支持智能感应裁切"},
        "chain_print": {"supported": support.supports(PrintOptionField::ChainPrint), "reason": "该机型不支持链式打印"},
        "special_tape_no_cut": {"supported": support.supports(PrintOptionField::SpecialTapeNoCut), "reason": "该机型不支持特殊色带（不剪切）"},
        "margin_mm": margin_field,
        "mirror": {"supported": support.supports(PrintOptionField::Mirror)},
        "reverse_order": {"supported": support.supports(PrintOptionField::ReverseOrder)},
        "collate": {"supported": true},
        "tiling": super::tiling_field(printer, &default_settings),
        "media_code": {
            "supported": support.supports(PrintOptionField::MediaCode),
            "locked": loaded_matched,
            "values": media_choices,
        },
        "expected_media_type": {"supported": support.supports(PrintOptionField::ExpectedMediaType), "values": []},
        "acknowledge_media_recommendations": {"supported": support.supports(PrintOptionField::AcknowledgeMediaRecommendations), "reason": "无需确认"},
    });
    Ok(json!({
        "adapter": printer.config.adapter,
        "model": printer.config.model,
        "native": true,
        "color_capability": eff_cap,
        "roll_media_kind": kind_tag,
        "roll_media_confirmable": confirmable,
        "default_settings": default_settings,
        "modes": profiles,
        "loaded_media": label_types::media(printer),
        "device_maintenance": Value::Null,
        "recommendations": {"settings": {}, "requires_ack_if_overridden": false},
        "material_constraints": Value::Null,
        "warnings": warnings,
        "fields": fields,
        "configuration_sources": ["device", "last_used", "current"],
        "copies": {"min": 1, "max": copies_max(printer), "max_output_pages": 1000},
        "limits": {
            "max_source_pages": native_payload::MAX_SOURCE_PAGES,
            "max_png_bytes": native_payload::max_page_bytes_for(eff_cap),
            "max_source_bytes": eff_cap.max_source_bytes(),
            "max_encoded_bytes": 67_108_864
        }
    }))
}
