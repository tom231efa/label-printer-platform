//! Brother next-generation QL2 (`ql2-bson`) print profiles, option validation, capabilities,
//! and media signature.
//!
//! Black/red two-color printing (`M 02` TIFF PackBits paired `g` frames + `ESC i L` / `ESC i C`)
//! is enabled on `QL-2110` / `QL-2140NW` / `QL-2150NWB` when a `62 mm` continuous black/red roll
//! is automatically confirmed via the media chip or 32-byte status byte 25 (`0x81`).
//!
//! Compression (`Mode 9` vs `TIFF PackBits`) is chosen automatically from device capability
//! (status byte 15 bit 0) for monochrome jobs and forced to TIFF PackBits for two-color jobs.
#[path = "print_profiles_ql2_capabilities.rs"]
mod caps;
#[path = "print_profiles_ql2_shape.rs"]
mod shape;

pub use caps::capabilities;

use crate::{
    imaging::{BicolorSeparationMode, ColorCapability},
    model::Printer,
    print_profiles::{OptionSupport, PrintOptionField, PrintProfile},
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_ql2::{
        self, Ql2Compression, Ql2Media, Ql2MediaKind, Ql2MediaShape, Ql2Model, Ql2PrintOptions,
        Ql2Resolution, Ql2Status,
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

pub(crate) fn ql2_model(printer: &Printer) -> Result<&'static Ql2Model> {
    crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_ql2)
        .context("不支持该机型")
}

pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let ql2 = ql2_model(printer)?;
    let mut support = OptionSupport::from_fields(&[
        Density,
        MarginMm,
        Mirror,
        ReverseOrder,
        MediaCode,
        CustomRecord,
    ]);
    support.set(CutEveryN, ql2.cutter.auto_cut);
    support.set(CutAtEnd, ql2.cutter.auto_cut);
    support.set(TwoColor, ql2.options.two_color_black_red);
    support.set(BicolorDither, ql2.options.two_color_black_red);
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
    support.set(MarginMm, !media.is_some_and(|m| m.is_die_cut()));
    Ok(support)
}

