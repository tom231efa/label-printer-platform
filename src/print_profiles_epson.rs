//! Epson LabelWorks (`epson_labelworks`) print profiles, option validation, capabilities, and media checks.
#[path = "print_profiles_epson_capabilities.rs"]
mod caps;

pub use caps::capabilities;

use crate::{
    model::Printer,
    models::{Epson, EpsonFamily},
    print_profiles::{
        FoldLine, FoldLineStyle, LabelShape, LabelShapeKind, LaminateZone, OptionSupport,
        PrintOptionField, PrintProfile, ShapeAxis, ShapeRect,
    },
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::epson,
};
use anyhow::{Context, Result, bail, ensure};

pub(crate) fn model_option_support_for(device: &Epson) -> OptionSupport {
    use PrintOptionField::*;
    let mut support = OptionSupport::from_fields(&[
        Density,
        CutEveryN,
        CutFirstGroupN,
        Mirror,
        ReverseOrder,
        ExpectedMediaType,
        AcknowledgeMediaRecommendations,
        PrePrintCut,
    ]);
    support.set(HalfCut, device.half_cut);
    support.set(
        ContinuousHalfCut,
        device.half_cut && device.continuous_half_cut,
    );
    support.set(HalfCutErrorDetection, device.half_cut_error_detection);
    support.set(DropStop, device.drop_stop);
    let has_die_cut_align = matches!(device.family, EpsonFamily::L4_78b | EpsonFamily::Usb20bZ900);
    support.set(DieCutWidthOffset, has_die_cut_align);
    support.set(DieCutLengthOffset, has_die_cut_align);
    support
}

pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    Ok(model_option_support_for(epson::profile(
        &printer.config.model,
    )?))
}

pub(crate) fn die_cut_alignment_supported(
    device: &Epson,
    width: u8,
    media_type: u8,
    status: Option<&epson::EpsonStatus>,
) -> bool {
    match device.family {
        EpsonFamily::L4_78b => {
            media_type == 151
                && status.is_some_and(|s| epson::options::supports_die_cut_alignment(device, s))
        }
        EpsonFamily::Usb20bZ900 => {
            epson::options::codec_z900::die_cut_spec(width, media_type).is_some()
        }
        _ => false,
    }
}

/// Single source of truth for Epson `pre_print_cut` support shared across capabilities,
/// validation, and auto-configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PrePrintCutSupport {
    pub supported: bool,
    pub reason: Option<&'static str>,
}

pub(crate) fn pre_print_cut_support(
    device: &Epson,
    width_mm: Option<u8>,
    media_type: u8,
    status: Option<&epson::EpsonStatus>,
    cut_mode: CutMode,
) -> PrePrintCutSupport {
    let selected_full_cut = !matches!(media_type, 146 | 147 | 150);
    let loaded_full_cut = status
        .and_then(|s| epson::options::MediaConstraints::from_status(s).ok())
        .is_none_or(|c| c.full_cut_allowed);
    if !selected_full_cut || !loaded_full_cut {
        return PrePrintCutSupport {
            supported: false,
            reason: Some("当前耗材不支持裁切"),
        };
    }
    let fixed_length = epson::options::precut::is_fixed_length_media(
        device,
        width_mm.unwrap_or(0),
        media_type,
        status,
    );
    if fixed_length {
        return PrePrintCutSupport {
            supported: false,
            reason: Some("模切耗材不支持打印前裁切"),
        };
    }
    if cut_mode == CutMode::None {
        return PrePrintCutSupport {
            supported: false,
            reason: Some("不切割不支持打印前裁切"),
        };
    }
    PrePrintCutSupport {
        supported: true,
        reason: None,
    }
}

