//! Brother TD / RJ (`td-g-2000`, `td-g-modern`, `rj-g`) print profiles, option validation,
//! 127-byte media block mapping, capabilities, and device media signature.
use crate::{
    model::Printer,
    print_profiles::{OptionSupport, PrintOptionField, PrintProfile},
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_tdrj::{
        self, CompressionMode, MediaSensorMode, ResolvedMedia, TdRjModel, TdRjPrintOptions,
        TdRjStatus,
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;

#[path = "print_profiles_tdrj_capabilities.rs"]
mod caps;
#[path = "print_profiles_tdrj_media.rs"]
mod media_input;

pub use caps::capabilities;

use media_input::{
    MediaSource, build_media_input, default_paper, max_custom_length_mm, min_custom_length_mm,
    supports_media_synthesis,
};

pub(crate) fn tdrj_model(printer: &Printer) -> Result<&'static TdRjModel> {
    crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_tdrj)
        .context("不支持该机型")
}

pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let model = tdrj_model(printer)?;
    let synthesis = supports_media_synthesis(model);
    let has_fixed_media =
        model.capabilities.supports_die_cut || model.capabilities.supports_black_mark;
    let mut support =
        OptionSupport::from_fields(&[MarginMm, ReverseOrder, MediaCode, MediaBlockBase64]);
    support.set(
        CutEveryN,
        model.capabilities.supports_auto_cut && model.capabilities.supports_cut_every_n,
    );
    support.set(
        CutAtEnd,
        model.capabilities.supports_auto_cut && model.capabilities.supports_cut_at_end,
    );
    support.set(Mirror, model.capabilities.supports_mirror_software);
    support.set(MediaSense, synthesis);
    support.set(LabelWidthMm, synthesis);
    support.set(LabelLengthMm, synthesis && has_fixed_media);
    support.set(GapMm, synthesis && has_fixed_media);
    support.set(
        GapOffsetMm,
        synthesis && model.capabilities.supports_black_mark,
    );
    support.set(Rotate180, model.capabilities.supports_rotate_180);
    support.set(Peeler, model.capabilities.supports_peeler);
    support.set(WaitSec, model.capabilities.supports_wait_time);
    Ok(support)
}

pub(crate) fn effective_option_support(
    printer: &Printer,
    settings: &PrintSettings,
) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let model = tdrj_model(printer)?;
    let mut support = model_option_support(printer)?;
    let is_continuous = match settings.media_code.as_deref() {
        Some("custom") => {
            support.disallow(MediaBlockBase64);
            let sense = settings.media_sense.as_deref().unwrap_or("continuous");
            match sense {
                "gap" => {
                    support.disallow(GapOffsetMm);
                    false
                }
                "black_mark" => false,
                _ => {
                    support.disallow(LabelLengthMm);
                    support.disallow(GapMm);
                    support.disallow(GapOffsetMm);
                    true
                }
            }
        }
        Some("raw") => {
            support.disallow(LabelWidthMm);
            support.disallow(LabelLengthMm);
            support.disallow(MediaSense);
            support.disallow(GapMm);
            support.disallow(GapOffsetMm);
            settings
                .media_block_base64
                .as_deref()
                .and_then(|raw| media_input::decode_media_block_b64(raw).ok())
                .and_then(|input| brother_tdrj::resolve_media(model, &input).ok())
                .map_or_else(
                    || default_paper(printer, model).sensor_mode == MediaSensorMode::Continuous,
                    |resolved| resolved.sensor_mode == MediaSensorMode::Continuous,
                )
        }
        Some(raw_code) => {
            support.disallow(LabelWidthMm);
            support.disallow(LabelLengthMm);
            support.disallow(MediaSense);
            support.disallow(GapMm);
            support.disallow(GapOffsetMm);
            support.disallow(MediaBlockBase64);
            raw_code
                .parse::<u16>()
                .ok()
                .and_then(|id| brother_tdrj::find_paper(model, id))
                .map_or_else(
                    || default_paper(printer, model).sensor_mode == MediaSensorMode::Continuous,
                    |paper| paper.sensor_mode == MediaSensorMode::Continuous,
                )
        }
        None => {
            support.disallow(LabelWidthMm);
            support.disallow(LabelLengthMm);
            support.disallow(MediaSense);
            support.disallow(GapMm);
            support.disallow(GapOffsetMm);
            support.disallow(MediaBlockBase64);
            default_paper(printer, model).sensor_mode == MediaSensorMode::Continuous
        }
    };
    support.set(MarginMm, is_continuous);
    if settings.cut_mode == CutMode::None {
        support.disallow(CutAtEnd);
    }
    Ok(support)
}

