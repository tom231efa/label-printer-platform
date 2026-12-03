//! Brother P-touch (`brother_raster`) print profiles, option validation, capabilities, and media checks.
#[path = "print_profiles_brother_capabilities.rs"]
mod caps;

pub use caps::capabilities;

use crate::{
    model::Printer,
    models::Series,
    print_profiles::{
        FoldLine, FoldLineStyle, LabelShape, LabelShapeKind, LabelTails, LaminateZone,
        OptionSupport, PrintOptionField, PrintProfile, ShapeAxis, ShapeRect,
    },
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother,
};
use anyhow::{Context, Result, bail, ensure};

const HIGH_QUALITY_FROM_WIDTH_MM: u8 = 36;

/// The series of a configured Brother printer, from the model table.
fn brother_series(printer: &Printer) -> Result<&'static Series> {
    crate::models::brother_series(&printer.config.model).context("不支持该机型")
}

pub(crate) fn model_option_support(printer: &Printer) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let series = brother_series(printer)?;
    let mut support = OptionSupport::from_fields(&[
        ChainPrint,
        SpecialTapeNoCut,
        MarginMm,
        Mirror,
        ReverseOrder,
        ExpectedMediaType,
    ]);
    let cut_every = series.auto_cut && series.cut_every_max > 1;
    support.set(CutEveryN, cut_every);
    support.set(CutFirstGroupN, cut_every);
    support.set(HalfCut, series.half_cut);
    Ok(support)
}

pub(crate) fn effective_option_support(
    printer: &Printer,
    settings: &PrintSettings,
) -> Result<OptionSupport> {
    use PrintOptionField::*;
    let series = brother_series(printer)?;
    let mut support = model_option_support(printer)?;
    let handled = settings
        .expected_media_type
        .and_then(|kind| brother::options::handling(series, kind));
    let scissors = matches!(
        handled,
        Some(brother::options::Handling::Scissors | brother::options::Handling::Tube)
    );
    let flag = handled == Some(brother::options::Handling::Flag);
    let pvc = handled == Some(brother::options::Handling::PvcTube);
    let full_cut = series.auto_cut && !scissors && !pvc;
    let cut_every = full_cut && !flag && series.cut_every_max > 1;
    let half_cut = series.half_cut
        && !settings
            .expected_media_type
            .is_some_and(|v| !brother::options::supports_half_cut_media(series, v));
    support.set(CutEveryN, cut_every);
    support.set(CutFirstGroupN, cut_every);
    support.set(HalfCut, half_cut);
    support.set(ChainPrint, !flag && !pvc && !scissors);
    support.set(SpecialTapeNoCut, !flag && !pvc);
    support.set(Mirror, !flag && !pvc);
    support.set(MarginMm, !flag);
    Ok(support)
}

fn margin(value: Option<f64>, dpi: u32, default: u16) -> Result<u16> {
    let dots = value.map_or(f64::from(default), |mm| {
        (mm * f64::from(dpi) / 25.4).round()
    });
    ensure!(
        dots.is_finite() && (0.0..=f64::from(u16::MAX)).contains(&dots),
        "设备边距超出范围"
    );
    Ok(dots as u16)
}

