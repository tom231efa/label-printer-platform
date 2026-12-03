//! Brother FBPL (`fbpl-series43`) print profiles, option validation, capabilities, and media check.
use crate::{
    label_types,
    model::Printer,
    print_profiles::{
        KeepoutEnforcement, KeepoutZone, KeepoutZoneKind, LabelShape, LabelShapeKind,
        OptionSupport, PrintOptionField, PrintProfile, ShapeRect, copies_max,
    },
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_fbpl::{
        self, FbplConsumableLevel, FbplCutSchedule, FbplDirection, FbplLabelSize, FbplLength,
        FbplMediaMode, FbplModelSpec, FbplOptions, FbplPostPrint, FbplPrintQuality,
        FbplProbeStatus, FbplSpeed, FbplThermalMode,
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

pub const PERSISTENT_SETTINGS_NOTE: &str = "切刀与撕纸设置将保留至下次打印";
/// Confirmed minimum UHF RFID label pitch (`0.625 in` = `15.875 mm`: label length + gap/mark).
pub const RFID_MIN_PITCH_MM: f64 = 15.875;
/// Advisory leading-edge setback (`0.5 in`) for UHF RFID inlays on labels longer than 1 inch.
const RFID_LEAD_SETBACK_MM: f64 = 12.7;
const RFID_SETBACK_MIN_LABEL_MM: f64 = 25.4;

fn rfid_label_shape(with_setback: bool) -> LabelShape {
    LabelShape {
        keepout_zones: vec![KeepoutZone {
            kind: KeepoutZoneKind::RfidInlay,
            enforcement: Some(KeepoutEnforcement::Warn),
            rect: Some(ShapeRect {
                feed_start_mm: with_setback.then_some(RFID_LEAD_SETBACK_MM),
                ..Default::default()
            }),
            circle: None,
            corner_radius_mm: None,
        }],
        ..LabelShape::new(LabelShapeKind::Rectangular)
    }
}

pub(crate) fn fbpl_spec(printer: &Printer) -> Result<&'static FbplModelSpec> {
    crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_fbpl)
        .context("不支持该机型")
}

pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let spec = fbpl_spec(printer)?;
    let mut support = OptionSupport::from_fields(&[
        Density,
        Mirror,
        ReverseOrder,
        LabelWidthMm,
        LabelLengthMm,
        MediaSense,
        SpeedIps,
        Rotate180,
        PostPrint,
    ]);
    let has_cutter = spec.hardware.optional_cutter || spec.hardware.optional_partial_cutter;
    let has_sensor = spec.hardware.standard_gap_sensor || spec.hardware.black_mark_sensor;
    support.set(CutEveryN, has_cutter);
    support.set(GapMm, has_sensor);
    support.set(GapOffsetMm, has_sensor);
    support.set(ThermalMode, spec.hardware.thermal_transfer);
    support.set(BackfeedAfterCut, spec.hardware.backfeed_control);
    support.set(FbplQuality, spec.commands.set_printquality);
    support.set(RfidMedia, spec.hardware.rfid);
    Ok(support)
}

pub(crate) fn effective_option_support(
    printer: &Printer,
    settings: &PrintSettings,
) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let mut support = model_option_support(printer)?;
    if settings.media_sense.as_deref() == Some("continuous") {
        support.disallow(GapMm);
        support.disallow(GapOffsetMm);
    }
    if settings.rfid_media == Some(true) {
        support.disallow(CutEveryN);
        support.disallow(BackfeedAfterCut);
    }
    if !matches!(
        settings.post_print.as_deref(),
        Some("full_cutter" | "partial_cutter")
    ) {
        support.disallow(CutEveryN);
    }
    if settings.post_print.as_deref() != Some("full_cutter") {
        support.disallow(BackfeedAfterCut);
    }
    Ok(support)
}

pub fn parse_speed(raw: &str) -> Option<FbplSpeed> {
    match raw.trim() {
        "1" => Some(FbplSpeed::Ips1),
        "1.5" => Some(FbplSpeed::Ips1_5),
        "2" => Some(FbplSpeed::Ips2),
        "3" => Some(FbplSpeed::Ips3),
        "4" => Some(FbplSpeed::Ips4),
        "5" => Some(FbplSpeed::Ips5),
        "6" => Some(FbplSpeed::Ips6),
        "7" => Some(FbplSpeed::Ips7),
        "8" => Some(FbplSpeed::Ips8),
        "9" => Some(FbplSpeed::Ips9),
        "10" => Some(FbplSpeed::Ips10),
        "11" => Some(FbplSpeed::Ips11),
        "12" => Some(FbplSpeed::Ips12),
        "13" => Some(FbplSpeed::Ips13),
        "14" => Some(FbplSpeed::Ips14),
        _ => None,
    }
}