fn margin_to_dots(value: Option<f64>, dpi: u16, default: u16) -> Result<u16> {
    let dots = value.map_or(f64::from(default), |mm| {
        (mm * f64::from(dpi) / 25.4).round()
    });
    ensure!(
        dots.is_finite() && (0.0..=f64::from(u16::MAX)).contains(&dots),
        "设备边距超出范围"
    );
    Ok(dots as u16)
}

fn wait_sec_to_tenths(model: &TdRjModel, value: Option<f64>) -> Result<u8> {
    let Some(sec) = value else {
        return Ok(0);
    };
    ensure!(
        sec.is_finite() && (0.0..=25.5).contains(&sec),
        "张间等待须在 0 到 25.5 秒之间"
    );
    let tenths = (sec * 10.0).round();
    ensure!(
        (sec * 10.0 - tenths).abs() < 1e-4,
        "张间等待须按 0.1 秒递增"
    );
    let tenths = tenths as u8;
    if tenths > 0 {
        ensure!(
            model.capabilities.supports_wait_time,
            "该机型不支持张间等待"
        );
    }
    Ok(tenths)
}

fn validate_and_build_options(
    printer: &Printer,
    model: &TdRjModel,
    settings: &PrintSettings,
) -> Result<(ResolvedMedia, TdRjPrintOptions, MediaSource)> {
    let support = model_option_support(printer)?;
    settings.validate_shape()?;
    support.validate_unsupported(settings)?;

    let quality_priority = match settings.mode {
        PrintMode::Standard => false,
        PrintMode::HighQuality => {
            ensure!(
                model.capabilities.supports_quality_priority,
                "该机型不支持高品质模式"
            );
            true
        }
        _ => bail!("该机型不支持该打印模式"),
    };

    let peeler = settings.peeler.unwrap_or(false);
    if peeler {
        ensure!(model.capabilities.supports_peeler, "该机型不支持剥离器");
    }

    let (auto_cut, cut_every, cut_at_end) = match settings.cut_mode {
        CutMode::EachLabel => {
            ensure!(model.capabilities.supports_auto_cut, "该机型不支持自动切刀");
            let at_end = settings.cut_at_end.unwrap_or(true);
            ensure!(
                at_end || model.capabilities.supports_cut_at_end,
                "该机型不支持结束后切断"
            );
            (true, 1, at_end)
        }
        CutMode::EveryN => {
            ensure!(
                model.capabilities.supports_auto_cut && model.capabilities.supports_cut_every_n,
                "该机型不支持间隔切刀"
            );
            let n = u8::try_from(settings.cut_every_n.context("缺少切割间隔")?)
                .ok()
                .filter(|&v| v >= 1)
                .context("间隔切刀须在 1 到 255 张之间")?;
            let at_end = settings.cut_at_end.unwrap_or(true);
            ensure!(
                at_end || model.capabilities.supports_cut_at_end,
                "该机型不支持结束后切断"
            );
            (true, n, at_end)
        }
        CutMode::AfterJob => {
            bail!("该机型不支持结束后切断")
        }
        CutMode::None => {
            ensure!(
                settings.cut_at_end != Some(true),
                "不切割不能开启结束后切断"
            );
            // Protocol `validate_options` requires `cut_at_end == true` when `auto_cut == false`.
            (false, 1, true)
        }
    };
    ensure!(!(auto_cut && peeler), "自动切刀与剥离器不可同时启用");

    let rotate_180 = settings.rotate_180.unwrap_or(false);
    ensure!(
        !rotate_180 || model.capabilities.supports_rotate_180,
        "该机型不支持硬件旋转 180°"
    );
    let wait_tenths_sec = wait_sec_to_tenths(model, settings.wait_sec)?;

    let (media_input, source) = build_media_input(printer, model, settings)?;
    let resolved = brother_tdrj::resolve_media(model, &media_input)?;

    let margin_dots = if resolved.sensor_mode == MediaSensorMode::Continuous {
        let dots = margin_to_dots(
            settings.margin_mm,
            model.resolution_dpi,
            model.limits.min_continuous_margin_dots,
        )?;
        ensure!(
            (model.limits.min_continuous_margin_dots..=model.limits.max_continuous_margin_dots)
                .contains(&dots),
            "连续纸边距超出范围"
        );
        dots
    } else {
        if let Some(mm) = settings.margin_mm {
            ensure!(mm == 0.0, "模切与黑标纸边距固定为 0");
        }
        0
    };

    let compression = if model.capabilities.supports_tiff_compression {
        CompressionMode::TiffPackBits
    } else {
        CompressionMode::Uncompressed
    };
    let options = TdRjPrintOptions {
        media: media_input,
        compression,
        auto_status: None,
        copies: 1,
        margin_dots,
        auto_cut,
        cut_every,
        cut_at_end,
        peeler,
        rotate_180,
        quality_priority,
        wait_tenths_sec,
        mirror: settings.mirror,
    };

    // Dry-run plan check against `brother_tdrj` validates all hardware peeler/cutter length rules.
    let sample_lines = if let Some(len) = resolved.die_cut_max_lines {
        len
    } else {
        let mut min_lines = model.limits.min_raster_lines;
        let margin_total = u32::from(margin_dots).saturating_mul(2);
        if peeler && let Some(min_p) = model.limits.min_peeler_lines {
            min_lines = min_lines.max(min_p.saturating_sub(margin_total));
        }
        if auto_cut && let Some(min_c) = model.limits.min_cutter_lines {
            min_lines = min_lines.max(min_c.saturating_sub(margin_total));
        }
        min_lines.min(model.limits.max_raster_lines)
    };
    brother_tdrj::plan_job(
        model,
        &[(sample_lines, u32::from(resolved.printable_pins), 100)],
        &[0],
        &options,
    )?;

    Ok((resolved, options, source))
}