pub(crate) fn effective_option_support(
    printer: &Printer,
    settings: &PrintSettings,
) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let device = epson::profile(&printer.config.model)?;
    let mut support = model_option_support_for(device);
    let status = serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()).ok();
    let media_type = settings
        .expected_media_type
        .or_else(|| status.as_ref().map(|s| s.media_type))
        .unwrap_or(0);
    support.set(
        AcknowledgeMediaRecommendations,
        device.extended_status || media_type == 1,
    );
    let w_opt = super::effective_width(printer).ok();
    let align_ok =
        w_opt.is_some_and(|w| die_cut_alignment_supported(device, w, media_type, status.as_ref()));
    support.set(DieCutWidthOffset, align_ok);
    support.set(DieCutLengthOffset, align_ok);
    let pre_cut = pre_print_cut_support(
        device,
        w_opt,
        media_type,
        status.as_ref(),
        settings.cut_mode,
    );
    if let Some(ref st) = status
        && let Ok(constraints) = epson::options::MediaConstraints::from_status(st)
    {
        let allowed_cuts = epson::options::allowed_cut_modes(
            &constraints,
            epson::options::big_roll_spec_from_status(st),
        );
        let winder_installed = st.raw_fields.get("TWS") == Some(&1);
        let each_label_cut = allowed_cuts.contains(&epson::options::CutMode::EachLabel);
        let every_n = allowed_cuts.contains(&epson::options::CutMode::EveryN);
        support.set(CutEveryN, every_n);
        support.set(CutFirstGroupN, every_n);
        support.set(HalfCut, constraints.half_cut_allowed);
        support.set(
            ContinuousHalfCut,
            constraints.half_cut_allowed && device.continuous_half_cut,
        );
        support.set(
            HalfCutErrorDetection,
            epson::options::supports_half_cut_error_detection(device, &constraints),
        );
        support.set(
            DropStop,
            device.drop_stop && constraints.full_cut_allowed && each_label_cut && !winder_installed,
        );
    }
    support.set(PrePrintCut, pre_cut.supported);
    Ok(support)
}

/// `model` is the configured model: it decides the resolution and which options exist.
pub fn epson_options(
    model: &str,
    settings: &PrintSettings,
) -> Result<epson::options::EpsonOptions> {
    use epson::options::{CutMode as EpsonCut, EpsonOptions, Speed};
    let device = epson::profile(model)?;
    let mut support = model_option_support_for(device);
    support.set(
        PrintOptionField::AcknowledgeMediaRecommendations,
        device.extended_status || settings.expected_media_type == Some(1),
    );
    settings.validate_shape()?;
    // Epson Label Editor 2.11 uses the official term "余白"; non-Epson families keep "边距".
    ensure!(
        settings.margin_mm.is_none_or(|v| v == 0.0),
        "余白请在布局中设置"
    );
    support.validate_unsupported(settings)?;
    if settings.pre_print_cut.is_some() {
        let pre_cut = pre_print_cut_support(
            device,
            None,
            settings.expected_media_type.unwrap_or(0),
            None,
            settings.cut_mode,
        );
        ensure!(
            pre_cut.supported,
            "{}",
            pre_cut.reason.unwrap_or("当前耗材不支持打印前裁切")
        );
    }
    let speed = match (device.speed_support, settings.mode) {
        (crate::models::EpsonSpeedSupport::Fixed, PrintMode::Standard) => Speed::High,
        (crate::models::EpsonSpeedSupport::Fixed, _) => bail!("该机型仅支持标准模式"),
        (_, PrintMode::Fast) => Speed::High,
        (_, PrintMode::Medium) => Speed::Middle,
        (_, PrintMode::Slow) => Speed::Low,
        _ => bail!(
            "该机型仅支持{}",
            if device.middle_speed {
                "高速、中速和低速"
            } else {
                "高速和低速"
            }
        ),
    };
    let cut_mode = match settings.cut_mode {
        CutMode::EachLabel => EpsonCut::EachLabel,
        CutMode::AfterJob => EpsonCut::AfterJob,
        CutMode::EveryN => EpsonCut::EveryN,
        CutMode::None => EpsonCut::None,
    };
    let options = EpsonOptions {
        speed,
        density: settings.density.unwrap_or(0),
        cut_mode,
        cut_every_n: settings.cut_every_n,
        cut_first_group_n: settings.cut_first_group_n,
        half_cut: settings.half_cut,
        half_cut_continuous: settings.half_cut_continuous,
        half_cut_error_detection: settings.half_cut_error_detection,
        drop_stop: settings.drop_stop,
        pre_print_cut: settings.pre_print_cut.unwrap_or(true),
        mirror: settings.mirror,
        reverse_order: false,
        acknowledge_media_recommendations: settings.acknowledge_media_recommendations,
        die_cut_width_offset: settings.die_cut_width_offset.unwrap_or(0),
        die_cut_length_offset: settings.die_cut_length_offset.unwrap_or(0),
        expected_media_type: settings.expected_media_type,
    };
    options.validate(1, 1)?;
    options.validate_model(device)?;
    Ok(options)
}