pub fn brother_options(
    settings: &PrintSettings,
    printer: &Printer,
) -> Result<brother::options::PrintOptions> {
    use brother::options::{PrintOptions, Resolution};
    let series = brother_series(printer)?;
    let support = model_option_support(printer)?;
    settings.validate_shape()?;
    support.validate_unsupported(settings)?;
    if settings.expected_media_type == Some(0x12) {
        ensure!(
            brother::options::supports_pvc_tube_model(&printer.config.model),
            "该机型不支持 PVC 套管"
        );
    }
    if settings.expected_media_type == Some(0x16) {
        ensure!(
            brother::options::supports_self_laminating_model(&printer.config.model),
            "该机型不支持自覆膜带"
        );
    }
    if let Some(kind @ (0x11 | 0x17)) = settings.expected_media_type {
        ensure!(
            brother::options::supports_tube_model(&printer.config.model, kind),
            "该机型不支持该热缩管"
        );
    }
    let resolution = match settings.mode {
        PrintMode::Standard => Resolution::Standard,
        PrintMode::HighResolution => Resolution::HighResolution,
        PrintMode::Fast => Resolution::HighSpeed,
        PrintMode::HighQuality => Resolution::HighQuality,
        _ => bail!("该机型不支持该打印模式"),
    };
    ensure!(
        !(settings.chain_print && settings.cut_mode == CutMode::AfterJob),
        "结束后切断与链式打印不能同开"
    );
    ensure!(
        series.auto_cut || settings.cut_mode == CutMode::None,
        "{}不支持自动切割",
        series.name
    );
    ensure!(
        !settings.half_cut || series.half_cut,
        "{}不支持半切",
        series.name
    );
    let (auto_cut, cut_every) = match settings.cut_mode {
        CutMode::EachLabel => (true, 1),
        CutMode::EveryN => {
            ensure!(series.cut_every_max > 1, "{}不支持间隔切割", series.name);
            (
                true,
                u8::try_from(settings.cut_every_n.context("缺少切割间隔")?)
                    .ok()
                    .filter(|pages| *pages <= series.cut_every_max)
                    .with_context(|| {
                        format!("{}间隔切割最多 {} 张", series.name, series.cut_every_max)
                    })?,
            )
        }
        _ => (false, 0),
    };
    ensure!(
        !settings.special_tape_no_cut || settings.cut_mode == CutMode::None,
        "特殊色带（不剪切）只能与不切割组合"
    );
    let cut_first_group = match settings.cut_first_group_n {
        Some(first) => Some(
            u8::try_from(first)
                .ok()
                .filter(|&v| auto_cut && cut_every > 1 && v >= 1 && v < cut_every)
                .context("首组切割张数须小于间隔张数且至少为 1")?,
        ),
        None => None,
    };
    let special = settings.special_tape_no_cut
        || (settings.cut_mode == CutMode::None
            && !settings.chain_print
            && settings.expected_media_type != Some(0x12));
    let mut options = PrintOptions {
        resolution,
        auto_cut,
        half_cut: settings.half_cut,
        chain: settings.chain_print,
        special_tape_no_cut: special,
        cut_every,
        cut_first_group,
        margin_dots: 0,
        mirror: settings.mirror,
        copies: 1,
        expected_media_type: settings.expected_media_type,
        series,
    };
    // The smallest documented margin of the mode is the default.
    let feed = options.feed()?;
    options.margin_dots = margin(settings.margin_mm, feed.dpi, options.margin_limits()?.0)?;
    options.validate()?;
    Ok(options)
}

struct ShapeMetadata {
    label_width_mm: Option<f64>,
    label_length_mm: Option<f64>,
    length_offset_mm: Option<f64>,
    media_shape: String,
    label_shape: Option<LabelShape>,
}