/// Validates `PrintSettings` for a Brother TD / RJ printer and builds `TdRjPrintOptions`.
pub fn tdrj_options(
    settings: &PrintSettings,
    printer: &Printer,
) -> Result<(ResolvedMedia, TdRjPrintOptions)> {
    let model = tdrj_model(printer)?;
    let (resolved, options, _) = validate_and_build_options(printer, model, settings)?;
    Ok((resolved, options))
}

#[allow(clippy::too_many_arguments)]
fn build_profile(
    printer: &Printer,
    model: &TdRjModel,
    mode: PrintMode,
    sensor_mode: MediaSensorMode,
    printable_pins: u16,
    die_cut_max_lines: Option<u32>,
    tape_width_mm: f64,
    label_length_mm: Option<f64>,
    media_code: Option<String>,
    margin_dots: u16,
    auto_cut: bool,
    peeler: bool,
    extra_note: Option<String>,
) -> PrintProfile {
    let dpi = u32::from(model.resolution_dpi);
    let (min_len, max_len, total_max, min_margin, max_margin) =
        if let Some(fixed_len) = die_cut_max_lines {
            let len = fixed_len
                .min(model.limits.max_raster_lines)
                .min(crate::imaging::MAX_EDGE);
            (len, len, len, 0, 0)
        } else {
            let mut min_lines = model.limits.min_raster_lines;
            let margin_total = u32::from(margin_dots).saturating_mul(2);
            if peeler && let Some(min_p) = model.limits.min_peeler_lines {
                min_lines = min_lines.max(min_p.saturating_sub(margin_total));
            }
            if auto_cut && let Some(min_c) = model.limits.min_cutter_lines {
                min_lines = min_lines.max(min_c.saturating_sub(margin_total));
            }
            let max_lines = model.limits.max_raster_lines.min(crate::imaging::MAX_EDGE);
            let total = model.limits.max_raster_lines.saturating_add(margin_total);
            (
                min_lines.min(max_lines),
                max_lines,
                total,
                model.limits.min_continuous_margin_dots,
                model.limits.max_continuous_margin_dots,
            )
        };
    let printable_height_mm = f64::from(printable_pins) * 25.4 / f64::from(dpi);
    let cross_min_margin_mm = ((tape_width_mm - printable_height_mm) / 2.0).max(0.0);
    let label = match mode {
        PrintMode::HighQuality => "高品质",
        _ => "标准",
    };
    let mut limitations = Vec::new();
    if sensor_mode != MediaSensorMode::Continuous
        && let Some(len_mm) = label_length_mm
    {
        limitations.push(format!(
            "定长标签 {tape_width_mm:.1}×{len_mm:.1} mm，设备边距为 0"
        ));
    }
    if model.capabilities.linerless {
        limitations.push("无底纸连续卷机型，仅支持连续纸与切刀".into());
    }
    if let Some(note) = extra_note {
        limitations.push(note);
    }
    PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: mode,
        label: label.into(),
        feed_dpi: dpi,
        head_dpi: dpi,
        printable_height_points: u32::from(printable_pins),
        min_length_dots: min_len,
        max_length_dots: max_len,
        total_max_length_dots: total_max,
        margin_dots,
        min_margin_dots: min_margin,
        max_margin_dots: max_margin,
        actual_margin_mm: f64::from(margin_dots) * 25.4 / f64::from(dpi),
        tape_width_mm,
        cross_min_margin_mm,
        limitations,
        upright_bitmap: false,
        dots_per_mm: None,
        label_width_mm: Some(tape_width_mm),
        label_length_mm,
        media_code,
        media_shape: Some(
            if sensor_mode == MediaSensorMode::Continuous {
                "continuous"
            } else {
                "rectangular"
            }
            .into(),
        ),
        length_offset_mm: None,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: None,
        max_bitmap_height_dots: None,
        color_capability: crate::imaging::ColorCapability::Monochrome1Bit,
        dynamic_geometry: false,
        label_shape: None,
    }
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let model = tdrj_model(printer)?;
    let (resolved, options, source) = validate_and_build_options(printer, model, settings)?;
    let (tape_width_mm, label_length_mm, media_code) = match source {
        MediaSource::Standard(paper) => (
            f64::from(paper.width_01mm) / 10.0,
            (paper.length_01mm > 0).then(|| f64::from(paper.length_01mm) / 10.0),
            Some(paper.paper_id.to_string()),
        ),
        MediaSource::Custom {
            width_mm,
            length_mm,
        } => (width_mm, length_mm, Some("custom".into())),
        MediaSource::Raw => (
            f64::from(resolved.width_mm),
            (resolved.length_mm > 0).then(|| f64::from(resolved.length_mm)),
            Some("raw".into()),
        ),
    };
    Ok(build_profile(
        printer,
        model,
        settings.mode,
        resolved.sensor_mode,
        resolved.printable_pins,
        resolved.die_cut_max_lines,
        tape_width_mm,
        label_length_mm,
        media_code,
        options.margin_dots,
        options.auto_cut,
        options.peeler,
        None,
    ))
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    let model = tdrj_model(printer)?;
    let synthesis = supports_media_synthesis(model);
    let paper = default_paper(printer, model);
    let has_cutter = model.capabilities.supports_auto_cut;
    let margin_mm = if !synthesis {
        None
    } else if paper.sensor_mode == MediaSensorMode::Continuous {
        Some(
            f64::from(model.limits.min_continuous_margin_dots) * 25.4
                / f64::from(model.resolution_dpi),
        )
    } else {
        Some(0.0)
    };
    Ok(PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: if has_cutter {
            CutMode::EachLabel
        } else {
            CutMode::None
        },
        cut_at_end: (has_cutter && model.capabilities.supports_cut_at_end).then_some(true),
        media_code: Some(if synthesis {
            paper.paper_id.to_string()
        } else {
            "raw".into()
        }),
        peeler: model.capabilities.supports_peeler.then_some(false),
        rotate_180: model.capabilities.supports_rotate_180.then_some(false),
        wait_sec: model.capabilities.supports_wait_time.then_some(0.0),
        margin_mm,
        ..Default::default()
    })
}

