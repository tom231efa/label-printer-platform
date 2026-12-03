//! Brother P-touch (`brother_raster`) capability descriptors and selectable media choices.
use super::{brother_series, defaults, effective_option_support, profile};
use crate::{
    label_types,
    model::Printer,
    models::Series,
    print_profiles::{PrintOptionField, PrintProfile, copies_max, tiling_field},
    print_settings::{PrintMode, PrintSettings},
    protocol::brother,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};

/// Supported modes for a Brother series given the current medium handling flags.
fn modes(series: &Series, flags: HandlingFlags) -> Vec<PrintMode> {
    let mut list = vec![PrintMode::Standard];
    if !flags.scissors && !flags.flag && !flags.self_lam && !flags.pvc {
        if series.high_resolution.is_some() {
            list.push(PrintMode::HighResolution);
        }
        if series.high_speed.is_some() {
            list.push(PrintMode::Fast);
        }
        if series.high_quality {
            list.push(PrintMode::HighQuality);
        }
    }
    list
}

/// Selectable Brother media choices for the capability table.
fn media_choices(model: &str, series: &Series) -> Value {
    let mut choices = if series.hg_tape {
        vec![
            json!({"value":null,"label":"自动","limitations":["默认支持覆膜带、非覆膜带和 HG 标签带"]}),
            json!({"value":1,"label":"覆膜带","limitations":["仅标准模式"]}),
            json!({"value":3,"label":"非覆膜带","limitations":["仅标准模式，不支持半切"]}),
            json!({"value":9,"label":"HG 标签带","limitations":[]}),
        ]
    } else {
        vec![
            json!({"value":null,"label":"自动","limitations":["默认仅支持覆膜带和非覆膜带"]}),
            json!({"value":1,"label":"覆膜带","limitations":[]}),
            json!({"value":3,"label":"非覆膜带","limitations":["不支持半切"]}),
        ]
    };
    if series.fabric_and_satin {
        choices.push(
            json!({"value":20,"label":"柔性标识带","limitations":["仅标准模式，不支持半切"]}),
        );
        let fabric_label = if series.tape(18).is_ok() {
            "12/18 mm 布带"
        } else {
            "12 mm 布带"
        };
        choices.push(
            json!({"value":4,"label":fabric_label,"limitations":["仅标准模式，请用剪刀裁切"]}),
        );
        let satin_label = if series.tape(24).is_ok() {
            "12/24 mm 缎带"
        } else {
            "12 mm 缎带"
        };
        choices.push(
            json!({"value":21,"label":satin_label,"limitations":["仅标准模式，请用剪刀裁切"]}),
        );
    }
    for tubes in series.tubes {
        if !brother::options::supports_tube_model(model, tubes.media_type) {
            continue;
        }
        let sizes: Vec<String> = tubes.sizes.iter().map(|size| size.1.to_string()).collect();
        let limitations = vec![format!(
            "支持 {} mm，仅标准模式，请用剪刀裁切",
            sizes.join(" / ")
        )];
        choices.push(json!({
            "value": tubes.media_type,
            "label": format!("热缩管 {}:1", tubes.ratio),
            "limitations": limitations,
        }));
    }
    if let Some(fle) = series.fle {
        choices.push(json!({
            "value": fle.media_type,
            "label": "FLe 模切旗帜",
            "limitations": [
                format!(
                    "固定 {}×{} mm，标准模式、全切",
                    fle.width_code, fle.length_mm
                ),
                "不支持半切、链式打印、不切割和镜像"
            ]
        }));
    }
    if brother::options::supports_self_laminating_model(model) {
        let sl_label = if series.tape(36).is_ok() {
            "24/36 mm 自覆膜带"
        } else {
            "24 mm 自覆膜带"
        };
        choices.push(json!({
            "value": 0x16,
            "label": sl_label,
            "limitations": ["仅标准模式"]
        }));
    }
    if brother::options::supports_pvc_tube_model(model) {
        choices.push(json!({
            "value": 0x12,
            "label": "PVC 套管",
            "limitations": ["支持 2.5–6.5 mm", "不自动全切，可选半切"]
        }));
    }
    json!(choices)
}

