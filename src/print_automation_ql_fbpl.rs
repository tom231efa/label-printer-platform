//! Brother QL and Brother FBPL proposal rules for `print_automation::configure`.
use super::{BROTHER, CUTS, PLATFORM, Proposal};
use crate::{
    model::Printer,
    print_profiles,
    print_settings::{CutMode, PrintMode},
    protocol::{brother_fbpl, brother_ql},
};

pub(super) fn apply_ql(printer: &Printer, source: &str, p: &mut Proposal) {
    let Some(ql) = crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_ql)
    else {
        p.unknown("该机型不在支持列表中", true);
        return;
    };
    set!(p, density, None, "该机型不支持独立浓度设置", BROTHER);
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
    set!(p, expected_media_type, None, "按标签规格识别", BROTHER);
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);
    let can_bicolor = print_profiles::ql_color_capability(printer)
        == crate::imaging::ColorCapability::BiColorBlackRed;
    if !can_bicolor {
        p.settings.two_color = None;
        p.settings.bicolor_dither = None;
    } else if p.settings.two_color == Some(true) && p.settings.mode != PrintMode::Standard {
        set!(p, mode, PrintMode::Standard, "黑红仅支持标准模式", BROTHER);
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
    if p.settings.mode == PrintMode::HighResolution && ql.high_res_feed.is_none() {
        set!(
            p,
            mode,
            PrintMode::Standard,
            "该机型不支持高分辨率，已改标准",
            BROTHER
        );
    }

    let status = serde_json::from_value::<brother_ql::QlStatus>(printer.capabilities.clone()).ok();
    let loaded_code = status
        .as_ref()
        .and_then(|s| brother_ql::decode_loaded_media(s).matched_code);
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
    } else if status.is_none() {
        p.warn("尚未同步设备耗材，打印前将核对装载卷");
    } else if let Some(ref s) = status {
        let state = brother_ql::evaluate(s);
        if state.blocking {
            p.warn(format!("设备未就绪：{}", state.label));
        }
    }
    if p.settings.two_color != Some(true)
        && (status
            .as_ref()
            .is_some_and(brother_ql::QlStatus::is_two_color_roll)
            || print_profiles::ql_roll_media_kind(printer) == "dk_2251_bicolor")
    {
        p.warn("当前装载黑红卷，将按黑白打印");
    }
    if p.settings.media_code.is_none()
        && let Ok(media) = print_profiles::ql_resolve_media(printer, &p.settings)
    {
        set!(
            p,
            media_code,
            Some(media.code.to_owned()),
            "已选择默认标签规格",
            BROTHER
        );
    }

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

    if let Ok(media) = print_profiles::ql_resolve_media(printer, &p.settings) {
        if media.is_die_cut() {
            if p.settings.margin_mm != Some(0.0) {
                set!(p, margin_mm, Some(0.0), "模切标签边距固定为 0", BROTHER);
            }
        } else if let Some(mm) = p.settings.margin_mm {
            let feed = if p.settings.mode == PrintMode::HighResolution {
                ql.high_res_feed.unwrap_or(ql.standard_feed)
            } else {
                ql.standard_feed
            };
            let min_mm = f64::from(feed.margin_dots.0) * 25.4 / f64::from(feed.feed_dpi);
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
        let state = brother_ql::evaluate(s);
        if state.blocking {
            p.warn(format!("设备未就绪：{}", state.label));
        }
    }
}

