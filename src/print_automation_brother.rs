//! Brother-specific proposal rules for `print_automation::configure`.
use super::{BROTHER, CUTS, PLATFORM, Proposal, select_material};
use crate::{
    model::Printer,
    print_profiles,
    print_settings::{CutMode, PrintMode},
    protocol::brother,
};

fn no_brother_cuts(p: &mut Proposal, reason: &str) {
    set!(p, cut_mode, CutMode::None, reason, CUTS);
    set!(p, cut_every_n, None, "不切割无需设置间隔", CUTS);
    set!(p, special_tape_no_cut, true, reason, CUTS);
    set!(p, half_cut, false, "不切割时已关闭半切", CUTS);
    set!(
        p,
        half_cut_continuous,
        false,
        "不切割时已关闭连续半切",
        CUTS
    );
    set!(p, chain_print, false, "不切割时已关闭链式打印", CUTS);
}

fn flag_rules(p: &mut Proposal) {
    set!(
        p,
        mode,
        PrintMode::Standard,
        "FLe 模切旗帜仅支持标准模式",
        BROTHER
    );
    set!(
        p,
        cut_mode,
        CutMode::EachLabel,
        "FLe 模切旗帜仅支持全切",
        CUTS
    );
    set!(p, cut_every_n, None, "FLe 模切旗帜不支持间隔切割", CUTS);
    set!(p, half_cut, false, "FLe 模切旗帜不支持半切", CUTS);
    set!(p, chain_print, false, "FLe 模切旗帜不支持链式打印", CUTS);
    set!(
        p,
        special_tape_no_cut,
        false,
        "FLe 模切旗帜仅支持全切",
        CUTS
    );
    set!(p, mirror, false, "FLe 模切旗帜不支持镜像打印", CUTS);
    p.warn("FLe 模切旗帜仅支持标准模式和全切");
}

fn pvc_rules(p: &mut Proposal) {
    set!(
        p,
        mode,
        PrintMode::Standard,
        "PVC 套管仅支持标准模式",
        BROTHER
    );
    set!(p, cut_mode, CutMode::None, "PVC 套管不支持自动全切", CUTS);
    set!(p, cut_every_n, None, "PVC 套管不支持间隔切割", CUTS);
    set!(p, chain_print, false, "PVC 套管不支持链式打印", CUTS);
    set!(
        p,
        special_tape_no_cut,
        false,
        "PVC 套管不支持特殊色带（不剪切）",
        CUTS
    );
    set!(p, mirror, false, "PVC 套管不支持镜像打印", CUTS);
    p.warn("PVC 套管不自动全切，可选半切");
}

