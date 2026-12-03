//! Brother next-generation QL2 (`ql2-bson`) proposal rules for `print_automation::configure`.
use super::{BROTHER, CUTS, PLATFORM, Proposal};
use crate::{
    model::Printer,
    print_profiles,
    print_settings::{CutMode, PrintMode},
    protocol::brother_ql2,
};

pub(super) fn apply_ql2(printer: &Printer, source: &str, p: &mut Proposal) {
    let Some(ql2) = crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_ql2)
    else {
        p.unknown("该机型不在支持列表中", true);
        return;
    };
    set!(p, half_cut, false, "该机型不支持半切", CUTS);
    set!(p, half_cut_continuous, false, "该机型不支持连续半切", CUTS);
    set!(
        p,
        half_cut_error_detection,
        false,
        "该机型不支持半切异常检测",
        PLATFORM
    );
    set!(p, drop_stop, false, "该机型不支持智能感应裁切", PLATFORM);
    set!(p, chain_print, false, "该机型不支持链式打印", CUTS);
    set!(
        p,
        special_tape_no_cut,
        false,
        "该机型不支持特殊色带（不剪切）",
        CUTS
    );
    set!(p, expected_media_type, None, "按标签规格识别耗材", BROTHER);
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);
    let can_bicolor = print_profiles::ql2_color_capability(printer)
        == crate::imaging::ColorCapability::BiColorBlackRed;
    if !can_bicolor {
        p.settings.two_color = None;
        p.settings.bicolor_dither = None;
    } else if p.settings.two_color == Some(true) && p.settings.mode != PrintMode::Standard {
        set!(p, mode, PrintMode::Standard, "黑红仅支持标准模式", BROTHER);
    }

    if let Some(level) = p.settings.density {
        let (min_d, max_d) = ql2.options.density_range;
        if !(min_d..=max_d).contains(&level) {
            set!(p, density, None, "打印浓度超出范围，已改默认", BROTHER);
        }
    }

    if matches!(
        p.settings.mode,
        PrintMode::Default
            | PrintMode::Fast
            | PrintMode::Medium
            | PrintMode::Slow
            | PrintMode::Vivid
    ) {
        set!(p, mode, PrintMode::Standard, "已改为标准模式", BROTHER);
    }
    if p.settings.mode == PrintMode::HighResolution && ql2.high_res_feed.is_none() {
        set!(
            p,
            mode,
            PrintMode::Standard,
            "该机型不支持高分辨率，已改标准",
            BROTHER
        );
    }

    let status =
        serde_json::from_value::<brother_ql2::Ql2Status>(printer.capabilities.clone()).ok();
    let chip = printer
        .capabilities
        .get("media_chip")
        .and_then(|v| serde_json::from_value::<brother_ql2::Ql2LoadedChipMedia>(v.clone()).ok());
    let loaded_code = status
        .as_ref()
        .and_then(|s| brother_ql2::decode_loaded_media(s).matched_code);
    let loaded_dynamic_chip = loaded_code.is_none()
        && status
            .as_ref()
            .zip(chip.as_ref())
            .is_some_and(|(s, c)| brother_ql2::chip_media_for_status(s, ql2, c).is_ok());
    if let Some(code) = loaded_code {
        if source == "current"
            && p.settings
                .media_code
                .as_deref()
                .is_some_and(|chosen| !chosen.eq_ignore_ascii_case(&code))
        {
            p.unknown("所选标签规格与当前装载不符", true);
        } else {
            set!(p, media_code, Some(code), "已匹配当前装载的标签卷", BROTHER);
        }
    } else if loaded_dynamic_chip {
        if source == "current" && p.settings.media_code.is_some() {
            p.unknown("所选标签规格与当前装载不符", true);
        } else {
            set!(p, media_code, None, "已匹配当前装载的芯片耗材", BROTHER);
        }
    } else if status.is_none() {
        p.warn("尚未同步设备耗材，打印前将核对装载卷");
    }
    if p.settings.two_color != Some(true)
        && (can_bicolor
            || printer.capabilities["loaded_media"]["two_color_detected"] == true
            || status
                .as_ref()
                .is_some_and(brother_ql2::Ql2Status::is_two_color_roll))
    {
        p.warn("当前装载黑红卷，将按黑白打印");
    }
    if p.settings.media_code.is_none()
        && let Ok(media) = print_profiles::ql2_resolve_media(printer, &p.settings)
        && !media.is_dynamic_chip()
    {
        set!(
            p,
            media_code,
            Some(media.code.to_owned()),
            "已选择默认标签规格",
            BROTHER
        );
    }

    if !ql2.cutter.auto_cut {
        set!(p, cut_mode, CutMode::None, "该机型不支持自动切刀", CUTS);
        set!(p, cut_at_end, None, "该机型不支持自动切刀", CUTS);
    } else {
        match p.settings.cut_mode {
            CutMode::EachLabel | CutMode::EveryN => {
                if p.settings.cut_at_end.is_none() {
                    set!(p, cut_at_end, Some(true), "默认结束后裁切", CUTS);
                }
            }
            CutMode::AfterJob => {
                set!(p, cut_at_end, Some(true), "已同步开启结束后切断", CUTS);
            }
            CutMode::None => {
                set!(p, cut_at_end, Some(false), "不切割时关闭结束后切断", CUTS);
            }
        }
    }

    if let Ok(media) = print_profiles::ql2_resolve_media(printer, &p.settings) {
        if media.is_die_cut() {
            if p.settings.margin_mm != Some(0.0) {
                set!(p, margin_mm, Some(0.0), "模切标签边距固定为 0", BROTHER);
            }
        } else if let Some(mm) = p.settings.margin_mm {
            let feed = if p.settings.mode == PrintMode::HighResolution {
                ql2.high_res_feed.unwrap_or(ql2.standard_feed)
            } else {
                ql2.standard_feed
            };
            let scale = if p.settings.mode == PrintMode::HighResolution {
                2
            } else {
                1
            };
            let min_dots = feed
                .margin_dots
                .0
                .max(media.length_offset_dots.saturating_mul(scale));
            let min_mm = f64::from(min_dots) * 25.4 / f64::from(feed.feed_dpi);
            if mm < min_mm {
                set!(
                    p,
                    margin_mm,
                    Some(min_mm),
                    "边距低于设备下限，已调至最小值",
                    BROTHER
                );
            }
        }
    }

    if let Some(ref s) = status {
        let state = brother_ql2::evaluate_with_chip(s, chip.as_ref());
        if state.blocking {
            p.warn(format!("设备未就绪：{}", state.label));
        }
    }
}