struct EpsonMediaGeometry {
    height: u32,
    min_length_dots: u32,
    max_length_dots: u32,
    total_max_length_dots: u32,
    cross_min_margin_mm: f64,
    label_width_mm: Option<f64>,
    label_length_mm: Option<f64>,
    length_offset_mm: Option<f64>,
    label_shape: Option<LabelShape>,
}

fn resolve_media_geometry(
    device: &Epson,
    w: u8,
    dpi: u32,
    tape_mm: f64,
    max_length: u32,
    media_type: u8,
    status: Option<&epson::EpsonStatus>,
) -> Result<EpsonMediaGeometry> {
    let base_height = epson::printable_height(device, w)?;
    let base_cross = ((tape_mm - f64::from(base_height) * 25.4 / f64::from(dpi)) / 2.0).max(0.0);
    let mut g = EpsonMediaGeometry {
        height: base_height,
        min_length_dots: 1,
        max_length_dots: max_length.min(crate::imaging::MAX_EDGE),
        total_max_length_dots: max_length,
        cross_min_margin_mm: base_cross,
        label_width_mm: None,
        label_length_mm: None,
        length_offset_mm: None,
        label_shape: None,
    };
    if device.family == EpsonFamily::L2Pro100_12b {
        let pro_opt_precut = media_type == 0
            && status.is_some_and(|s| s.raw_fields.get("PRO_OPT").is_some_and(|v| v & 0x80 != 0));
        if let Ok(spec) = epson::options::codec_l2::media_spec(w, media_type, pro_opt_precut) {
            g.height = spec.printable_height;
            g.cross_min_margin_mm = spec.cross_margin_mm;
            if let Some(fixed) = spec.fixed_length_dots {
                g.min_length_dots = fixed;
                g.max_length_dots = fixed;
                g.total_max_length_dots = fixed;
                g.label_width_mm = spec.label_width_mm;
                g.label_length_mm = spec.label_length_mm;
                g.length_offset_mm = spec.feed_offset_mm;
                g.label_shape = Some(LabelShape::new(LabelShapeKind::Rectangular));
            } else if spec.is_tube {
                g.label_shape = Some(LabelShape::new(LabelShapeKind::Tube));
            }
        }
        return Ok(g);
    }
    if device.family == EpsonFamily::L4_78b
        && media_type == 151
        && let Some(spec) = status.and_then(epson::options::big_roll_spec_from_status)
    {
        g.height = spec.printable_height;
        g.min_length_dots = spec.fixed_length_dots;
        g.max_length_dots = spec.fixed_length_dots;
        g.total_max_length_dots = spec.fixed_length_dots;
        g.label_width_mm = Some(spec.label_width_mm);
        g.label_length_mm = Some(spec.label_length_mm);
        let print_len_mm = f64::from(spec.fixed_length_dots) * 25.4 / f64::from(dpi);
        g.length_offset_mm = Some(((spec.label_length_mm - print_len_mm) / 2.0).max(0.0));
        if let Some(white_mm) = spec.white_cross_mm {
            g.cross_min_margin_mm = 0.0;
            let mut shape = LabelShape::new(LabelShapeKind::SelfLaminating);
            shape.laminate_zone = Some(LaminateZone {
                region: ShapeRect {
                    cross_start_mm: Some(white_mm),
                    cross_end_mm: Some(spec.label_width_mm),
                    ..Default::default()
                },
                outside_printable: true,
            });
            g.label_shape = Some(shape);
        } else {
            let print_h_mm = f64::from(spec.printable_height) * 25.4 / f64::from(dpi);
            g.cross_min_margin_mm = ((spec.label_width_mm - print_h_mm) / 2.0).max(0.0);
            g.label_shape = Some(LabelShape::new(LabelShapeKind::Tube));
        }
        return Ok(g);
    }
    if device.family == EpsonFamily::Usb20bZ900
        && let Some(spec) = epson::options::codec_z900::die_cut_spec(w, media_type)
    {
        g.height = spec.printable_height;
        g.min_length_dots = spec.fixed_length_dots;
        g.max_length_dots = spec.fixed_length_dots;
        g.total_max_length_dots = spec.fixed_length_dots;
        g.label_width_mm = Some(spec.label_width_mm);
        g.label_length_mm = Some(spec.label_length_mm);
        let print_h_mm = f64::from(spec.printable_height) * 25.4 / f64::from(dpi);
        let print_len_mm = f64::from(spec.fixed_length_dots) * 25.4 / f64::from(dpi);
        g.cross_min_margin_mm = ((spec.label_width_mm - print_h_mm) / 2.0).max(0.0);
        g.length_offset_mm = Some(((spec.label_length_mm - print_len_mm) / 2.0).max(0.0));
        // Official software/specs define no corner-radius constant for TR=98; emit Rectangular.
        g.label_shape = Some(match media_type {
            96 => LabelShape::round(),
            97 => LabelShape::new(LabelShapeKind::Oval),
            _ => LabelShape::new(LabelShapeKind::Rectangular),
        });
        return Ok(g);
    }
    match media_type {
        16 => {
            let mut shape = LabelShape::new(LabelShapeKind::SelfLaminating);
            if let Some(white_mm) = epson::frames::self_lam_white_mm(device, w) {
                shape.laminate_zone = Some(LaminateZone {
                    region: ShapeRect {
                        cross_start_mm: Some(white_mm),
                        ..Default::default()
                    },
                    outside_printable: false,
                });
            }
            g.label_shape = Some(shape);
        }
        17 => {
            let mut shape = LabelShape::new(LabelShapeKind::Folder);
            shape.folds.push(FoldLine {
                position_axis: ShapeAxis::Cross,
                position_mm: None,
                position_ratio: Some(0.5),
                style: Some(FoldLineStyle::Fold),
                invert_back_panel: Some(true),
            });
            g.label_shape = Some(shape);
        }
        112..=118 => {
            g.label_shape = Some(LabelShape::new(LabelShapeKind::Tube));
        }
        _ => {}
    }
    Ok(g)
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let w = super::effective_width(printer)?;
    let device = epson::profile(&printer.config.model)?;
    let dpi = u32::from(device.resolution_dpi);
    let _ = epson_options(&printer.config.model, settings)?;
    let max_length = epson::max_length_dots(device);
    let tape_mm = crate::models::width_mm("epson_labelworks", w);
    let status = serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()).ok();
    let media_type = settings
        .expected_media_type
        .or_else(|| status.as_ref().map(|s| s.media_type))
        .unwrap_or(0);
    if settings.die_cut_width_offset.unwrap_or(0) != 0
        || settings.die_cut_length_offset.unwrap_or(0) != 0
    {
        ensure!(
            die_cut_alignment_supported(device, w, media_type, status.as_ref()),
            "当前耗材不支持模切标签对齐"
        );
    }
    if settings.pre_print_cut.is_some() {
        let pre_cut = pre_print_cut_support(
            device,
            Some(w),
            media_type,
            status.as_ref(),
            settings.cut_mode,
        );
        ensure!(
            pre_cut.supported,
            "{}",
            pre_cut.reason.unwrap_or("当前耗材不支持打印前裁切")
        );
    }
    let geom = resolve_media_geometry(
        device,
        w,
        dpi,
        tape_mm,
        max_length,
        media_type,
        status.as_ref(),
    )?;
    let label = match settings.mode {
        PrintMode::Standard => "标准",
        PrintMode::Fast => "高速",
        PrintMode::Medium => "中速",
        PrintMode::Slow => "低速",
        _ => unreachable!(),
    };
    let media_shape = geom
        .label_shape
        .as_ref()
        .map(|s| s.kind.as_media_shape_str().to_owned());
    Ok(PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: settings.mode,
        label: label.into(),
        feed_dpi: dpi,
        head_dpi: dpi,
        printable_height_points: geom.height,
        min_length_dots: geom.min_length_dots,
        max_length_dots: geom.max_length_dots,
        total_max_length_dots: geom.total_max_length_dots,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        actual_margin_mm: 0.0,
        tape_width_mm: tape_mm,
        cross_min_margin_mm: geom.cross_min_margin_mm,
        limitations: Vec::new(),
        upright_bitmap: false,
        dots_per_mm: None,
        label_width_mm: geom.label_width_mm,
        label_length_mm: geom.label_length_mm,
        media_code: None,
        media_shape,
        length_offset_mm: geom.length_offset_mm,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: None,
        max_bitmap_height_dots: None,
        color_capability: crate::imaging::ColorCapability::Monochrome1Bit,
        dynamic_geometry: false,
        label_shape: geom.label_shape,
    })
}