fn shape_metadata(
    expected_media_type: Option<u8>,
    series: &Series,
    width_code: u8,
    feed_dpi: u32,
    cross_min_margin_mm: f64,
) -> ShapeMetadata {
    match expected_media_type {
        Some(0x13) => {
            let fle = series.fle;
            let shape = LabelShape {
                tails: Some(LabelTails {
                    leading_mm: None,
                    trailing_mm: Some(40.0),
                    leading_width_mm: None,
                    trailing_width_mm: Some(7.0),
                }),
                folds: vec![FoldLine {
                    position_axis: ShapeAxis::Cross,
                    position_mm: None,
                    position_ratio: Some(0.5),
                    style: Some(FoldLineStyle::Fold),
                    invert_back_panel: Some(true),
                }],
                ..LabelShape::new(LabelShapeKind::Flag)
            };
            ShapeMetadata {
                label_width_mm: fle.map(|f| f64::from(f.width_code)),
                label_length_mm: fle.map(|f| f64::from(f.length_mm)),
                length_offset_mm: fle.map(|f| f64::from(f.margin) * 25.4 / f64::from(feed_dpi)),
                media_shape: shape.kind.as_media_shape_str().to_owned(),
                label_shape: Some(shape),
            }
        }
        Some(0x16) => {
            // Physical opaque strip width on self-laminating tape: 10 mm on 24 mm, 15 mm on 36 mm.
            let white_band_mm = match width_code {
                36 => Some(15.0),
                24 => Some(10.0),
                _ => None,
            };
            let laminate_zone = white_band_mm.map(|band| {
                let cross_start_mm =
                    ((band - cross_min_margin_mm).max(0.0) * 100.0).round() / 100.0;
                LaminateZone {
                    region: ShapeRect {
                        cross_start_mm: Some(cross_start_mm),
                        ..ShapeRect::default()
                    },
                    outside_printable: false,
                }
            });
            let shape = LabelShape {
                laminate_zone,
                ..LabelShape::new(LabelShapeKind::SelfLaminating)
            };
            ShapeMetadata {
                label_width_mm: None,
                label_length_mm: None,
                length_offset_mm: None,
                media_shape: shape.kind.as_media_shape_str().to_owned(),
                label_shape: Some(shape),
            }
        }
        Some(0x11 | 0x12 | 0x17) => {
            let shape = LabelShape::new(LabelShapeKind::Tube);
            ShapeMetadata {
                label_width_mm: None,
                label_length_mm: None,
                length_offset_mm: None,
                media_shape: shape.kind.as_media_shape_str().to_owned(),
                label_shape: Some(shape),
            }
        }
        _ => ShapeMetadata {
            label_width_mm: None,
            label_length_mm: None,
            length_offset_mm: None,
            media_shape: LabelShapeKind::Continuous.as_media_shape_str().to_owned(),
            label_shape: None,
        },
    }
}

pub fn profile(printer: &Printer, settings: &PrintSettings) -> Result<PrintProfile> {
    let w = super::effective_width(printer)?;
    let series = brother_series(printer)?;
    let o = brother_options(settings, printer)?;
    let (min, max) = o.raster_limits()?;
    let (min_margin, max_margin) = o.margin_limits()?;
    let total_max = max.saturating_add(2 * u32::from(o.margin_dots));
    let (height, _) = o.area(w)?;
    let tape_mm = if o.is_pvc_tube()
        && let Some(pvc) = brother::options::pvc_tube_size(w)
    {
        f64::from(pvc.diameter_mm)
    } else if let Some(kind) = o.expected_media_type
        && let Some(tube) = series.tubes_for(kind).and_then(|tubes| tubes.size(w))
    {
        f64::from(tube.0)
    } else {
        crate::models::width_mm("brother_raster", w)
    };
    let label = match settings.mode {
        PrintMode::Standard => "标准",
        PrintMode::Fast => "高速",
        PrintMode::HighResolution => "高分辨率",
        PrintMode::HighQuality => "高品质",
        _ => unreachable!(),
    };
    let mut limitations = if settings.mode == PrintMode::Standard {
        vec![]
    } else if series.hg_tape {
        vec!["仅限 HG 标签带".into()]
    } else if series.reports_power {
        vec!["仅限黑字覆膜带并接通电源".into()]
    } else {
        vec!["仅限黑字覆膜带".into()]
    };
    if settings.expected_media_type == Some(0x17) {
        limitations.push("热缩管 3:1 不自动切割，请用剪刀裁切".into());
    } else if settings.expected_media_type == Some(0x13) {
        limitations.push("模切旗帜仅支持 21×45 mm".into());
    } else if settings.expected_media_type == Some(0x12) {
        limitations.push("PVC 套管不自动全切，可选半切".into());
    }
    let feed = o.feed()?.dpi;
    let head = series.head_dpi;
    let printable_height_mm = f64::from(height) * 25.4 / f64::from(head);
    let cross_min_margin_mm = ((tape_mm - printable_height_mm) / 2.0).max(0.0);
    let shape = shape_metadata(o.expected_media_type, series, w, feed, cross_min_margin_mm);
    Ok(PrintProfile {
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        id: settings.mode,
        label: label.into(),
        feed_dpi: feed,
        head_dpi: head,
        printable_height_points: height,
        min_length_dots: min,
        max_length_dots: max.min(crate::imaging::MAX_EDGE),
        total_max_length_dots: total_max,
        margin_dots: o.margin_dots,
        min_margin_dots: min_margin,
        max_margin_dots: max_margin,
        actual_margin_mm: f64::from(o.margin_dots) * 25.4 / f64::from(feed),
        tape_width_mm: tape_mm,
        cross_min_margin_mm,
        limitations,
        upright_bitmap: false,
        dots_per_mm: None,
        label_width_mm: shape.label_width_mm,
        label_length_mm: shape.label_length_mm,
        media_code: None,
        media_shape: Some(shape.media_shape),
        length_offset_mm: shape.length_offset_mm,
        center_hole_no_print_mm: None,
        max_bitmap_width_dots: None,
        max_bitmap_height_dots: None,
        color_capability: crate::imaging::ColorCapability::Monochrome1Bit,
        dynamic_geometry: false,
        label_shape: shape.label_shape,
    })
}

