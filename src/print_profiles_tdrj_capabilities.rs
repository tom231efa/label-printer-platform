//! Brother TD / RJ (`td-g-2000`, `td-g-modern`, `rj-g`) capabilities payload builder.
use super::{
    build_profile, default_paper, defaults, effective_option_support, max_custom_length_mm,
    min_custom_length_mm, model_option_support, profile, supports_media_synthesis, tdrj_model,
};
use crate::{
    label_types,
    model::Printer,
    models::brother_tdrj_catalog,
    print_profiles::{PrintOptionField, copies_max, tiling_field},
    print_settings::{PrintMode, PrintSettings},
    protocol::brother_tdrj::MediaSensorMode,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let model = tdrj_model(printer)?;
    let synthesis = supports_media_synthesis(model);
    let default_settings = defaults(printer)?;
    let paper = default_paper(printer, model);
    let mut modes = vec![PrintMode::Standard];
    if model.capabilities.supports_quality_priority {
        modes.push(PrintMode::HighQuality);
    }
    let mut profiles = Vec::with_capacity(modes.len());
    for mode in &modes {
        if synthesis {
            let base = PrintSettings {
                mode: *mode,
                margin_mm: None,
                ..default_settings.clone()
            };
            profiles.push(profile(printer, &base)?);
        } else {
            let w_mm = f64::from(paper.width_01mm) / 10.0;
            let l_mm = (paper.length_01mm > 0).then(|| f64::from(paper.length_01mm) / 10.0);
            profiles.push(build_profile(
                printer,
                model,
                *mode,
                paper.sensor_mode,
                paper.printable_pins,
                (paper.printable_length_dots > 0).then_some(u32::from(paper.printable_length_dots)),
                w_mm,
                l_mm,
                Some("raw".into()),
                if paper.sensor_mode == MediaSensorMode::Continuous {
                    model.limits.min_continuous_margin_dots
                } else {
                    0
                },
                false,
                false,
                Some("请先导入纸张文件".into()),
            ));
        }
    }
    let default_profile = profiles
        .iter()
        .find(|p| p.id == default_settings.mode)
        .context("默认模式缺失")?;
    let mut warnings: Vec<String> = Vec::new();
    if !synthesis {
        warnings.push("请先导入纸张文件".into());
    }
    let support = model_option_support(printer)?;
    let eff_support = effective_option_support(printer, &default_settings)?;
    let min_cont_margin =
        f64::from(model.limits.min_continuous_margin_dots) * 25.4 / f64::from(model.resolution_dpi);
    let max_cont_margin = (f64::from(model.limits.max_continuous_margin_dots) * 25.4
        / f64::from(model.resolution_dpi))
    .min(127.0);
    let active_continuous = eff_support.supports(PrintOptionField::MarginMm);
    let margin_field = if active_continuous {
        json!({
            "supported": true,
            "adjustable": model.limits.min_continuous_margin_dots < model.limits.max_continuous_margin_dots,
            "min": min_cont_margin,
            "max": max_cont_margin,
            "continuous_min": min_cont_margin,
            "continuous_max": max_cont_margin,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "note": "连续纸设备边距"
        })
    } else {
        json!({
            "supported": false,
            "adjustable": false,
            "fixed": 0.0,
            "min": 0.0,
            "max": 0.0,
            "continuous_min": min_cont_margin,
            "continuous_max": max_cont_margin,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "reason": "模切与黑标纸边距固定为 0",
            "note": "模切与黑标纸边距固定为 0"
        })
    };
    let mut senses = Vec::new();
    if model.capabilities.supports_continuous {
        senses.push("continuous");
    }
    if model.capabilities.supports_die_cut {
        senses.push("gap");
    }
    if model.capabilities.supports_black_mark {
        senses.push("black_mark");
    }
    let cut_values = if model.capabilities.supports_auto_cut {
        if model.capabilities.supports_cut_every_n {
            json!(["each_label", "every_n", "none"])
        } else {
            json!(["each_label", "none"])
        }
    } else {
        json!(["none"])
    };
    let mut media_values = brother_tdrj_catalog::supported_media_json(model);
    if synthesis && let Some(items) = media_values.as_array_mut() {
        for item in items {
            item["synthesis_supported"] = json!(true);
        }
    }
    let fields = json!({
        "mode": {"supported": model.capabilities.supports_quality_priority, "values": modes},
        "density": {"supported": support.supports(PrintOptionField::Density), "min": 0, "max": 0, "step": 1, "reason": "该机型不支持独立浓度设置"},
        "cut_mode": {"supported": model.capabilities.supports_auto_cut, "values": cut_values},
        "cut_every_n": {"supported": support.supports(PrintOptionField::CutEveryN), "min": 1, "max": 255, "step": 1, "reason": "该机型不支持间隔切刀"},
        "cut_at_end": {"supported": support.supports(PrintOptionField::CutAtEnd), "reason": "该机型不支持结束后切断"},
        "peeler": {"supported": support.supports(PrintOptionField::Peeler), "reason": "该机型不支持剥离器"},
        "rotate_180": {"supported": support.supports(PrintOptionField::Rotate180), "reason": "该机型不支持硬件旋转 180°"},
        "wait_sec": {"supported": support.supports(PrintOptionField::WaitSec), "min": 0.0, "max": 25.5, "step": 0.1, "unit": "s", "reason": "该机型不支持张间等待"},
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
            "locked": false,
            "allow_custom": synthesis,
            "allow_raw": true,
            "synthesis_supported": synthesis,
            "values": media_values,
        },
        "media_block_base64": {"supported": support.supports(PrintOptionField::MediaBlockBase64), "required": !synthesis},
        "media_sense": {"supported": support.supports(PrintOptionField::MediaSense), "values": senses},
        "label_width_mm": {"supported": support.supports(PrintOptionField::LabelWidthMm), "min": 12.0, "max": model.max_width_mm(), "step": 0.1, "unit": "mm"},
        "label_length_mm": {"supported": support.supports(PrintOptionField::LabelLengthMm), "min": min_custom_length_mm(model), "max": max_custom_length_mm(model), "step": 0.1, "unit": "mm"},
        "gap_mm": {"supported": support.supports(PrintOptionField::GapMm), "min": 0.0, "max": 25.4, "step": 0.1, "unit": "mm"},
        "gap_offset_mm": {"supported": support.supports(PrintOptionField::GapOffsetMm), "min": 0.0, "max": max_custom_length_mm(model), "step": 0.1, "unit": "mm"},
        "expected_media_type": {"supported": support.supports(PrintOptionField::ExpectedMediaType), "values": []},
        "acknowledge_media_recommendations": {"supported": support.supports(PrintOptionField::AcknowledgeMediaRecommendations), "reason": "无需确认"},
    });
    Ok(json!({
        "adapter": printer.config.adapter,
        "model": printer.config.model,
        "native": true,
        "default_settings": default_settings,
        "modes": profiles,
        "loaded_media": label_types::media(printer),
        "tdrj_hardware": brother_tdrj_catalog::hardware_json(model),
        "device_maintenance": Value::Null,
        "recommendations": {"settings": {}, "requires_ack_if_overridden": false},
        "material_constraints": Value::Null,
        "warnings": warnings,
        "fields": fields,
        "configuration_sources": ["device", "last_used", "current"],
        "copies": {"min": 1, "max": copies_max(printer), "max_output_pages": 1000},
        "limits": {"max_source_pages": 100, "max_png_bytes": 8_388_608, "max_source_bytes": 20_971_520, "max_encoded_bytes": 67_108_864}
    }))
}