fn mm_to_hundredths(value: f64, label: &str) -> Result<u32> {
    ensure!(value.is_finite() && value >= 0.0, "{label}无效");
    let scaled = (value * 100.0).round();
    ensure!(scaled <= f64::from(u32::MAX), "{label}超出范围");
    Ok(scaled as u32)
}

pub fn default_size_mm(spec: &FbplModelSpec) -> (f64, f64) {
    let max_w = spec.confirmed_width_ceiling_001mm as f64 / 100.0;
    let width = if max_w >= 60.0 {
        60.0
    } else if max_w >= 50.0 {
        50.0
    } else {
        max_w.floor().max(1.0)
    };
    let min_l = spec.min_length_001mm as f64 / 100.0;
    let max_l = spec.max_length_001mm as f64 / 100.0;
    let length = 40.0_f64.clamp(min_l.ceil(), max_l);
    (width, length)
}

fn cut_schedule_from(settings: &PrintSettings) -> Result<FbplCutSchedule> {
    match settings.cut_mode {
        CutMode::EachLabel => Ok(FbplCutSchedule::EachLabel),
        CutMode::AfterJob => Ok(FbplCutSchedule::AfterBatch),
        CutMode::EveryN => {
            let n = settings.cut_every_n.context("缺少切割间隔")?;
            ensure!(n >= 1, "间隔切割张数无效");
            Ok(FbplCutSchedule::EveryN(n))
        }
        CutMode::None => bail!("使用切刀时请选择切割方式"),
    }
}