/// Apply Brother status / width defaults to `settings`.
fn apply_defaults(printer: &Printer, series: &'static Series, w: u8, settings: &mut PrintSettings) {
    use brother::options::{Handling, allows_advanced_modes, handling};
    let status =
        serde_json::from_value::<brother::BrotherStatus>(printer.capabilities.clone()).ok();
    // Wide tape starts in the high quality mode where the loaded tape allows the mode.
    settings.mode = if w >= HIGH_QUALITY_FROM_WIDTH_MM
        && series.high_quality
        && status.as_ref().is_some_and(allows_advanced_modes)
    {
        PrintMode::HighQuality
    } else {
        PrintMode::Standard
    };
    let pvc_width = brother::options::supports_pvc_tube_model(&printer.config.model)
        && brother::options::pvc_tube_size(w).is_some();
    let status_kind = status.map(|status| status.media_type).filter(|&kind| {
        if pvc_width {
            kind == 0x12
        } else if kind == 0x16 {
            brother::options::supports_self_laminating_model(&printer.config.model)
                && matches!(w, 24 | 36)
                && series.tape(w).is_ok()
        } else if kind == 0x12 {
            false
        } else if matches!(kind, 0x11 | 0x17) {
            brother::options::supports_tube_model(&printer.config.model, kind)
        } else {
            handling(series, kind).is_some()
        }
    });
    // When status is absent or reports an unsupported medium, fall back for special-medium-only
    // registered widths (5/11/21/31 on PT-P900, or PVC diameters 25..65 on PT-E800T/E800TK/E850TKW)
    // so capabilities stay readable before the first status query; preflight still enforces exact live match.
    let kind = status_kind.or_else(|| {
        if series.tape(w).is_ok() {
            None
        } else if series.fle.is_some_and(|fle| fle.width_code == w) {
            series.fle.map(|fle| fle.media_type)
        } else if brother::options::supports_pvc_tube_model(&printer.config.model)
            && brother::options::pvc_tube_size(w).is_some()
        {
            Some(0x12)
        } else {
            series
                .tubes
                .iter()
                .find(|tubes| {
                    brother::options::supports_tube_model(&printer.config.model, tubes.media_type)
                        && tubes.size(w).is_some()
                })
                .map(|tubes| tubes.media_type)
        }
    });
    if !series.auto_cut {
        settings.cut_mode = CutMode::None;
        settings.cut_every_n = None;
        settings.half_cut = false;
    } else if !series.half_cut {
        settings.half_cut = false;
    }
    if let Some(kind) = kind {
        settings.expected_media_type = Some(kind);
        match handling(series, kind) {
            Some(Handling::Scissors | Handling::Tube) => {
                settings.cut_mode = CutMode::None;
                settings.special_tape_no_cut = true;
            }
            Some(Handling::PvcTube) => {
                settings.mode = PrintMode::Standard;
                settings.cut_mode = CutMode::None;
                settings.cut_every_n = None;
                settings.half_cut = false;
                settings.chain_print = false;
                settings.special_tape_no_cut = false;
                settings.mirror = false;
            }
            Some(Handling::Flag) => {
                settings.cut_mode = CutMode::EachLabel;
                settings.cut_every_n = None;
                settings.half_cut = false;
                settings.chain_print = false;
                settings.special_tape_no_cut = false;
                settings.mirror = false;
            }
            Some(Handling::SelfLaminating) => {
                settings.mode = PrintMode::Standard;
            }
            _ => {}
        }
    }
}

