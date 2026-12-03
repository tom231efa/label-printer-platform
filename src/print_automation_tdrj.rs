//! Brother TD / RJ proposal rules for `print_automation::configure`.
use super::{BROTHER, CUTS, PLATFORM, Proposal};
use crate::{
    model::Printer,
    models::brother_tdrj_catalog,
    print_settings::{CutMode, PrintMode},
    protocol::brother_tdrj::{self, MediaSensorMode, TdRjStatus},
};

fn default_paper_id(printer: &Printer, model: &brother_tdrj::TdRjModel) -> u16 {
    if let Some(id) = printer.capabilities["loaded_media"]["matched_paper_id"]
        .as_u64()
        .and_then(|v| u16::try_from(v).ok())
        && brother_tdrj::find_paper(model, id).is_some()
    {
        return id;
    }
    let papers = brother_tdrj::papers_for_model(model);
    papers
        .iter()
        .filter(|p| p.sensor_mode == MediaSensorMode::Continuous)
        .max_by_key(|p| p.width_01mm)
        .unwrap_or(&papers[0])
        .paper_id
}

pub(super) fn apply_tdrj(printer: &Printer, _source: &str, p: &mut Proposal) {
    let Some(model) = crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(crate::models::Model::brother_tdrj)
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
    set!(p, expected_media_type, None, "请通过纸张规格选择", BROTHER);
    crate::print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);
    if !model.capabilities.supports_mirror_software {
        set!(p, mirror, false, "该机型不支持镜像打印", BROTHER);
    }

    if p.settings.mode == PrintMode::HighQuality && !model.capabilities.supports_quality_priority {
        set!(
            p,
            mode,
            PrintMode::Standard,
            "该机型不支持高品质，已改标准",
            BROTHER
        );
    } else if !matches!(
        p.settings.mode,
        PrintMode::Standard | PrintMode::HighQuality
    ) {
        set!(p, mode, PrintMode::Standard, "已改为标准模式", BROTHER);
    }

    let synthesis = brother_tdrj_catalog::supports_media_synthesis(model);
    let fallback_code = default_paper_id(printer, model).to_string();
    if !synthesis {
        set!(
            p,
            media_code,
            Some("raw".into()),
            "请先导入纸张文件",
            BROTHER
        );
        p.settings.label_width_mm = None;
        p.settings.label_length_mm = None;
        p.settings.media_sense = None;
        p.settings.gap_mm = None;
        p.settings.gap_offset_mm = None;
        if p.settings.media_block_base64.is_none() {
            p.unknown("请先导入纸张文件", true);
        }
    } else {
        let code = p.settings.media_code.as_deref();
        match code {
            Some("raw") if p.settings.media_block_base64.is_some() => {
                p.settings.label_width_mm = None;
                p.settings.label_length_mm = None;
                p.settings.media_sense = None;
                p.settings.gap_mm = None;
                p.settings.gap_offset_mm = None;
            }
            Some("custom") => {
                p.settings.media_block_base64 = None;
                let valid_sense = match p.settings.media_sense.as_deref() {
                    Some("continuous") => model.capabilities.supports_continuous,
                    Some("gap") => model.capabilities.supports_die_cut,
                    Some("black_mark") => model.capabilities.supports_black_mark,
                    _ => false,
                };
                if !valid_sense {
                    set!(
                        p,
                        media_sense,
                        Some("continuous".into()),
                        "采用机型支持的纸张感测",
                        BROTHER
                    );
                }
                let max_w = model.max_width_mm();
                if p.settings
                    .label_width_mm
                    .is_none_or(|w| !w.is_finite() || w < 12.0 || w > max_w)
                {
                    let def_w = brother_tdrj::find_paper(model, default_paper_id(printer, model))
                        .map_or(max_w.floor(), |paper| f64::from(paper.width_01mm) / 10.0);
                    set!(p, label_width_mm, Some(def_w), "采用默认纸张宽度", BROTHER);
                }
                match p.settings.media_sense.as_deref() {
                    Some("gap") => {
                        if p.settings
                            .label_length_mm
                            .is_none_or(|l| !l.is_finite() || l < 12.0 || l > 255.0)
                        {
                            set!(p, label_length_mm, Some(40.0), "采用默认标签长度", BROTHER);
                        }
                        if p.settings.gap_mm.is_none() {
                            set!(p, gap_mm, Some(3.0), "采用默认间隙高度", BROTHER);
                        }
                        set!(p, gap_offset_mm, None, "模切标签无需黑标偏移", BROTHER);
                    }
                    Some("black_mark") => {
                        if p.settings
                            .label_length_mm
                            .is_none_or(|l| !l.is_finite() || l < 12.0 || l > 255.0)
                        {
                            set!(p, label_length_mm, Some(40.0), "采用默认标签长度", BROTHER);
                        }
                        if p.settings.gap_mm.is_none() {
                            set!(p, gap_mm, Some(3.0), "采用默认黑标高度", BROTHER);
                        }
                        if p.settings.gap_offset_mm.is_none() {
                            set!(p, gap_offset_mm, Some(0.0), "采用默认黑标偏移", BROTHER);
                        }
                    }
                    _ => {
                        set!(p, label_length_mm, None, "连续纸无需标签长度", BROTHER);
                        set!(p, gap_mm, None, "连续纸无需间隙高度", BROTHER);
                        set!(p, gap_offset_mm, None, "连续纸无需偏移", BROTHER);
                    }
                }
            }
            Some(raw_id)
                if raw_id
                    .parse::<u16>()
                    .ok()
                    .and_then(|id| brother_tdrj::find_paper(model, id))
                    .is_some() =>
            {
                p.settings.media_block_base64 = None;
                p.settings.label_width_mm = None;
                p.settings.label_length_mm = None;
                p.settings.media_sense = None;
                p.settings.gap_mm = None;
                p.settings.gap_offset_mm = None;
            }
            _ => {
                p.settings.media_block_base64 = None;
                p.settings.label_width_mm = None;
                p.settings.label_length_mm = None;
                p.settings.media_sense = None;
                p.settings.gap_mm = None;
                p.settings.gap_offset_mm = None;
                set!(
                    p,
                    media_code,
                    Some(fallback_code),
                    "已选择机型默认标准纸张",
                    BROTHER
                );
            }
        }
    }

    if !model.capabilities.supports_auto_cut {
        set!(p, cut_mode, CutMode::None, "该机型不支持自动切刀", CUTS);
        set!(p, cut_every_n, None, "已清除切割间隔", CUTS);
        set!(p, cut_at_end, None, "该机型不支持切刀", CUTS);
    } else {
        if p.settings.cut_mode == CutMode::AfterJob {
            set!(p, cut_mode, CutMode::EachLabel, "已改为全切", CUTS);
        }
        if p.settings.cut_mode == CutMode::EveryN && !model.capabilities.supports_cut_every_n {
            set!(
                p,
                cut_mode,
                CutMode::EachLabel,
                "该机型不支持间隔切刀，已改全切",
                CUTS
            );
        }
        if matches!(p.settings.cut_mode, CutMode::EachLabel | CutMode::EveryN) {
            if model.capabilities.supports_cut_at_end {
                if p.settings.cut_at_end.is_none() {
                    set!(p, cut_at_end, Some(true), "默认结束后裁切", CUTS);
                }
            } else {
                set!(p, cut_at_end, None, "该机型不支持结束后切断", CUTS);
            }
        } else {
            set!(p, cut_at_end, None, "不切割无需结束后切断", CUTS);
        }
    }

    if !model.capabilities.supports_peeler {
        set!(p, peeler, None, "该机型不支持剥离器", BROTHER);
    } else if p.settings.peeler == Some(true) && p.settings.cut_mode != CutMode::None {
        set!(p, peeler, Some(false), "自动切刀与剥离器不可同开", BROTHER);
    } else if p.settings.peeler.is_none() {
        set!(p, peeler, Some(false), "默认关闭剥离器", BROTHER);
    }

    if !model.capabilities.supports_rotate_180 {
        set!(p, rotate_180, None, "该机型不支持硬件旋转 180°", BROTHER);
    } else if p.settings.rotate_180.is_none() {
        set!(p, rotate_180, Some(false), "默认正向输出", BROTHER);
    }

    if !model.capabilities.supports_wait_time {
        set!(p, wait_sec, None, "该机型不支持张间等待", BROTHER);
    } else if p.settings.wait_sec.is_none() {
        set!(p, wait_sec, Some(0.0), "默认无张间等待", BROTHER);
    }

    // Clamp or zero `margin_mm` according to continuous vs fixed-length paper.
    let is_continuous = match p.settings.media_code.as_deref() {
        Some("custom") => p.settings.media_sense.as_deref() == Some("continuous"),
        Some("raw") => true,
        Some(raw_id) => raw_id
            .parse::<u16>()
            .ok()
            .and_then(|id| brother_tdrj::find_paper(model, id))
            .is_none_or(|paper| paper.sensor_mode == MediaSensorMode::Continuous),
        None => true,
    };
    if !is_continuous {
        if p.settings.margin_mm != Some(0.0) {
            set!(p, margin_mm, Some(0.0), "模切与黑标纸边距固定为 0", BROTHER);
        }
    } else if let Some(mm) = p.settings.margin_mm {
        let min_mm = f64::from(model.limits.min_continuous_margin_dots) * 25.4
            / f64::from(model.resolution_dpi);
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

    if let Ok(status) = serde_json::from_value::<TdRjStatus>(printer.capabilities.clone()) {
        let state = brother_tdrj::evaluate(&status);
        if state.blocking {
            p.warn(format!("设备未就绪：{}", state.label));
        }
    }
}