/// Effective color capability of a Brother QL2 printer given its model and loaded 62 mm roll.
///
/// Automatically determined from the media chip and 32-byte status frame without manual user
/// confirmation.
pub fn color_capability(printer: &Printer) -> ColorCapability {
    let Ok(ql2) = ql2_model(printer) else {
        return ColorCapability::Monochrome1Bit;
    };
    if !ql2.options.two_color_black_red {
        return ColorCapability::Monochrome1Bit;
    }
    let loaded = &printer.capabilities["loaded_media"];
    let is_62mm_continuous = loaded["kind"].as_str() == Some("continuous")
        && loaded["matched_code"].as_str() == Some("62");
    let dynamic_two_color = matches!(
        shape::inspect_unknown_chip(ql2, printer),
        shape::ChipResolution::Valid(media, _) if media.two_color_capable
    );
    if loaded["two_color_detected"] == true && (is_62mm_continuous || dynamic_two_color) {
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

/// Automatic raster compression selection matching official QL2 rules:
/// monochrome uses Mode 9 when status byte 15 bit 0 is reported, else TIFF PackBits;
/// two-color always uses TIFF PackBits.
pub fn auto_compression(printer: &Printer, two_color: bool) -> Ql2Compression {
    if two_color {
        return Ql2Compression::Tiff;
    }
    let supports_mode9 = printer.capabilities["supports_mode9"]
        .as_bool()
        .or_else(|| {
            serde_json::from_value::<Ql2Status>(printer.capabilities.clone())
                .ok()
                .map(|s| s.supports_mode9())
        })
        .unwrap_or(false);
    if supports_mode9 {
        Ql2Compression::Mode9
    } else {
        Ql2Compression::Tiff
    }
}

/// Resolves the active QL2 single-pass medium from explicit `settings.media_code`, live device
/// `loaded_media`, a validated unknown BSON `media_chip`, configured `media_width_mm`, or the
/// `62 mm` continuous fallback.
pub fn resolve_media(printer: &Printer, settings: &PrintSettings) -> Result<Ql2Media> {
    let ql2 = ql2_model(printer)?;
    if let Some(code) = settings.media_code.as_deref() {
        return brother_ql2::find_media(ql2, code).copied();
    }
    if let Some(code) = printer.capabilities["loaded_media"]["matched_code"]
        .as_str()
        .filter(|s| !s.is_empty())
        && let Ok(media) = brother_ql2::find_media(ql2, code)
    {
        return Ok(*media);
    }
    match shape::inspect_unknown_chip(ql2, printer) {
        shape::ChipResolution::Valid(media, _) => return Ok(media),
        shape::ChipResolution::Invalid(err) => return Err(err),
        shape::ChipResolution::NotApplicable => {}
    }
    catalog_fallback_media(ql2, printer)
}

fn catalog_fallback_media(ql2: &Ql2Model, printer: &Printer) -> Result<Ql2Media> {
    if let Some(width) = printer.config.media_width_mm {
        if let Ok(media) = brother_ql2::find_continuous(ql2, width) {
            return Ok(*media);
        }
        if let Some(media) = brother_ql2::supported_media(ql2)
            .into_iter()
            .find(|m| m.wire_width_mm == width || (m.width_mm.round() as u8) == width)
        {
            return Ok(*media);
        }
    }
    brother_ql2::find_media(ql2, "62").copied()
}

/// Public Brother QL2 option builder supporting monochrome and QL-21xx 62 mm black/red printing.
pub fn ql2_options(
    settings: &PrintSettings,
    printer: &Printer,
) -> Result<(Ql2Media, Ql2PrintOptions)> {
    ql2_options_with_two_color(settings, printer, settings.two_color == Some(true))
}

/// Brother QL2 option builder with explicit two-color control.
pub fn ql2_options_with_two_color(
    settings: &PrintSettings,
    printer: &Printer,
    two_color: bool,
) -> Result<(Ql2Media, Ql2PrintOptions)> {
    let ql2 = ql2_model(printer)?;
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
        ensure!(ql2.options.two_color_black_red, "该机型不支持黑红打印");
        ensure!(media.two_color_capable, "仅 62 mm 连续卷支持黑红打印");
        ensure!(
            color_capability(printer) == ColorCapability::BiColorBlackRed,
            "未装载 62 mm 黑红卷"
        );
    }
    let (resolution, quality_priority) = match settings.mode {
        PrintMode::Standard => (Ql2Resolution::Standard, false),
        PrintMode::HighQuality => (Ql2Resolution::Standard, true),
        PrintMode::HighResolution => (Ql2Resolution::HighResolution, false),
        _ => bail!("该机型不支持该打印模式"),
    };
    let bicolor_mode = if two_color && settings.bicolor_dither == Some(true) {
        BicolorSeparationMode::Dither
    } else {
        BicolorSeparationMode::Threshold
    };
    let (auto_cut, cut_every, cut_at_end) = if !ql2.cutter.auto_cut {
        ensure!(
            settings.cut_mode == CutMode::None,
            "{}不支持自动切刀",
            ql2.name
        );
        ensure!(
            settings.cut_at_end != Some(true),
            "{}不支持自动切刀",
            ql2.name
        );
        (false, 0, false)
    } else {
        match settings.cut_mode {
            CutMode::EachLabel => (true, 1, settings.cut_at_end.unwrap_or(true)),
            CutMode::EveryN => {
                let max_n = ql2.cutter.cut_every_max;
                let n = u8::try_from(settings.cut_every_n.context("缺少切割间隔")?)
                    .ok()
                    .filter(|&v| v >= 1 && v <= max_n)
                    .with_context(|| format!("间隔切割须在 1 到 {max_n} 张之间"))?;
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
        }
    };
    if let Some(level) = settings.density {
        let (min_d, max_d) = ql2.options.density_range;
        ensure!(
            (min_d..=max_d).contains(&level),
            "打印浓度须在 {min_d} 到 {max_d} 之间"
        );
    }
    let custom_record = settings
        .custom_record
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut options = Ql2PrintOptions {
        resolution,
        auto_cut,
        cut_every,
        cut_at_end,
        two_color,
        bicolor_mode,
        quality_priority,
        mirror: settings.mirror,
        compression: auto_compression(printer, two_color),
        density: settings.density,
        stored_up_print: true,
        custom_record,
        margin_dots: None,
        auto_status_notify: true,
        copies: 1,
    };
    let feed = options.feed(ql2)?;
    if media.is_die_cut() {
        if let Some(mm) = settings.margin_mm {
            ensure!(mm == 0.0, "模切标签边距固定为 0");
        }
        options.margin_dots = Some(0);
    } else {
        let scale = if options.resolution == Ql2Resolution::HighResolution {
            2
        } else {
            1
        };
        let min_margin = feed
            .margin_dots
            .0
            .max(media.length_offset_dots.saturating_mul(scale));
        let dots = margin_to_dots(settings.margin_mm, feed.feed_dpi, min_margin)?;
        options.margin_dots = Some(dots);
    }
    options.validate(ql2, &media)?;
    Ok((media, options))
}

fn shape_str(shape: Ql2MediaShape) -> &'static str {
    match shape {
        Ql2MediaShape::Continuous => "continuous",
        Ql2MediaShape::Rectangular => "rectangular",
        Ql2MediaShape::Round => "round",
        Ql2MediaShape::PriceTag => "price_tag",
        Ql2MediaShape::Wristband => "wristband",
        Ql2MediaShape::Glasses => "glasses",
        Ql2MediaShape::SelfExpiring => "self_expiring",
    }
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let ql2 = ql2_model(printer)?;
    let (media, options) = ql2_options(settings, printer)?;
    let dynamic = media.is_dynamic_chip();
    let chip_meta = dynamic
        .then(|| match shape::inspect_unknown_chip(ql2, printer) {
            shape::ChipResolution::Valid(_, chip) => Some(chip),
            _ => None,
        })
        .flatten();
    let feed = options.feed(ql2)?;
    let (min_len, max_len) = options.raster_limits(ql2, &media)?;
    let margin_dots = options.resolved_margin_dots(ql2, &media)?;
    let (min_margin, max_margin) = if media.is_die_cut() {
        (0, 0)
    } else {
        let scale = if options.resolution == Ql2Resolution::HighResolution {
            2
        } else {
            1
        };
        (
            feed.margin_dots
                .0
                .max(media.length_offset_dots.saturating_mul(scale)),
            feed.margin_dots.1,
        )
    };
    let total_max = if media.is_die_cut() {
        max_len
    } else {
        feed.total_length_dots.1
    };
    let label = match settings.mode {
        PrintMode::Standard => "标准",
        PrintMode::HighQuality => "高品质",
        PrintMode::HighResolution => "高分辨率",
        _ => unreachable!(),
    };
    let cross_min_margin_mm = f64::from(media.width_offset_dots) * 25.4 / f64::from(ql2.head_dpi);
    let length_offset_mm = media
        .is_die_cut()
        .then(|| f64::from(media.length_offset_dots) * 25.4 / f64::from(ql2.head_dpi));
    let mut limitations = Vec::new();
    if dynamic {
        limitations.push("按耗材芯片尺寸自动适配".into());
    }
    if media.is_die_cut() {
        limitations.push("固定尺寸模切，边距为 0".into());
    }
    if settings.mode == PrintMode::HighResolution {
        limitations.push("高分辨率打印".into());
    }
    if !ql2.cutter.auto_cut {
        limitations.push("无自动切刀，请手动撕纸".into());
    }
    if options.two_color {
        limitations.push("黑红卷仅支持标准模式".into());
    }
    let profile_color = if options.two_color {
        ColorCapability::BiColorBlackRed
    } else {
        ColorCapability::Monochrome1Bit
    };
    let label_shape = if let Some(ref chip) = chip_meta {
        shape::chip_label_shape(ql2, &media, chip)
    } else {
        shape::catalog_label_shape(ql2, &media)
    };
    Ok(PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: settings.mode,
        label: label.into(),
        feed_dpi: feed.feed_dpi,
        head_dpi: ql2.head_dpi,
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
        media_code: (!dynamic).then(|| media.code.to_owned()),
        media_shape: Some(shape_str(media.shape).to_owned()),
        length_offset_mm,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: None,
        max_bitmap_height_dots: None,
        color_capability: profile_color,
        dynamic_geometry: dynamic,
        label_shape,
    })
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    let ql2 = ql2_model(printer)?;
    let media_code = match shape::inspect_unknown_chip(ql2, printer) {
        shape::ChipResolution::Valid(_, _) => None,
        shape::ChipResolution::Invalid(_) => {
            Some(catalog_fallback_media(ql2, printer)?.code.to_owned())
        }
        shape::ChipResolution::NotApplicable => Some(
            resolve_media(printer, &PrintSettings::default())?
                .code
                .to_owned(),
        ),
    };
    let mut settings = PrintSettings {
        mode: PrintMode::Standard,
        density: None,
        cut_mode: if ql2.cutter.auto_cut {
            CutMode::EachLabel
        } else {
            CutMode::None
        },
        cut_at_end: ql2.cutter.auto_cut.then_some(true),
        media_code,
        custom_record: None,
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
    let ql2 = ql2_model(printer)?;
    if settings.mode == PrintMode::Default {
        settings.mode = PrintMode::Standard;
    }
    if settings.two_color == Some(true) {
        settings.bicolor_dither.get_or_insert(false);
    }
    if settings.media_code.is_none()
        && matches!(
            shape::inspect_unknown_chip(ql2, printer),
            shape::ChipResolution::NotApplicable
        )
    {
        let media = resolve_media(printer, &settings)?;
        settings.media_code = Some(media.code.to_owned());
    }
    if settings.custom_record.as_deref().is_some_and(str::is_empty) {
        settings.custom_record = None;
    }
    if !ql2.cutter.auto_cut {
        if settings.cut_mode == CutMode::None && settings.cut_at_end == Some(false) {
            settings.cut_at_end = None;
        }
    } else {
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
    let ql2 = ql2_model(printer)?;
    let (media, options) = ql2_options(settings, printer)?;
    let status: Ql2Status =
        serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
    brother_ql2::check_ready_for(&status, ql2, &media)?;
    let mut warnings = Vec::new();
    let two_color_roll = color_capability(printer) == ColorCapability::BiColorBlackRed
        || printer.capabilities["loaded_media"]["two_color_detected"] == true
        || status.is_two_color_roll();
    if !options.two_color && two_color_roll {
        warnings.push("当前装载黑红卷，将按黑白打印".into());
    }
    Ok(warnings)
}

pub fn media_signature(printer: &Printer) -> Result<Option<String>> {
    let cap = &printer.capabilities;
    if cap.is_null()
        || !matches!(
            cap["source"].as_str(),
            Some("brother_ql2_status" | "brother_ql2_agent_bt")
        )
    {
        return Ok(None);
    }
    let status: Ql2Status =
        serde_json::from_value(cap.clone()).context("缺少设备耗材状态，请先同步")?;
    let Some(kind) = Ql2MediaKind::from_status_code(status.media_type) else {
        return Ok(None);
    };
    let unknown_chip =
        ql2_model(printer)
            .ok()
            .and_then(|ql2| match shape::inspect_unknown_chip(ql2, printer) {
                shape::ChipResolution::Valid(_, chip) => Some(chip),
                _ => None,
            });
    let fields = if let Some(chip) = unknown_chip {
        json!([
            "brother_ql2",
            status.series_code,
            status.model_code,
            kind,
            status.media_width_code,
            status.media_length_code,
            status.color_mode_code,
            chip.color_structure,
            chip.paper_size_id,
            chip.shape,
            chip.geometry_dots
        ])
    } else if let Some(chip_color) = cap["media_chip"]["color_structure"].as_str() {
        json!([
            "brother_ql2",
            status.series_code,
            status.model_code,
            kind,
            status.media_width_code,
            status.media_length_code,
            status.color_mode_code,
            chip_color
        ])
    } else {
        json!([
            "brother_ql2",
            status.series_code,
            status.model_code,
            kind,
            status.media_width_code,
            status.media_length_code,
            status.color_mode_code
        ])
    };
    Ok(Some(crate::model::digest_hex(&serde_json::to_vec(
        &fields,
    )?)))
}
