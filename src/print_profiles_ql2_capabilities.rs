//! Brother next-generation QL2 (`ql2-bson`) capabilities payload builder.
use super::{
    color_capability, defaults, effective_option_support, profile, ql2_model, shape, shape_str,
};
use crate::{
    imaging::ColorCapability,
    label_types,
    model::Printer,
    native_payload,
    print_profiles::{PrintOptionField, copies_max, tiling_field},
    print_settings::{PrintMode, PrintSettings},
    protocol::brother_ql2::{self, Ql2PrintOptions},
};
use anyhow::{Context, Result};
use serde_json::{Value, json};

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let ql2 = ql2_model(printer)?;
    let default_settings = defaults(printer)?;
    let support = effective_option_support(printer, &default_settings)?;
    let eff_cap = color_capability(printer);
    let two_color_supported = support.supports(PrintOptionField::TwoColor);
    let mut modes = vec![PrintMode::Standard, PrintMode::HighQuality];
    if ql2.high_res_feed.is_some() {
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
    if two_color_supported {
        warnings.push("检测到黑红卷，支持黑红或黑白打印".into());
    } else if two_color_detected {
        warnings.push("检测到黑红卷，当前按黑白打印".into());
    }
    if default_profile.dynamic_geometry {
        warnings.push("已按耗材芯片自动适配尺寸".into());
    } else if let shape::ChipResolution::Invalid(err) = shape::inspect_unknown_chip(ql2, printer) {
        warnings.push(format!("芯片耗材不可用：{err}"));
    }
    let std_opts = Ql2PrintOptions::default_for(ql2);
    let std_feed_dpi = f64::from(ql2.standard_feed.feed_dpi);
    let media_choices: Vec<Value> = brother_ql2::supported_media(ql2)
        .into_iter()
        .map(|m| {
            let fixed_dots = m
                .is_die_cut()
                .then(|| std_opts.resolved_margin_dots(ql2, m).unwrap_or(0));
            let fixed_mm = fixed_dots.map(|dots| f64::from(dots) * 25.4 / std_feed_dpi);
            json!({
                "code": m.code,
                "name": m.name,
                "kind": m.kind,
                "kind_label": m.kind.label(),
                "shape": shape_str(m.shape),
                "label_shape": shape::catalog_label_shape(ql2, m),
                "width_mm": m.width_mm,
                "length_mm": m.length_mm,
                "printable_pins": m.printable_pins,
                "printable_length_dots_300": m.printable_length_dots_300,
                "width_offset_dots": m.width_offset_dots,
                "length_offset_dots": m.length_offset_dots,
                "fixed_margin_dots_300": fixed_dots,
                "fixed_margin_mm": fixed_mm,
                "energy_up": m.energy_up,
                "two_color_capable": m.two_color_capable && ql2.options.two_color_black_red,
            })
        })
        .collect();
    let cont_min = f64::from(ql2.standard_feed.margin_dots.0) * 25.4 / std_feed_dpi;
    let cont_max = (f64::from(ql2.standard_feed.margin_dots.1) * 25.4 / std_feed_dpi).min(127.0);
    let margin_field = if default_profile.label_length_mm.is_some() {
        json!({
            "supported": false,
            "adjustable": false,
            "fixed": 0.0,
            "min": 0.0,
            "max": 0.0,
            "continuous_min": cont_min,
            "continuous_max": cont_max,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "reason": "模切标签边距固定为 0",
            "note": "模切标签边距固定为 0"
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
            "continuous_min": cont_min,
            "continuous_max": cont_max,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "note": "设备边距将自动调整"
        })
    };
    let (min_density, max_density) = ql2.options.density_range;
    let cut_mode_field = if ql2.cutter.auto_cut {
        json!({"supported": true, "values": ["each_label", "after_job", "every_n", "none"]})
    } else {
        json!({"supported": false, "values": ["none"], "reason": "该机型不支持自动切刀"})
    };
    let two_color_reason = if !ql2.options.two_color_black_red {
        "该机型不支持黑红打印"
    } else {
        "仅 62 mm 连续黑红卷支持黑红打印"
    };
    let fields = json!({
        "mode": {"supported": true, "values": modes},
        "two_color_modes": {
            "supported": two_color_supported,
            "values": if two_color_supported { json!(["standard"]) } else { json!([]) }
        },
        "density": {"supported": support.supports(PrintOptionField::Density), "optional": true, "min": min_density, "max": max_density, "step": 1},
        "cut_mode": cut_mode_field,
        "cut_every_n": {"supported": support.supports(PrintOptionField::CutEveryN), "min": 1, "max": ql2.cutter.cut_every_max, "step": 1, "reason": "该机型不支持自动切刀"},
        "cut_at_end": {"supported": support.supports(PrintOptionField::CutAtEnd), "reason": "该机型不支持自动切刀"},
        "custom_record": {"supported": support.supports(PrintOptionField::CustomRecord), "max_bytes": ql2.options.custom_record_max_bytes},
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
        "tiling": tiling_field(printer, &default_settings),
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
        "default_settings": default_settings,
        "modes": profiles,
        "loaded_media": label_types::media(printer),
        "ql2_hardware": {
            "head_pins": ql2.head_pins,
            "head_dpi": ql2.head_dpi,
            "standard_feed": ql2.standard_feed,
            "high_res_feed": ql2.high_res_feed,
            "cutter": ql2.cutter,
        },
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