pub fn fbpl_options(settings: &PrintSettings, printer: &Printer) -> Result<FbplOptions> {
    let spec = fbpl_spec(printer)?;
    let mut support = model_option_support(printer)?;
    if settings.thermal_mode.as_deref() == Some("direct_thermal") {
        support.allow(PrintOptionField::ThermalMode);
    }
    settings.validate_shape()?;
    support.validate_unsupported(settings)?;
    ensure!(settings.mode == PrintMode::Standard, "请通过打印速度选择");

    let (def_w, def_l) = default_size_mm(spec);
    let w_mm = settings.label_width_mm.unwrap_or(def_w);
    let l_mm = settings.label_length_mm.unwrap_or(def_l);
    let label_size = FbplLabelSize::mm_hundredths(
        mm_to_hundredths(w_mm, "标签宽度")?,
        mm_to_hundredths(l_mm, "标签长度")?,
    );

    let default_sense = if spec.hardware.standard_gap_sensor {
        "gap"
    } else {
        "continuous"
    };
    let sense = settings.media_sense.as_deref().unwrap_or(default_sense);
    let media_mode = match sense {
        "continuous" => {
            if let Some(g) = settings.gap_mm {
                ensure!(g == 0.0, "连续纸无需设置间隙或黑标高度");
            }
            if let Some(o) = settings.gap_offset_mm {
                ensure!(o == 0.0, "连续纸无需设置偏移");
            }
            FbplMediaMode::Continuous
        }
        "gap" => {
            let gap = FbplLength::MmHundredths(mm_to_hundredths(
                settings.gap_mm.unwrap_or(3.0),
                "间隙高度",
            )?);
            let offset = FbplLength::MmHundredths(mm_to_hundredths(
                settings.gap_offset_mm.unwrap_or(0.0),
                "间隙偏移",
            )?);
            FbplMediaMode::Gap { gap, offset }
        }
        "black_mark" => {
            let height = FbplLength::MmHundredths(mm_to_hundredths(
                settings.gap_mm.unwrap_or(3.0),
                "黑标高度",
            )?);
            let offset = FbplLength::MmHundredths(mm_to_hundredths(
                settings.gap_offset_mm.unwrap_or(0.0),
                "黑标偏移",
            )?);
            FbplMediaMode::BlackMark { height, offset }
        }
        _ => bail!("纸张感测方式无效"),
    };

    let speed = match settings.speed_ips.as_deref() {
        Some(raw) => Some(parse_speed(raw).context("打印速度档位无效")?),
        None => Some(spec.default_speed),
    };
    let raw_density = settings.density.unwrap_or(spec.default_density as i8);
    ensure!((0..=15).contains(&raw_density), "打印浓度须在 0 到 15 之间");
    let density = raw_density as u8;

    let direction = if settings.rotate_180.unwrap_or(false) {
        FbplDirection::Rotated180
    } else {
        FbplDirection::Normal
    };
    let thermal_mode = match settings.thermal_mode.as_deref().unwrap_or("direct_thermal") {
        "direct_thermal" => FbplThermalMode::DirectThermal,
        "thermal_transfer" => FbplThermalMode::ThermalTransfer,
        _ => bail!("热敏方式无效"),
    };
    let post_print_name = settings.post_print.as_deref().unwrap_or("tear_on");
    let post_print = match post_print_name {
        "tear_on" => {
            ensure!(settings.cut_mode == CutMode::None, "撕纸模式不能开启切刀");
            ensure!(
                settings.backfeed_after_cut != Some(true),
                "仅全切模式可设置切后回退"
            );
            FbplPostPrint::TearOn
        }
        "tear_off" => {
            ensure!(settings.cut_mode == CutMode::None, "撕纸模式不能开启切刀");
            ensure!(
                settings.backfeed_after_cut != Some(true),
                "仅全切模式可设置切后回退"
            );
            FbplPostPrint::TearOff
        }
        "peel" => {
            ensure!(settings.cut_mode == CutMode::None, "剥离模式不能开启切刀");
            ensure!(
                settings.backfeed_after_cut != Some(true),
                "仅全切模式可设置切后回退"
            );
            FbplPostPrint::Peel
        }
        "full_cutter" => FbplPostPrint::FullCutter {
            schedule: cut_schedule_from(settings)?,
            backfeed_after_cut: settings.backfeed_after_cut,
        },
        "partial_cutter" => {
            ensure!(
                settings.backfeed_after_cut != Some(true),
                "半切模式不支持切后回退设置"
            );
            FbplPostPrint::PartialCutter {
                schedule: cut_schedule_from(settings)?,
            }
        }
        _ => bail!("出纸处理方式无效"),
    };
    let print_quality = match settings.fbpl_quality.as_deref() {
        Some("draft") => Some(FbplPrintQuality::Draft),
        Some("standard") => Some(FbplPrintQuality::Standard),
        Some("optimum") => Some(FbplPrintQuality::Optimum),
        Some(_) => bail!("打印品质选项无效"),
        None => None,
    };
    let rfid_media = settings.rfid_media.unwrap_or(false);

    let options = FbplOptions {
        label_size,
        media_mode,
        speed,
        density,
        direction,
        mirror: settings.mirror,
        reference: (0, 0),
        bitmap_origin: (0, 0),
        thermal_mode,
        post_print,
        print_quality,
        copies: 1,
        collate: settings.collate,
        rfid_media,
    };
    options.validate(spec, 1)?;
    if options.rfid_media {
        let pitch_001mm = match options.media_mode {
            FbplMediaMode::Continuous => bail!("RFID 标签不支持连续纸"),
            FbplMediaMode::Gap { gap, .. } => {
                options.label_size.length.to_mm_hundredths() + gap.to_mm_hundredths()
            }
            FbplMediaMode::BlackMark { height, .. } => {
                options.label_size.length.to_mm_hundredths() + height.to_mm_hundredths()
            }
        };
        ensure!(
            pitch_001mm as f64 / 100.0 >= RFID_MIN_PITCH_MM - 1e-6,
            "RFID 标签节距过小"
        );
    }
    Ok(options)
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let spec = fbpl_spec(printer)?;
    let opts = fbpl_options(settings, printer)?;
    let w_dots = opts.label_size.width_dots(spec);
    let h_dots = opts.label_size.length_dots(spec);
    let w_mm = opts.label_size.width.to_mm_hundredths() as f64 / 100.0;
    let h_mm = opts.label_size.length.to_mm_hundredths() as f64 / 100.0;
    let dpi = u32::from(spec.resolution_dpi);
    let min_l_dots = spec.mm_hundredths_to_dots(spec.min_length_001mm).max(1);
    let total_max_l_dots = spec.mm_hundredths_to_dots(spec.max_length_001mm);
    let max_w_dots = w_dots
        .min(spec.confirmed_max_width_dots())
        .min(crate::imaging::MAX_EDGE);
    let max_h_dots = h_dots.min(crate::imaging::MAX_EDGE);
    let mut limitations = Vec::new();
    if spec.max_print_width_001mm.is_none() {
        limitations.push(format!(
            "已确认宽度上限 {:.1} mm",
            spec.confirmed_width_ceiling_001mm as f64 / 100.0
        ));
    }
    if opts.rfid_media {
        limitations.push("RFID 标签禁用切刀与剥离器".into());
        limitations.push("最小节距 15.875 mm".into());
    }
    let media_shape = if opts.media_mode == FbplMediaMode::Continuous {
        "continuous"
    } else {
        "rectangular"
    };
    let label_shape = opts
        .rfid_media
        .then(|| rfid_label_shape(h_mm > RFID_SETBACK_MIN_LABEL_MM));
    Ok(PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: PrintMode::Standard,
        label: "标准".into(),
        feed_dpi: dpi,
        head_dpi: dpi,
        printable_height_points: max_w_dots,
        min_length_dots: min_l_dots,
        max_length_dots: max_h_dots,
        total_max_length_dots: total_max_l_dots,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        actual_margin_mm: 0.0,
        tape_width_mm: w_mm,
        cross_min_margin_mm: 0.0,
        limitations,
        upright_bitmap: true,
        dots_per_mm: Some(spec.dots_per_mm),
        label_width_mm: Some(w_mm),
        label_length_mm: Some(h_mm),
        media_code: None,
        media_shape: Some(media_shape.into()),
        length_offset_mm: None,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: Some(max_w_dots),
        max_bitmap_height_dots: Some(max_h_dots),
        color_capability: crate::imaging::ColorCapability::Monochrome1Bit,
        dynamic_geometry: false,
        label_shape,
    })
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    let spec = fbpl_spec(printer)?;
    let (w, l) = default_size_mm(spec);
    let has_gap = spec.hardware.standard_gap_sensor;
    Ok(PrintSettings {
        mode: PrintMode::Standard,
        density: Some(spec.default_density as i8),
        cut_mode: CutMode::None,
        label_width_mm: Some(w),
        label_length_mm: Some(l),
        media_sense: Some(if has_gap { "gap" } else { "continuous" }.into()),
        gap_mm: has_gap.then_some(3.0),
        gap_offset_mm: has_gap.then_some(0.0),
        speed_ips: Some(spec.default_speed.as_fbpl_str().to_owned()),
        rotate_180: Some(false),
        thermal_mode: Some("direct_thermal".into()),
        post_print: Some("tear_on".into()),
        backfeed_after_cut: None,
        fbpl_quality: spec.commands.set_printquality.then(|| "standard".into()),
        rfid_media: spec.hardware.rfid.then_some(false),
        ..Default::default()
    })
}