/// Capability descriptor for the `margin_mm` field on a Brother printer.
fn margin_field(series: &Series, default_profile: &PrintProfile, flag: bool) -> Value {
    let cont_min = f64::from(series.standard.margin.0) * 25.4 / f64::from(series.standard.dpi);
    let cont_max =
        (f64::from(series.standard.margin.1) * 25.4 / f64::from(series.standard.dpi)).min(127.0);
    if flag && let Some(fle) = series.fle {
        let fixed = f64::from(fle.margin) * 25.4 / f64::from(series.standard.dpi);
        return json!({
            "supported": false,
            "adjustable": false,
            "fixed": fixed,
            "min": fixed,
            "max": fixed,
            "continuous_min": cont_min,
            "continuous_max": cont_max,
            "cross_min_mm": default_profile.cross_min_margin_mm,
            "step": null,
            "unit": "mm",
            "reason": "FLe 模切旗帜边距固定，不可调整",
            "note": "FLe 模切旗帜边距固定，不可调整"
        });
    }
    let min_margin =
        f64::from(default_profile.min_margin_dots) * 25.4 / f64::from(default_profile.feed_dpi);
    let max_margin = (f64::from(default_profile.max_margin_dots) * 25.4
        / f64::from(default_profile.feed_dpi))
    .min(127.0);
    let adjustable = default_profile.min_margin_dots < default_profile.max_margin_dots;
    json!({
        "supported": true,
        "adjustable": adjustable,
        "min": min_margin,
        "max": max_margin,
        "continuous_min": cont_min,
        "continuous_max": cont_max,
        "cross_min_mm": default_profile.cross_min_margin_mm,
        "step": null,
        "unit": "mm",
        "note": "设备边距将自动调整"
    })
}

#[derive(Clone, Copy)]
struct HandlingFlags {
    scissors: bool,
    flag: bool,
    self_lam: bool,
    pvc: bool,
}

fn handling_flags(series: &Series, default_settings: &PrintSettings) -> HandlingFlags {
    let handled = default_settings
        .expected_media_type
        .and_then(|kind| brother::options::handling(series, kind));
    HandlingFlags {
        scissors: matches!(
            handled,
            Some(brother::options::Handling::Scissors | brother::options::Handling::Tube)
        ),
        flag: handled == Some(brother::options::Handling::Flag),
        self_lam: handled == Some(brother::options::Handling::SelfLaminating),
        pvc: handled == Some(brother::options::Handling::PvcTube),
    }
}