pub fn defaults(printer: &Printer) -> Result<PrintSettings> {
    let mut settings = PrintSettings::default();
    apply_defaults(
        printer,
        brother_series(printer)?,
        super::effective_width(printer)?,
        &mut settings,
    );
    let p = profile(printer, &settings)?;
    settings.margin_mm = Some(p.actual_margin_mm);
    Ok(settings)
}

pub fn resolve(
    printer: &Printer,
    mut settings: PrintSettings,
) -> Result<(PrintSettings, PrintProfile)> {
    let support = model_option_support(printer)?;
    if settings.mode == PrintMode::Default {
        settings.mode = defaults(printer)?.mode;
    }
    if settings.expected_media_type.is_none() && printer.capabilities["source"] != "brother_web" {
        let pvc_width = super::effective_width(printer).ok().is_some_and(|w| {
            brother::options::supports_pvc_tube_model(&printer.config.model)
                && brother::options::pvc_tube_size(w).is_some()
        });
        settings.expected_media_type = if pvc_width {
            Some(0x12)
        } else {
            printer.capabilities["media_type"]
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
        };
    }
    let p = profile(printer, &settings)?;
    support.normalize_unset_unsupported(&mut settings);
    settings.margin_mm = Some(p.actual_margin_mm);
    settings.special_tape_no_cut = brother_options(&settings, printer)?.special_tape_no_cut;
    Ok((settings, p))
}