pub fn resolve(
    printer: &Printer,
    mut settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    let spec = fbpl_spec(printer)?;
    if settings.mode == PrintMode::Default {
        settings.mode = PrintMode::Standard;
    }
    let def = defaults(printer)?;
    settings.density.get_or_insert(spec.default_density as i8);
    settings.label_width_mm = settings.label_width_mm.or(def.label_width_mm);
    settings.label_length_mm = settings.label_length_mm.or(def.label_length_mm);
    settings.media_sense = settings.media_sense.or(def.media_sense);
    if matches!(settings.media_sense.as_deref(), Some("gap" | "black_mark")) {
        settings.gap_mm.get_or_insert(3.0);
        settings.gap_offset_mm.get_or_insert(0.0);
    }
    settings.speed_ips = settings.speed_ips.or(def.speed_ips);
    settings.rotate_180.get_or_insert(false);
    settings.thermal_mode = settings.thermal_mode.or(def.thermal_mode);
    settings.post_print = settings.post_print.or(def.post_print);
    if spec.commands.set_printquality {
        settings.fbpl_quality = settings.fbpl_quality.or(def.fbpl_quality);
    }
    if spec.hardware.rfid {
        settings.rfid_media.get_or_insert(false);
    }
    let prof = profile(printer, &settings)?;
    let mut norm = effective_option_support(printer, &settings)?;
    norm.allow(PrintOptionField::ThermalMode);
    norm.normalize_unset_unsupported(&mut settings);
    settings.margin_mm = None;
    Ok((settings, prof))
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    let spec = fbpl_spec(printer)?;
    let opts = fbpl_options(settings, printer)?;
    let probe: FbplProbeStatus =
        serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
    if probe.reported_model.is_some() {
        ensure!(
            probe.matched_model.as_deref() == Some(spec.name),
            "设备型号与登记机型不符"
        );
    }
    ensure!(
        !probe.device_state.blocking,
        "{}",
        probe.device_state.short_error()
    );
    let mut warnings = Vec::new();
    if probe.consumables.paper == FbplConsumableLevel::Low {
        warnings.push("标签纸余量偏低".into());
    }
    if opts.thermal_mode == FbplThermalMode::ThermalTransfer {
        ensure!(
            !matches!(
                probe.consumables.ribbon,
                FbplConsumableLevel::Empty | FbplConsumableLevel::Jam
            ),
            "热转印模式缺少碳带"
        );
        if probe.consumables.ribbon == FbplConsumableLevel::Low {
            warnings.push("碳带余量偏低".into());
        }
    }
    Ok(warnings)
}