fn apply_defaults(printer: &Printer, width: u8, settings: &mut PrintSettings) -> Result<()> {
    let device = epson::profile(&printer.config.model)?;
    settings.mode = if !device.supports_low_speed() {
        PrintMode::Standard
    } else if width >= epson::options::LOW_SPEED_FROM_WIDTH_MM {
        PrintMode::Slow
    } else {
        PrintMode::Fast
    };
    settings.density = Some(0);
    if let Ok(status) = serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()) {
        let constraints = epson::options::MediaConstraints::from_status(&status)?;
        let default_cut = epson::options::allowed_cut_modes(
            &constraints,
            epson::options::big_roll_spec_from_status(&status),
        )[0];
        let suggested = constraints.recommended_settings;
        settings.mode = if !device.supports_low_speed() {
            PrintMode::Standard
        } else {
            match suggested.speed {
                epson::options::Speed::High => PrintMode::Fast,
                epson::options::Speed::Middle => PrintMode::Medium,
                epson::options::Speed::Low => PrintMode::Slow,
            }
        };
        settings.density = Some(suggested.density);
        settings.mirror = suggested.mirror;
        settings.expected_media_type = Some(status.media_type);
        settings.cut_mode = match default_cut {
            epson::options::CutMode::EachLabel => CutMode::EachLabel,
            epson::options::CutMode::AfterJob => CutMode::AfterJob,
            epson::options::CutMode::None => CutMode::None,
            epson::options::CutMode::EveryN => CutMode::EveryN,
        };
    }
    Ok(())
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    let mut settings = PrintSettings::default();
    apply_defaults(printer, super::effective_width(printer)?, &mut settings)?;
    let _ = profile(printer, &settings)?;
    if effective_option_support(printer, &settings)?.supports(PrintOptionField::PrePrintCut) {
        settings.pre_print_cut = Some(true);
    }
    settings.margin_mm = None;
    Ok(settings)
}