pub fn validate_media(printer: &Printer, settings: &PrintSettings) -> Result<Vec<String>> {
    let options = brother_options(settings, printer)?;
    let source = printer.capabilities["source"].as_str();
    if source == Some("brother_web") {
        let configured_width = super::width(printer)?;
        ensure!(
            !options.is_pvc_tube() && brother::options::pvc_tube_size(configured_width).is_none(),
            "请先同步完整设备状态"
        );
        let web_state = brother::status::evaluate_web(&printer.capabilities);
        ensure!(!web_state.blocking, "{}", web_state.short_error());
        ensure!(
            printer.capabilities["model_name"] == printer.config.model
                && printer.capabilities["device_status"] == "READY"
                && printer.capabilities["command_mode"] == "P-touch Template",
            "设备型号或状态未就绪，请重新同步"
        );
        ensure!(
            printer.capabilities["width_mm"].as_f64()
                == Some(crate::models::width_mm("brother_raster", configured_width)),
            "装载带宽与配置不符"
        );
        return Ok(vec![]);
    }
    if source == Some("brother_web_snmp") {
        ensure!(
            printer.capabilities["model_name"] == printer.config.model
                && printer.capabilities["device_status"] == "READY"
                && printer.capabilities["command_mode"] == "P-touch Template",
            "设备型号或状态未就绪，请重新同步"
        );
    }
    let status: brother::BrotherStatus =
        serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
    brother::status::check_ready(&status)?;
    options.validate_for_status(&status, super::width(printer)?)?;
    Ok(vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PrinterInput;
    use serde_json::{Value, json};

    fn brother_printer(model: &str, width: u8, capabilities: Value) -> Printer {
        Printer {
            id: format!("test-{model}"),
            config: PrinterInput {
                name: model.into(),
                manufacturer: "Brother".into(),
                model: model.into(),
                location: "Test".into(),
                adapter: "brother_raster".into(),
                endpoint: "tcp://127.0.0.1:9100".into(),
                web_url: None,
                media_width_mm: Some(width),
                enabled: true,
            },
            capabilities,
            status: "ready".into(),
            last_seen: Some(1),
            last_error: None,
            created_at: 1,
        }
    }

    fn brother_status_json(model_code: u8, width_code: u8, media_type: u8) -> Value {
        let mut frame = [0u8; 32];
        frame[0] = 0x80;
        frame[1] = 0x20;
        frame[2] = 0x42;
        frame[3] = 0x30;
        frame[4] = model_code;
        frame[10] = width_code;
        frame[11] = media_type;
        frame[24] = 1; // white tape
        frame[25] = 8; // black text
        let st = brother::parse_status(&frame).unwrap();
        serde_json::to_value(&st).unwrap()
    }

    #[test]
    fn observed_width_drives_profile_and_warns_when_registered_width_differs() {
        // PT-P950NW registered 24 mm, probed with 12 mm laminated tape.
        let p = brother_printer("PT-P950NW", 24, brother_status_json(0x70, 12, 1));
        let def = defaults(&p).unwrap();
        let prof = profile(&p, &def).unwrap();
        assert_eq!(prof.tape_width_mm, 12.0);
        assert_eq!(prof.printable_height_points, 150);

        let caps = capabilities(&p).unwrap();
        let modes = caps["modes"].as_array().unwrap();
        assert!(!modes.is_empty());
        for m in modes {
            assert_eq!(m["tape_width_mm"], json!(12.0));
            assert_eq!(m["printable_height_points"], json!(150));
        }
        let warnings: Vec<&str> = caps["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            warnings.contains(&"装载与登记带宽不符"),
            "expected registered mismatch warning, got {warnings:?}"
        );
        // Live print validation must STILL block until registered width matches loaded tape.
        assert!(validate_media(&p, &def).is_err());

        // PT 3.5 mm uses width code 4 on both config and status -> no false mismatch warning.
        let p35 = brother_printer("PT-P950NW", 4, brother_status_json(0x70, 4, 1));
        let prof35 = profile(&p35, &defaults(&p35).unwrap()).unwrap();
        assert_eq!(prof35.tape_width_mm, 3.5);
        assert!(
            capabilities(&p35).unwrap()["warnings"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        // Unprobed printer falls back to registered 24 mm with no mismatch warning.
        let unprobed = brother_printer("PT-P950NW", 24, json!({}));
        let prof_unprobed = profile(&unprobed, &defaults(&unprobed).unwrap()).unwrap();
        assert_eq!(prof_unprobed.tape_width_mm, 24.0);
        assert_eq!(prof_unprobed.printable_height_points, 320);
        assert!(
            capabilities(&unprobed).unwrap()["warnings"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        // brother_web fallback reporting 12 mm when registered at 24 mm also follows 12 mm & warns.
        let web_p = brother_printer(
            "PT-P950NW",
            24,
            json!({
                "source": "brother_web",
                "model_name": "PT-P950NW",
                "device_status": "READY",
                "command_mode": "P-touch Template",
                "width_mm": 12.0
            }),
        );
        let prof_web = profile(&web_p, &defaults(&web_p).unwrap()).unwrap();
        assert_eq!(prof_web.tape_width_mm, 12.0);
        assert_eq!(prof_web.printable_height_points, 150);
        assert!(
            capabilities(&web_p).unwrap()["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "装载与登记带宽不符")
        );
        assert!(validate_media(&web_p, &defaults(&web_p).unwrap()).is_err());
    }
}