pub fn media_signature(printer: &Printer) -> Result<Option<String>> {
    let cap = &printer.capabilities;
    if cap.is_null() {
        return Ok(None);
    }
    let Ok(probe) = serde_json::from_value::<FbplProbeStatus>(cap.clone()) else {
        return Ok(None);
    };
    let spec = fbpl_spec(printer)?;
    if probe.reported_model.is_some() && probe.matched_model.as_deref() != Some(spec.name) {
        return Ok(None);
    }
    let fields = json!(["brother_fbpl", spec.name, probe.matched_model]);
    Ok(Some(crate::model::digest_hex(&serde_json::to_vec(
        &fields,
    )?)))
}

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let spec = fbpl_spec(printer)?;
    let default_settings = defaults(printer)?;
    let default_profile = profile(printer, &default_settings)?;
    let mut media_senses = vec!["continuous"];
    if spec.hardware.standard_gap_sensor {
        media_senses.push("gap");
    }
    if spec.hardware.black_mark_sensor {
        media_senses.push("black_mark");
    }
    let mut post_prints = vec!["tear_on", "tear_off"];
    if spec.hardware.optional_peeler {
        post_prints.push("peel");
    }
    if spec.hardware.optional_cutter {
        post_prints.push("full_cutter");
    }
    if spec.hardware.optional_partial_cutter {
        post_prints.push("partial_cutter");
    }
    let speeds: Vec<&str> = spec
        .supported_speeds
        .iter()
        .map(|s| s.as_fbpl_str())
        .collect();
    let support = model_option_support(printer)?;
    let has_cutter = support.supports(PrintOptionField::CutEveryN);
    let thermal_values = if support.supports(PrintOptionField::ThermalMode) {
        json!(["direct_thermal", "thermal_transfer"])
    } else {
        json!(["direct_thermal"])
    };
    let size_bounds = crate::models::brother_fbpl_catalog::size_bounds_json(spec);
    let fields = json!({
        "mode": {"supported": false, "values": [PrintMode::Standard], "reason": "请通过打印速度档位设置"},
        "density": {"supported": support.supports(PrintOptionField::Density), "min": spec.density_range.0, "max": spec.density_range.1, "step": 1},
        "cut_mode": {"supported": has_cutter, "values": if has_cutter { json!(["each_label", "after_job", "every_n"]) } else { json!(["none"]) }},
        "cut_every_n": {"supported": support.supports(PrintOptionField::CutEveryN), "min": 1, "max": 1000, "step": 1, "reason": "该机型不支持切刀"},
        "half_cut": {"supported": support.supports(PrintOptionField::HalfCut), "reason": "请通过出纸处理选择半切"},
        "half_cut_continuous": {"supported": support.supports(PrintOptionField::ContinuousHalfCut), "reason": "该机型不支持连续半切"},
        "half_cut_error_detection": {"supported": support.supports(PrintOptionField::HalfCutErrorDetection), "reason": "该机型不支持半切异常检测"},
        "drop_stop": {"supported": support.supports(PrintOptionField::DropStop), "reason": "该机型不支持智能感应裁切"},
        "chain_print": {"supported": support.supports(PrintOptionField::ChainPrint), "reason": "该机型不支持链式打印"},
        "special_tape_no_cut": {"supported": support.supports(PrintOptionField::SpecialTapeNoCut), "reason": "该机型不支持特殊色带（不剪切）"},
        "margin_mm": {
            "supported": support.supports(PrintOptionField::MarginMm), "adjustable": false, "min": 0.0, "max": 0.0,
            "cross_min_mm": 0.0, "step": null, "unit": "mm",
            "reason": "边距请在布局中设置", "note": "边距请在布局中设置"
        },
        "mirror": {"supported": support.supports(PrintOptionField::Mirror)},
        "reverse_order": {"supported": support.supports(PrintOptionField::ReverseOrder)},
        "collate": {"supported": true},
        "tiling": super::tiling_field(printer, &default_settings),
        "expected_media_type": {"supported": support.supports(PrintOptionField::ExpectedMediaType), "values": []},
        "acknowledge_media_recommendations": {"supported": support.supports(PrintOptionField::AcknowledgeMediaRecommendations), "reason": "无需确认"},
        "label_width_mm": {
            "supported": support.supports(PrintOptionField::LabelWidthMm),
            "min": brother_fbpl::MIN_LABEL_WIDTH_001MM as f64 / 100.0,
            "max": spec.confirmed_width_ceiling_001mm as f64 / 100.0,
            "confirmed": spec.max_print_width_001mm.is_some(),
            "unit": "mm"
        },
        "label_length_mm": {
            "supported": support.supports(PrintOptionField::LabelLengthMm),
            "min": spec.min_length_001mm as f64 / 100.0,
            "max": spec.max_length_001mm as f64 / 100.0,
            "unit": "mm"
        },
        "media_sense": {"supported": support.supports(PrintOptionField::MediaSense), "values": media_senses},
        "gap_mm": {"supported": support.supports(PrintOptionField::GapMm), "min": 0.1, "max": 25.4, "step": 0.1, "unit": "mm"},
        "gap_offset_mm": {"supported": support.supports(PrintOptionField::GapOffsetMm), "min": 0.0, "max": spec.max_length_001mm as f64 / 100.0, "step": 0.1, "unit": "mm"},
        "speed_ips": {"supported": support.supports(PrintOptionField::SpeedIps), "values": speeds, "unit": "ips"},
        "rotate_180": {"supported": support.supports(PrintOptionField::Rotate180)},
        "thermal_mode": {"supported": support.supports(PrintOptionField::ThermalMode), "values": thermal_values, "reason": "该机型仅支持热敏打印"},
        "post_print": {"supported": support.supports(PrintOptionField::PostPrint), "values": post_prints},
        "backfeed_after_cut": {"supported": support.supports(PrintOptionField::BackfeedAfterCut), "reason": "该机型不支持切后回退"},
        "fbpl_quality": {"supported": support.supports(PrintOptionField::FbplQuality), "values": if support.supports(PrintOptionField::FbplQuality) { json!(["draft", "standard", "optimum"]) } else { json!([]) }, "reason": "仅便携 RJ 机型支持"},
        "rfid_media": if support.supports(PrintOptionField::RfidMedia) {
            json!({
                "supported": true,
                "min_pitch_mm": RFID_MIN_PITCH_MM,
                "disallowed_media_sense": ["continuous"],
                "disallowed_post_print": ["peel", "full_cutter", "partial_cutter"],
                "encoding_supported": false,
                "label_shapes": [
                    {
                        "min_label_length_mm_exclusive": RFID_SETBACK_MIN_LABEL_MM,
                        "label_shape": rfid_label_shape(true),
                    },
                    {
                        "min_label_length_mm_exclusive": null,
                        "label_shape": rfid_label_shape(false),
                    },
                ],
                "note": "暂未开放 RFID 写码参数"
            })
        } else {
            json!({
                "supported": false,
                "reason": "该机型不支持 RFID"
            })
        },
    });
    Ok(json!({
        "adapter": printer.config.adapter,
        "model": printer.config.model,
        "native": true,
        "color_capability": crate::imaging::color_capability_for(&printer.config.adapter, &printer.config.model),
        "default_settings": default_settings,
        "modes": [default_profile],
        "loaded_media": label_types::media(printer),
        "device_maintenance": Value::Null,
        "persistent_settings_note": PERSISTENT_SETTINGS_NOTE,
        "size_bounds": size_bounds,
        "recommendations": {"settings": {}, "requires_ack_if_overridden": false},
        "material_constraints": Value::Null,
        "warnings": [],
        "fields": fields,
        "configuration_sources": ["device", "last_used", "current"],
        "copies": {"min": 1, "max": copies_max(printer), "max_output_pages": 1000},
        "limits": {"max_source_pages": 100, "max_png_bytes": 8_388_608, "max_source_bytes": 20_971_520, "max_encoded_bytes": 67_108_864}
    }))
}