pub(super) fn apply_fbpl(printer: &Printer, _source: &str, p: &mut Proposal) {
    let Some(spec) = crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_fbpl)
    else {
        p.unknown("该机型不在支持列表中", true);
        return;
    };
    set!(p, mode, PrintMode::Standard, "请通过打印速度选择", BROTHER);
    set!(p, half_cut, false, "请通过出纸处理选择半切", CUTS);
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
    set!(p, expected_media_type, None, "请通过检测方式选择", BROTHER);
    set!(p, margin_mm, None, "边距请在布局中设置", BROTHER);
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);

    let Ok(def) = print_profiles::defaults(printer) else {
        p.unknown("无法读取默认配置", true);
        return;
    };
    if p.settings.density.is_none() {
        set!(p, density, def.density, "采用默认浓度", BROTHER);
    }
    if p.settings.label_width_mm.is_none() {
        set!(
            p,
            label_width_mm,
            def.label_width_mm,
            "采用默认标签宽",
            BROTHER
        );
    }
    if p.settings.label_length_mm.is_none() {
        set!(
            p,
            label_length_mm,
            def.label_length_mm,
            "采用默认标签长",
            BROTHER
        );
    }
    if p.settings.speed_ips.is_none()
        || !p
            .settings
            .speed_ips
            .as_deref()
            .and_then(print_profiles::fbpl_parse_speed)
            .is_some_and(|s| spec.supports_speed(s))
    {
        set!(
            p,
            speed_ips,
            def.speed_ips,
            "采用机型支持的速度档位",
            BROTHER
        );
    }
    if p.settings.media_sense.is_none()
        || (p.settings.media_sense.as_deref() == Some("gap") && !spec.hardware.standard_gap_sensor)
    {
        set!(
            p,
            media_sense,
            def.media_sense,
            "采用机型支持的纸张感测",
            BROTHER
        );
    }
    if matches!(
        p.settings.media_sense.as_deref(),
        Some("gap" | "black_mark")
    ) {
        if p.settings.gap_mm.is_none() {
            set!(p, gap_mm, Some(3.0), "采用默认间距高度", BROTHER);
        }
        if p.settings.gap_offset_mm.is_none() {
            set!(p, gap_offset_mm, Some(0.0), "采用默认偏移", BROTHER);
        }
    } else {
        set!(p, gap_mm, None, "连续纸无需间距高度", BROTHER);
        set!(p, gap_offset_mm, None, "连续纸无需偏移", BROTHER);
    }
    if p.settings.rotate_180.is_none() {
        set!(p, rotate_180, Some(false), "默认正向输出", BROTHER);
    }
    if !spec.hardware.thermal_transfer
        && p.settings.thermal_mode.as_deref() == Some("thermal_transfer")
    {
        set!(
            p,
            thermal_mode,
            Some("direct_thermal".into()),
            "该机型仅支持热敏打印",
            BROTHER
        );
    } else if p.settings.thermal_mode.is_none() {
        set!(
            p,
            thermal_mode,
            Some("direct_thermal".into()),
            "默认热敏打印",
            BROTHER
        );
    }
    if !spec.hardware.rfid {
        set!(p, rfid_media, None, "该机型不支持 RFID", BROTHER);
    } else if p.settings.rfid_media.is_none() {
        set!(p, rfid_media, Some(false), "默认普通标签", BROTHER);
    }
    let rfid_on = p.settings.rfid_media == Some(true);
    let post = p.settings.post_print.as_deref().unwrap_or("tear_on");
    let invalid_post = match post {
        "peel" => !spec.hardware.optional_peeler || rfid_on,
        "full_cutter" => !spec.hardware.optional_cutter || rfid_on,
        "partial_cutter" => !spec.hardware.optional_partial_cutter || rfid_on,
        "tear_on" | "tear_off" => false,
        _ => true,
    };
    if invalid_post || p.settings.post_print.is_none() {
        set!(
            p,
            post_print,
            Some("tear_on".into()),
            if rfid_on {
                "RFID 标签禁用切刀与剥离，已改为撕纸"
            } else {
                "该机型不支持所选出纸方式，已改为撕纸"
            },
            BROTHER
        );
    }
    if matches!(
        p.settings.post_print.as_deref(),
        Some("full_cutter" | "partial_cutter")
    ) {
        if p.settings.cut_mode == CutMode::None {
            set!(
                p,
                cut_mode,
                CutMode::EachLabel,
                "切刀模式默认每张裁切",
                CUTS
            );
        }
        if p.settings.post_print.as_deref() != Some("full_cutter")
            || !spec.hardware.backfeed_control
        {
            set!(
                p,
                backfeed_after_cut,
                None,
                "当前模式不支持切后回退",
                BROTHER
            );
        }
    } else {
        set!(p, cut_mode, CutMode::None, "非切刀模式已关闭切割", CUTS);
        set!(p, cut_every_n, None, "非切刀模式已清除间隔", CUTS);
        set!(
            p,
            backfeed_after_cut,
            None,
            "非切刀模式已清除回退设置",
            BROTHER
        );
    }
    if !spec.commands.set_printquality {
        set!(p, fbpl_quality, None, "仅便携 RJ 机型支持品质档位", BROTHER);
    } else if p.settings.fbpl_quality.is_none() {
        set!(
            p,
            fbpl_quality,
            Some("standard".into()),
            "采用默认打印品质",
            BROTHER
        );
    }

    if let Ok(probe) =
        serde_json::from_value::<brother_fbpl::FbplProbeStatus>(printer.capabilities.clone())
        && probe.device_state.blocking
    {
        p.warn(format!("设备未就绪：{}", probe.device_state.label));
    }
}