pub fn resolve(
    printer: &Printer,
    mut settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    if settings.mode == PrintMode::Default {
        settings.mode = defaults(printer)?.mode;
    }
    if settings.density.is_none() {
        settings.density = Some(0);
    }
    if settings.expected_media_type.is_none() {
        settings.expected_media_type = printer.capabilities["media_type"]
            .as_u64()
            .and_then(|v| u8::try_from(v).ok());
    }
    let p = profile(printer, &settings)?;
    effective_option_support(printer, &settings)?.normalize_unset_unsupported(&mut settings);
    settings.margin_mm = None;
    Ok((settings, p))
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    let status: epson::EpsonStatus =
        serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
    ensure!(
        status.model == printer.config.model,
        "设备型号与登记机型不符"
    );
    epson::status::check_ready(&status)?;
    status.validate_width(super::width(printer)?)?;
    if let Some(expected) = settings.expected_media_type {
        ensure!(status.media_type == expected, "装载耗材与所选不符");
    }
    let options = epson_options(&printer.config.model, settings)?;
    let constraints = epson::options::MediaConstraints::from_status(&status)?;
    options.validate_media_rules(&status, &constraints)?;
    Ok(constraints.warnings)
}

#[cfg(test)]
#[path = "print_profiles_epson_tests.rs"]
mod tests;