pub(super) fn apply(printer: &Printer, source: &str, p: &mut Proposal) {
    p.settings.custom_record = None;
    let status =
        serde_json::from_value::<brother::BrotherStatus>(printer.capabilities.clone()).ok();
    let dual_bay_pvc = status.as_ref().is_some_and(|s| {
        brother::status::tube_bay_status(s)
            .is_some_and(brother::status::TubeBayStatus::ready_for_pvc)
    }) && (p.settings.expected_media_type == Some(0x12)
        || status.as_ref().is_some_and(|s| s.media_type == 0x00));
    let actual = if dual_bay_pvc {
        Some(0x12)
    } else {
        status.as_ref().map(|s| s.media_type)
    };
    let selected = select_material(p, source, actual, BROTHER);
    use brother::options::{Handling, handling};
    let series = crate::models::brother_series(&printer.config.model);
    // How the configured model's series prints a media type; None where it does not.
    let handled = |kind: u8| series.and_then(|series| handling(series, kind));
    let scissors = |kind: Option<u8>| {
        matches!(
            kind.and_then(handled),
            Some(Handling::Scissors | Handling::Tube)
        )
    };
    let is_flag = |kind: Option<u8>| kind.and_then(handled) == Some(Handling::Flag);
    let is_pvc = |kind: Option<u8>| kind.and_then(handled) == Some(Handling::PvcTube);
    let is_self_lam = |kind: Option<u8>| kind.and_then(handled) == Some(Handling::SelfLaminating);
    let valid_web = printer.capabilities["source"] == "brother_web"
        && printer.capabilities["model_name"] == printer.config.model
        && printer.config.media_width_mm.is_some_and(|width| {
            brother::options::pvc_tube_size(width).is_none()
                && printer.capabilities["width_mm"].as_f64()
                    == Some(crate::models::width_mm("brother_raster", width))
        });
    if status.is_none() {
        let manual =
            source == "current" && valid_web && selected.is_some_and(|v| handled(v).is_some());
        p.unknown("耗材状态不完整，请先同步设备", !manual);
    }
    if let Some(kind) = selected {
        if handled(kind).is_none() {
            p.unknown("当前耗材暂不支持打印", true);
        } else if kind == 0x16
            && !brother::options::supports_self_laminating_model(&printer.config.model)
        {
            p.unknown("该机型不支持自覆膜带", true);
        } else if kind == 0x12 && !brother::options::supports_pvc_tube_model(&printer.config.model)
        {
            p.unknown("该机型不支持 PVC 套管", true);
        } else if matches!(kind, 0x11 | 0x17)
            && !brother::options::supports_tube_model(&printer.config.model, kind)
        {
            p.unknown("该机型不支持该热缩管", true);
        }
        let width = printer.config.media_width_mm;
        if (kind == 4
            && (!matches!(width, Some(12 | 18))
                || !width.is_some_and(|w| series.is_some_and(|s| s.tape(w).is_ok()))))
            || (kind == 21
                && (!matches!(width, Some(12 | 24))
                    || !width.is_some_and(|w| series.is_some_and(|s| s.tape(w).is_ok()))))
            || (kind == 0x16
                && (!matches!(width, Some(24 | 36))
                    || !width.is_some_and(|w| series.is_some_and(|s| s.tape(w).is_ok()))))
            || (kind == 0x12
                && !width.is_some_and(|w| brother::options::pvc_tube_size(w).is_some()))
            || (matches!(kind, 0x11 | 0x17)
                && !width.is_some_and(|w| series.is_some_and(|s| s.tube(kind, w).is_ok())))
            || (kind == 0x13
                && (!width.is_some_and(|w| series.is_some_and(|s| s.fle_area(w).is_ok()))
                    || status.as_ref().is_some_and(|s| {
                        s.media_type == 0x13
                            && series
                                .and_then(|ser| ser.fle)
                                .is_some_and(|fle| s.media_length_mm != fle.length_mm)
                    })))
        {
            p.unknown("当前耗材规格与配置带宽不符", true);
        }
    } else {
        p.unknown("耗材类型未知，请先同步设备", true);
    }
    if actual.is_some_and(|v| handled(v).is_none()) {
        p.unknown("当前装载耗材暂不支持打印", true);
    }
    set!(p, density, None, "Brother 不支持独立浓度设置", BROTHER);
    set!(
        p,
        half_cut_continuous,
        false,
        "Brother 不支持连续半切",
        CUTS
    );
    set!(
        p,
        half_cut_error_detection,
        false,
        "Brother 不支持半切异常检测",
        PLATFORM
    );
    set!(p, drop_stop, false, "Brother 不支持智能感应裁切", PLATFORM);
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);
    if let Some(series) = series {
        if p.settings.mode == PrintMode::HighResolution && series.high_resolution.is_none() {
            set!(
                p,
                mode,
                PrintMode::Standard,
                "该机型不支持高分辨率，已改标准",
                BROTHER
            );
        }
        if p.settings.mode == PrintMode::Fast && series.high_speed.is_none() {
            set!(
                p,
                mode,
                PrintMode::Standard,
                "该机型不支持高速，已改标准",
                BROTHER
            );
        }
        if p.settings.mode == PrintMode::HighQuality && !series.high_quality {
            set!(
                p,
                mode,
                PrintMode::Standard,
                "该机型不支持高品质，已改标准",
                BROTHER
            );
        }
        if !series.half_cut {
            set!(p, half_cut, false, "该机型不支持半切", BROTHER);
        }
        if !series.auto_cut {
            set!(p, cut_mode, CutMode::None, "该机型不支持自动切割", BROTHER);
            set!(p, cut_every_n, None, "该机型不支持间隔切割", BROTHER);
        } else if series.cut_every_max <= 1 && p.settings.cut_mode == CutMode::EveryN {
            set!(
                p,
                cut_mode,
                CutMode::EachLabel,
                "该机型不支持间隔切割，已改全切",
                BROTHER
            );
            set!(p, cut_every_n, None, "该机型不支持间隔切割", BROTHER);
        }
    }
    if is_self_lam(selected) || is_self_lam(actual) {
        set!(
            p,
            mode,
            PrintMode::Standard,
            "自覆膜带仅支持标准模式",
            BROTHER
        );
    }
    if is_flag(selected) || is_flag(actual) {
        flag_rules(p);
    } else if is_pvc(selected) || is_pvc(actual) {
        pvc_rules(p);
    } else if scissors(selected) || scissors(actual) {
        if selected == Some(0x17) || actual == Some(0x17) {
            no_brother_cuts(p, "该耗材禁用切刀，请用剪刀裁切");
            set!(
                p,
                mode,
                PrintMode::Standard,
                "当前耗材仅支持标准模式",
                BROTHER
            );
            p.warn("热缩管 3:1 不自动切割，请用剪刀裁切");
        } else if selected == Some(0x11) || actual == Some(0x11) {
            no_brother_cuts(p, "该耗材禁用切刀，请用剪刀裁切");
            set!(
                p,
                mode,
                PrintMode::Standard,
                "当前耗材仅支持标准模式",
                BROTHER
            );
            p.warn("热缩管 2:1 不自动切割，请用剪刀裁切");
        } else {
            no_brother_cuts(p, "该耗材禁用切刀，请用剪刀裁切");
            set!(
                p,
                mode,
                PrintMode::Standard,
                "当前耗材仅支持标准模式",
                BROTHER
            );
            p.warn("布带 / 缎带不自动切割，请用剪刀裁切");
        }
    } else if p.settings.special_tape_no_cut {
        no_brother_cuts(p, "已选择不切割，关闭其他切割选项");
    } else {
        if p.settings.chain_print && p.settings.cut_mode == CutMode::AfterJob {
            set!(
                p,
                cut_mode,
                CutMode::None,
                "链式打印冲突，已改为不切割",
                CUTS
            );
        }
        if p.settings.cut_mode == CutMode::None && !p.settings.chain_print {
            no_brother_cuts(p, "不切割时已关闭切刀");
        }
        if matches!(selected, Some(3)) || actual == Some(3) {
            set!(p, half_cut, false, "非覆膜带不支持半切，已关闭半切", CUTS);
        } else if matches!(selected, Some(0x14)) || actual == Some(0x14) {
            set!(p, half_cut, false, "柔性标识带不支持半切，已关闭", CUTS);
        }
    }
    if let Some(status) = &status {
        let advanced_ok = if let Some(series) = series {
            brother::options::allows_advanced_modes_for(series, status)
                && selected == Some(if series.hg_tape { 0x09 } else { 0x01 })
        } else {
            brother::options::allows_advanced_modes(status) && selected == Some(0x01)
        };
        if matches!(
            p.settings.mode,
            PrintMode::HighResolution | PrintMode::Fast | PrintMode::HighQuality
        ) && !advanced_ok
        {
            set!(
                p,
                mode,
                PrintMode::Standard,
                "当前耗材仅支持标准模式",
                BROTHER
            );
        }
        if series.is_some_and(|s| s.reports_power)
            && matches!(p.settings.mode, PrintMode::HighResolution | PrintMode::Fast)
            && status.battery_level != 4
        {
            set!(
                p,
                mode,
                PrintMode::Standard,
                "未接通交流电源，已改为标准模式",
                BROTHER
            );
        }
        let state = brother::status::evaluate(status);
        if state.blocking {
            p.warn(format!("设备未就绪：{}", state.label));
        }
    } else if p.settings.mode != PrintMode::Standard {
        p.unknown("耗材状态不完整，请先同步设备", true);
    }
    if let (Some(status), Ok(options), Some(width)) = (
        &status,
        print_profiles::brother_options(&p.settings, printer),
        printer.config.media_width_mm,
    ) && let Err(error) = options.validate_for_status(status, width)
    {
        p.unknown(format!("当前设置不符合耗材限制：{error}"), true);
    }
}
