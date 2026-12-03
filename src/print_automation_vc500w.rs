//! Brother VC-500W (`vc-zink`) proposal rules for `print_automation::configure`.
use super::{BROTHER, CUTS, PLATFORM, Proposal};
use crate::{
    model::Printer,
    print_profiles,
    print_settings::{CutMode, PrintMode},
    protocol::brother_vc500w,
};

pub(super) fn apply_vc500w(printer: &Printer, _source: &str, p: &mut Proposal) {
    set!(p, density, None, "VC-500W 不支持独立浓度设置", BROTHER);
    set!(
        p,
        half_cut_continuous,
        false,
        "VC-500W 不支持连续半切",
        CUTS
    );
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
    set!(p, margin_mm, None, "边距由画布自动处理", BROTHER);
    set!(p, mirror, false, "该机型不支持镜像打印", BROTHER);
    set!(p, reverse_order, false, "该机型不支持逆序打印", BROTHER);
    set!(p, collate, true, "固定按整套顺序输出", BROTHER);
    set!(p, expected_media_type, None, "按装载卷自动识别", BROTHER);
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);

    if !matches!(p.settings.mode, PrintMode::Vivid | PrintMode::Standard) {
        set!(p, mode, PrintMode::Vivid, "已改为默认鲜艳模式", BROTHER);
    }
    if p.settings.cut_mode != CutMode::EachLabel {
        set!(
            p,
            cut_mode,
            CutMode::EachLabel,
            "VC-500W 仅支持全切或半切",
            CUTS
        );
    }
    if p.settings.brightness.is_none() {
        set!(p, brightness, Some(0), "使用默认亮度 0", BROTHER);
    }
    if p.settings.color_balance.is_none() {
        set!(
            p,
            color_balance,
            Some([0, 0, 0]),
            "使用默认色彩平衡",
            BROTHER
        );
    }

    match (
        print_profiles::vc500w_live_config(printer),
        print_profiles::vc500w_live_status(printer),
    ) {
        (Some(cfg), Some(status)) => {
            let state = brother_vc500w::evaluate(&status, Some(&cfg));
            if state.blocking {
                p.warn(format!("设备未就绪：{}", state.label));
            }
            if status.is_low_media() {
                p.warn("标签卷余量不足，请及时备卷");
            }
        }
        _ => p.warn("尚未同步设备耗材，打印前将核对装载卷"),
    }
}