pub fn resolve(
    printer: &Printer,
    mut settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    let model = tdrj_model(printer)?;
    if settings.mode == PrintMode::Default {
        settings.mode = PrintMode::Standard;
    }
    if settings.media_code.is_none() {
        let has_raw = settings
            .media_block_base64
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_custom = settings.label_width_mm.is_some()
            || settings.label_length_mm.is_some()
            || settings.media_sense.is_some()
            || settings.gap_mm.is_some_and(|v| v != 0.0)
            || settings.gap_offset_mm.is_some_and(|v| v != 0.0);
        if has_raw {
            settings.media_code = Some("raw".into());
        } else if has_custom {
            settings.media_code = Some("custom".into());
        } else if supports_media_synthesis(model) {
            settings.media_code = Some(default_paper(printer, model).paper_id.to_string());
        } else {
            settings.media_code = Some("raw".into());
        }
    }
    if settings.media_code.as_deref() == Some("custom") {
        settings
            .media_sense
            .get_or_insert_with(|| "continuous".into());
        match settings.media_sense.as_deref() {
            Some("gap") => {
                settings.gap_mm.get_or_insert(3.0);
            }
            Some("black_mark") => {
                settings.gap_mm.get_or_insert(3.0);
                settings.gap_offset_mm.get_or_insert(0.0);
            }
            _ => {}
        }
    }
    if model.capabilities.supports_auto_cut
        && model.capabilities.supports_cut_at_end
        && matches!(settings.cut_mode, CutMode::EachLabel | CutMode::EveryN)
    {
        settings.cut_at_end.get_or_insert(true);
    }
    if model.capabilities.supports_peeler {
        settings.peeler.get_or_insert(false);
    }
    if model.capabilities.supports_rotate_180 {
        settings.rotate_180.get_or_insert(false);
    }
    if model.capabilities.supports_wait_time {
        settings.wait_sec.get_or_insert(0.0);
    }
    let prof = profile(printer, &settings)?;
    let mut norm = effective_option_support(printer, &settings)?;
    norm.allow(PrintOptionField::MarginMm);
    norm.normalize_unset_unsupported(&mut settings);
    settings.margin_mm = Some(prof.actual_margin_mm);
    Ok((settings, prof))
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    let model = tdrj_model(printer)?;
    let _ = tdrj_options(settings, printer)?;
    let status: TdRjStatus =
        serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
    ensure!(
        status.series_code == model.series_code && status.model_code == model.model_code,
        "设备型号与登记机型不符"
    );
    brother_tdrj::check_ready(&status)?;
    let warnings = brother_tdrj::evaluate(&status)
        .issues
        .into_iter()
        .filter(|item| {
            matches!(
                item.severity,
                crate::protocol::device_state::StatusSeverity::Warn
            )
        })
        .map(|item| item.action)
        .collect();
    Ok(warnings)
}

/// Device-identity media signature for Brother TD / RJ.
///
/// TD / RJ hardware has no physical roll sensor; status bytes 10/11/17 only echo the last
/// host-registered `ESC i U w 01` block. Hashing `(series_code, model_code)` matches FBPL so
/// consecutive jobs with different paper sizes do not fail preflight.
pub fn media_signature(printer: &Printer) -> Result<Option<String>> {
    let cap = &printer.capabilities;
    if cap.is_null()
        || !matches!(
            cap["source"].as_str(),
            Some("brother_tdrj_status" | "brother_tdrj_agent_usb" | "brother_tdrj_agent_bt")
        )
    {
        return Ok(None);
    }
    let status: TdRjStatus =
        serde_json::from_value(cap.clone()).context("缺少设备状态，请先同步")?;
    let model = tdrj_model(printer)?;
    if status.series_code != model.series_code || status.model_code != model.model_code {
        return Ok(None);
    }
    let fields = json!(["brother_tdrj", status.series_code, status.model_code]);
    Ok(Some(crate::model::digest_hex(&serde_json::to_vec(
        &fields,
    )?)))
}