pub fn capabilities(printer: &Printer) -> Result<Value> {
    let series = brother_series(printer)?;
    let mut default_settings = defaults(printer)?;
    let flags = handling_flags(series, &default_settings);
    let modes = modes(series, flags);
    let brother_no_auto_cut = !series.auto_cut;
    let mut profiles = Vec::new();
    for mode in &modes {
        // A medium with its own print area or cut rule is measured with its own settings.
        let base =
            if flags.scissors || flags.flag || flags.self_lam || flags.pvc || brother_no_auto_cut {
                PrintSettings {
                    margin_mm: None,
                    ..default_settings.clone()
                }
            } else {
                PrintSettings {
                    density: None,
                    ..Default::default()
                }
            };
        profiles.push(profile(
            printer,
            &PrintSettings {
                mode: *mode,
                ..base
            },
        )?);
    }
    let support = effective_option_support(printer, &default_settings)?;
    let full_cut = series.auto_cut && !flags.scissors && !flags.pvc;
    let half_cut = support.supports(PrintOptionField::HalfCut);
    let default_profile = profiles
        .iter()
        .find(|p| p.id == default_settings.mode)
        .context("默认模式缺失")?;
    default_settings.mode = default_profile.id;
    let half_cut_reason = if !series.half_cut {
        "该机型不支持半切"
    } else if flags.flag {
        "FLe 模切旗帜不支持半切"
    } else {
        "当前耗材不支持半切"
    };
    let cut_every_supported = support.supports(PrintOptionField::CutEveryN);
    let cut_modes = if flags.flag {
        json!(["each_label"])
    } else if full_cut && cut_every_supported {
        json!(["each_label", "after_job", "every_n", "none"])
    } else if full_cut {
        json!(["each_label", "after_job", "none"])
    } else {
        json!(["none"])
    };
    let cut_every_reason = if flags.flag {
        "FLe 模切旗帜仅支持全切"
    } else if flags.pvc {
        "PVC 套管不支持自动全切"
    } else if !series.auto_cut {
        "该机型不支持自动切割"
    } else if series.cut_every_max <= 1 {
        "该机型不支持间隔切割"
    } else {
        "当前耗材不支持全切"
    };
    let chain_field = if !support.supports(PrintOptionField::ChainPrint) {
        let reason = if flags.flag {
            "FLe 模切旗帜不支持链式打印"
        } else if flags.pvc {
            "PVC 套管不支持链式打印"
        } else {
            "当前耗材禁用切刀，不支持链式打印"
        };
        json!({"supported": false, "reason": reason})
    } else {
        json!({"supported": true})
    };
    let special_no_cut_field = if !support.supports(PrintOptionField::SpecialTapeNoCut) {
        let reason = if flags.flag {
            "FLe 模切旗帜不支持特殊色带（不剪切）"
        } else {
            "PVC 套管不支持特殊色带（不剪切）"
        };
        json!({"supported": false, "reason": reason})
    } else {
        json!({"supported": true})
    };
    let mirror_field = if !support.supports(PrintOptionField::Mirror) {
        let reason = if flags.flag {
            "FLe 模切旗帜不支持镜像打印"
        } else {
            "PVC 套管不支持镜像打印"
        };
        json!({"supported": false, "reason": reason})
    } else {
        json!({"supported": true})
    };
    let mut warnings = Vec::<String>::new();
    if crate::print_profiles::registered_width_mismatch(printer).is_some() {
        warnings.push(crate::print_profiles::REGISTERED_WIDTH_MISMATCH_WARNING.to_owned());
    }
    Ok(
        json!({"adapter":printer.config.adapter,"model":printer.config.model,"native":true,
        "color_capability":crate::imaging::color_capability_for(&printer.config.adapter, &printer.config.model),
        "default_settings":default_settings,"modes":profiles,"loaded_media":label_types::media(printer),
        "device_maintenance":json!({"title":"长度和切边调整","instructions":"切边偏移请在官方工具调整","current_values":null,"source":"https://download.brother.com/welcome/docp100201/cv_ptp950nw_useng_usr_04.pdf#page=59"}),
        "recommendations":{"settings":{},"requires_ack_if_overridden":false},
        "material_constraints":Value::Null,"warnings":warnings,
        "fields":{
            "mode":{"supported":true,"values":modes},"density":{"supported":support.supports(PrintOptionField::Density),"min":-5,"max":5,"step":1,"reason":"该机型不支持独立浓度设置"},
            "cut_mode":{"supported":true,"values":cut_modes},"cut_every_n":{"supported":cut_every_supported,"min":1,"max":u32::from(series.cut_every_max),"step":1,"reason":cut_every_reason},
            "half_cut":{"supported":half_cut,"reason":half_cut_reason},
            "half_cut_continuous":{"supported":support.supports(PrintOptionField::ContinuousHalfCut),"reason":"该机型不支持连续半切"},
            "half_cut_error_detection":{"supported":support.supports(PrintOptionField::HalfCutErrorDetection),"reason":"该机型不支持半切异常检测"},
            "drop_stop":{"supported":support.supports(PrintOptionField::DropStop),"reason":"该机型不支持智能感应裁切"},
            "chain_print":chain_field,"special_tape_no_cut":special_no_cut_field,
            "margin_mm":margin_field(series, default_profile, !support.supports(PrintOptionField::MarginMm)),
            "mirror":mirror_field,"reverse_order":{"supported":support.supports(PrintOptionField::ReverseOrder)},"collate":{"supported":true},
            "tiling":tiling_field(printer, &default_settings),
            "expected_media_type":{"supported":support.supports(PrintOptionField::ExpectedMediaType),"values":media_choices(&printer.config.model, series)},
            "acknowledge_media_recommendations":{"supported":support.supports(PrintOptionField::AcknowledgeMediaRecommendations),"reason":"当前耗材无额外要求，无需确认"}},
        "configuration_sources":if crate::print_automation::driver_defaults_known(printer) {
            json!(["device","driver_default","last_used","current"])
        } else {
            json!(["device","last_used","current"])
        },
        "copies":{"min":1,"max":copies_max(printer),"max_output_pages":1000},
        "limits":{"max_source_pages":100,"max_png_bytes":8388608,"max_source_bytes":20971520,"max_encoded_bytes":67108864}}),
    )
}
