//! Epson LabelWorks (`epson_labelworks`) capability descriptors and selectable media choices.
use super::{defaults, effective_option_support, pre_print_cut_support, profile};
use crate::{
    label_types,
    model::Printer,
    models::{Epson, Model},
    print_profiles::{PrintOptionField, copies_max, tiling_field},
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::epson,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};

fn media_choices(model: &Model, device: &Epson) -> Value {
    let codes: &[u8] = &[
        0, 1, 16, 17, 80, 82, 83, 84, 85, 86, 87, 88, 96, 97, 98, 112, 113, 114, 115, 116, 117,
        118, 128, 145, 146, 147, 148, 149, 150, 151,
    ];
    let mut choices = Vec::new();
    for &code in codes {
        let widths = epson::options::supported_widths_for_media(model, device, code);
        if widths.is_empty() {
            continue;
        }
        let w_str = widths
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(" / ");
        let label = match code {
            0 => "常规标签带".to_owned(),
            84 => "模切标签 1（96×150 mm）".to_owned(),
            85 => "模切标签 2（96×75 mm）".to_owned(),
            86 => "模切标签 3（96×50 mm）".to_owned(),
            87 => "模切标签 4（62×75 mm）".to_owned(),
            88 => "模切标签 5（25×50 mm）".to_owned(),
            96 => "36 mm 圆形模切标签（25.4 mm）".to_owned(),
            97 => "36 mm 椭圆模切标签（25.4×38.1 mm）".to_owned(),
            98 => "36 mm 矩形模切标签（25.4×38.1 mm）".to_owned(),
            151 => "50 mm 大卷模切（线缆 / 热缩管）".to_owned(),
            _ => epson::media_name(code).unwrap_or("常规标签带").to_owned(),
        };
        let mut limitations: Vec<String> = match code {
            0 => {
                if device.extended_status {
                    vec![]
                } else {
                    vec![epson::options::UNREADABLE_LIMITS.to_owned()]
                }
            }
            1 => vec![
                format!("支持 {w_str} mm"),
                "需开启镜像打印，不支持半切".to_owned(),
            ],
            16 => vec![
                format!("支持 {w_str} mm"),
                "覆膜区不打印，无半切".to_owned(),
            ],
            17 => vec![format!("支持 {w_str} mm，沿宽向中线对折")],
            82 | 112..=118 => vec![format!("支持 {w_str} mm，不支持半切")],
            84..=88 | 96..=98 => vec!["固定尺寸模切，不支持半切".to_owned()],
            146 | 150 => vec![format!("支持 {w_str} mm"), "请用剪刀，关闭切刀".to_owned()],
            147 => vec![
                format!("支持 {w_str} mm"),
                "请手动裁切，关闭切刀".to_owned(),
            ],
            149 => vec!["不支持半切".to_owned()],
            151 => vec!["按大卷模切规格打印，无半切".to_owned()],
            _ => vec![],
        };
        if code != 0 && !device.extended_status && limitations.is_empty() {
            limitations.push(epson::options::UNREADABLE_LIMITS.to_owned());
        }
        let pre_cut_supported = pre_print_cut_support(
            device,
            widths.first().copied(),
            code,
            None,
            CutMode::EachLabel,
        )
        .supported;
        choices.push(json!({
            "value": code,
            "label": label,
            "limitations": limitations,
            "pre_print_cut_supported": pre_cut_supported,
        }));
    }
    json!(choices)
}

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let model_entry = crate::models::find("epson_labelworks", &printer.config.model)
        .with_context(|| format!("不支持机型 {}", printer.config.model))?;
    let epson_model = epson::profile(&printer.config.model)?;
    let mut default_settings = defaults(printer)?;
    let modes = if epson_model.middle_speed {
        vec![PrintMode::Fast, PrintMode::Medium, PrintMode::Slow]
    } else if epson_model.supports_low_speed() {
        vec![PrintMode::Fast, PrintMode::Slow]
    } else {
        vec![PrintMode::Standard]
    };
    let mut profiles = Vec::new();
    for mode in &modes {
        let base = PrintSettings {
            density: Some(0),
            ..Default::default()
        };
        profiles.push(profile(
            printer,
            &PrintSettings {
                mode: *mode,
                ..base
            },
        )?);
    }
    let mut recommendations = json!({"settings":{},"requires_ack_if_overridden":true});
    let mut warnings: Vec<String> = Vec::new();
    let mut full_cut = true;
    let mut allowed_cuts: &'static [epson::options::CutMode] = &[
        epson::options::CutMode::EachLabel,
        epson::options::CutMode::AfterJob,
        epson::options::CutMode::EveryN,
        epson::options::CutMode::None,
    ];
    let mut winder_installed = false;
    let mut half_cut_36mm_to = false;
    let mut material_support = Value::Null;
    if let Ok(status) = serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()) {
        let constraints = epson::options::MediaConstraints::from_status(&status)?;
        full_cut = constraints.full_cut_allowed;
        allowed_cuts = epson::options::allowed_cut_modes(
            &constraints,
            epson::options::big_roll_spec_from_status(&status),
        );
        winder_installed = status.raw_fields.get("TWS") == Some(&1);
        half_cut_36mm_to = epson::options::half_cut_forbidden_36mm_to(&status);
        let transfer_mirror = status.media_type == 1;
        let raw = constraints.suggestion_bits();
        if raw & (4 | 64) != 0 {
            recommendations["settings"]["mode"] = json!(default_settings.mode);
        }
        if raw & 8 != 0 {
            recommendations["settings"]["density"] = json!(default_settings.density);
        }
        if raw & 2 != 0 || transfer_mirror {
            recommendations["settings"]["mirror"] = json!(default_settings.mirror);
        }
        material_support = serde_json::to_value(&constraints)?;
        warnings.extend(constraints.warnings);
    }
    if crate::print_profiles::registered_width_mismatch(printer).is_some()
        && !warnings
            .iter()
            .any(|w| w == crate::print_profiles::REGISTERED_WIDTH_MISMATCH_WARNING)
    {
        warnings.push(crate::print_profiles::REGISTERED_WIDTH_MISMATCH_WARNING.to_owned());
    }
    recommendations["requires_ack_if_overridden"] = json!(
        recommendations["settings"]
            .as_object()
            .is_some_and(|o| !o.is_empty())
    );
    let default_profile = profiles
        .iter()
        .find(|p| p.id == default_settings.mode)
        .context("默认模式缺失")?;
    default_settings.mode = default_profile.id;
    let media_choices = media_choices(model_entry, epson_model);
    let support = effective_option_support(printer, &default_settings)?;
    let continuous = epson_model.continuous_half_cut;
    let drop_stop_model = epson_model.drop_stop;
    let half_cut = support.supports(PrintOptionField::HalfCut);
    let half_cut_error_detection = support.supports(PrintOptionField::HalfCutErrorDetection);
    let drop_stop = support.supports(PrintOptionField::DropStop);
    let cut_every_supported = support.supports(PrintOptionField::CutEveryN);
    let die_cut_alignment = support.supports(PrintOptionField::DieCutWidthOffset);
    let status_opt =
        serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()).ok();
    let media_type = default_settings
        .expected_media_type
        .or_else(|| status_opt.as_ref().map(|s| s.media_type))
        .unwrap_or(0);
    let pre_cut = pre_print_cut_support(
        epson_model,
        super::super::effective_width(printer).ok(),
        media_type,
        status_opt.as_ref(),
        default_settings.cut_mode,
    );
    let pre_print_cut_field = if pre_cut.supported {
        json!({
            "supported": true,
            "default": true,
            "head_to_cutter_mm": epson_model.head_to_cutter_mm,
            "head_to_cutter_dots": epson_model.head_to_cutter_dots()
        })
    } else {
        json!({"supported": false, "reason": pre_cut.reason.unwrap_or("当前耗材不支持打印前裁切")})
    };
    let drop_stop_reason = if !drop_stop_model {
        "该机型不支持智能感应裁切"
    } else if winder_installed {
        "已装复卷机，不能开启智能感应裁切"
    } else {
        "该耗材不支持智能感应裁切"
    };
    let half_cut_reason = if !epson_model.half_cut {
        "该机型不支持半切"
    } else if half_cut_36mm_to {
        epson::options::HALF_CUT_36MM_TO_REASON
    } else {
        "当前耗材不支持半切"
    };
    let half_cut_continuous_reason = if !continuous {
        "该机型不支持连续半切"
    } else if half_cut_36mm_to {
        epson::options::HALF_CUT_36MM_TO_REASON
    } else {
        "当前耗材不支持半切"
    };
    let half_cut_error_detection_field = if half_cut_error_detection {
        json!({"supported": true})
    } else {
        let reason = if !epson_model.half_cut_error_detection {
            "该机型不支持半切异常检测"
        } else if half_cut_36mm_to {
            epson::options::HALF_CUT_36MM_TO_REASON
        } else {
            "当前耗材不支持半切异常检测"
        };
        json!({"supported": false, "reason": reason})
    };
    let cut_every_reason = if !full_cut {
        "当前耗材不支持全切"
    } else {
        "该模切不支持间隔切割"
    };
    let cut_modes = json!(allowed_cuts);
    let margin_field = json!({
        "supported": support.supports(PrintOptionField::MarginMm),
        "adjustable": false,
        "min": 0.0,
        "max": 0.0,
        "cross_min_mm": default_profile.cross_min_margin_mm,
        "step": null,
        "unit": "mm",
        "reason": "余白请在布局中设置",
        "note": "余白请在布局中设置"
    });
    let mut fields = json!({
        "mode":{"supported":true,"values":modes},"density":{"supported":support.supports(PrintOptionField::Density),"min":-5,"max":5,"step":1,"reason":"该机型不支持独立浓度设置"},
        "cut_mode":{"supported":true,"values":cut_modes},"cut_every_n":{"supported":cut_every_supported,"min":1,"max":1000,"step":1,"reason":cut_every_reason},
        "half_cut":{"supported":half_cut,"reason":half_cut_reason},
        "half_cut_continuous":{"supported":support.supports(PrintOptionField::ContinuousHalfCut),"reason":half_cut_continuous_reason},
        "half_cut_error_detection":half_cut_error_detection_field,
        "drop_stop":{"supported":drop_stop,"reason":drop_stop_reason},
        "pre_print_cut":pre_print_cut_field,
        "chain_print":{"supported":support.supports(PrintOptionField::ChainPrint)},"special_tape_no_cut":{"supported":support.supports(PrintOptionField::SpecialTapeNoCut)},
        "margin_mm":margin_field,
        "mirror":{"supported":support.supports(PrintOptionField::Mirror)},"reverse_order":{"supported":support.supports(PrintOptionField::ReverseOrder)},"collate":{"supported":true},
        "tiling":tiling_field(printer, &default_settings),
        "expected_media_type":{"supported":support.supports(PrintOptionField::ExpectedMediaType),"values":media_choices},
        "acknowledge_media_recommendations":{"supported":support.supports(PrintOptionField::AcknowledgeMediaRecommendations),"reason":"当前耗材无额外要求，无需确认"}
    });
    if die_cut_alignment {
        fields["die_cut_width_offset"] = json!({
            "supported": true, "group": "模切标签对齐", "label": "标签带宽度方向",
            "min": -5, "max": 5, "step": 1, "default": 0
        });
        fields["die_cut_length_offset"] = json!({
            "supported": true, "group": "模切标签对齐", "label": "标签带长度方向",
            "min": -5, "max": 5, "step": 1, "default": 0
        });
    }
    Ok(
        json!({"adapter":printer.config.adapter,"model":printer.config.model,"native":true,
        "color_capability":crate::imaging::color_capability_for(&printer.config.adapter, &printer.config.model),
        "default_settings":default_settings,"modes":profiles,"loaded_media":label_types::media(printer),
        "device_maintenance":if let Some(guide) = epson_model.half_cut_depth_guide {
            json!({"title":"半切深度设定","instructions":"半切偏浅或过深请在设备设置调整","current_values":null,"source":guide})
        } else {
            Value::Null
        },
        "recommendations":recommendations,"material_constraints":material_support,"warnings":warnings,
        "fields":fields,
        "configuration_sources":if crate::print_automation::driver_defaults_known(printer) {
            json!(["device","driver_default","last_used","current"])
        } else {
            json!(["device","last_used","current"])
        },
        "copies":{"min":1,"max":copies_max(printer),"max_output_pages":1000},
        "limits":{"max_source_pages":100,"max_png_bytes":8388608,"max_source_bytes":20971520,"max_encoded_bytes":67108864}}),
    )
}
