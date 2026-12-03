//! Pure proposal generation: no network, persistence, printer or canvas mutations.
use crate::{
    model::Printer,
    print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::epson,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const BROTHER: &str = "机型规则";
pub(super) const CUTS: &str = "切割规则";
const DRIVER: &str = "默认设置";
const EPSON: &str = "耗材规则";
const EPSON_DRIVER: &str = "切割规则";
pub(super) const PLATFORM: &str = "打印规则";
const EPSON_MODEL: &str = "机型规则";

pub(super) struct Proposal {
    pub(super) settings: PrintSettings,
    pub(super) reasons: BTreeMap<&'static str, (String, String)>,
    pub(super) warnings: Vec<String>,
    pub(super) unresolved: Vec<String>,
    pub(super) blocked: bool,
}
impl Proposal {
    pub(super) fn warn(&mut self, message: impl Into<String>) {
        let text = message.into();
        if !self.warnings.contains(&text) {
            self.warnings.push(text);
        }
    }
    pub(super) fn unknown(&mut self, message: impl Into<String>, blocking: bool) {
        let text = message.into();
        if !self.unresolved.contains(&text) {
            self.unresolved.push(text);
        }
        self.blocked |= blocking;
    }
}

// Field identifiers are compile-checked against PrintSettings. Change rows are
// generated from the final diff, so a field appears once with its final reason.
macro_rules! set {
    ($p:expr, $field:ident, $value:expr, $reason:expr, $evidence:expr) => {{
        let value = $value;
        if $p.settings.$field != value {
            $p.settings.$field = value;
            $p.reasons
                .insert(stringify!($field), (($reason).into(), ($evidence).into()));
        } else {
            // A source preset may already hold this value while current UI
            // differs. Preserve an earlier actual-change reason if present.
            $p.reasons
                .entry(stringify!($field))
                .or_insert_with(|| (($reason).into(), ($evidence).into()));
        }
    }};
}

#[path = "print_automation_brother.rs"]
mod brother_rules;
#[path = "print_automation_ql2.rs"]
mod ql2_rules;
#[path = "print_automation_ql_fbpl.rs"]
mod ql_fbpl_rules;
#[path = "print_automation_tdrj.rs"]
mod tdrj_rules;
#[path = "print_automation_vc500w.rs"]
mod vc500w_rules;

/// Whether vendor driver default settings are available for this model (PT-P900 series only).
pub fn driver_defaults_known(printer: &Printer) -> bool {
    crate::models::find(&printer.config.adapter, &printer.config.model)
        .and_then(|model| model.brother())
        .is_some_and(|brother| *brother.series == crate::models::brother::P900)
}

/// `apply_allowed` means this proposal may be applied to editable settings. It
/// never authorizes printing: preview, recommendation acknowledgement and fresh
/// transport preflight remain mandatory. Unknown artwork is informational;
/// missing/unsupported material or unresolved incompatible intent blocks apply.
pub fn configure(
    printer: &Printer,
    source: &str,
    current: Option<PrintSettings>,
    last_used: Option<PrintSettings>,
) -> Result<Value> {
    ensure!(
        matches!(
            source,
            "device" | "driver_default" | "last_used" | "current"
        ),
        "配置来源无效"
    );
    let Some(model) = crate::models::find(&printer.config.adapter, &printer.config.model) else {
        bail!("该机型不支持自动配置")
    };
    let is_brother = model.brother().is_some();
    let is_epson = model.epson().is_some();
    let is_ql = model.brother_ql().is_some();
    let is_ql2 = model.brother_ql2().is_some();
    let is_fbpl = model.brother_fbpl().is_some();
    let is_tdrj = model.brother_tdrj().is_some();
    let is_vc500w = model.brother_vc500w().is_some();
    if source == "driver_default" && !driver_defaults_known(printer) {
        bail!("该机型无默认设置");
    }
    for value in [&current, &last_used].into_iter().flatten() {
        ensure!(value.margin_mm.is_none_or(f64::is_finite), "边距数值无效");
    }
    let device_defaults = print_profiles::defaults(printer);
    let settings = match source {
        "current" => current.clone().context("缺少当前打印设置")?,
        "last_used" => last_used.context("无上次打印记录")?,
        "device" => device_defaults.as_ref().cloned().unwrap_or_default(),
        "driver_default" => PrintSettings::default(),
        _ => unreachable!(),
    };
    let mut p = Proposal {
        settings,
        reasons: BTreeMap::new(),
        warnings: vec![],
        unresolved: vec![],
        blocked: false,
    };
    // Continuation cut phase is internal to a resumed job and never belongs in proposed settings.
    p.settings.cut_first_group_n = None;
    if source == "driver_default" {
        set!(p, mode, PrintMode::Standard, "使用默认标准模式", DRIVER);
        set!(p, cut_mode, CutMode::EachLabel, "默认每张全切", DRIVER);
        set!(p, cut_every_n, None, "全切无需设置间隔", DRIVER);
        set!(p, half_cut, true, "默认开启半切", DRIVER);
        set!(p, chain_print, false, "默认关闭链式打印", DRIVER);
        set!(
            p,
            special_tape_no_cut,
            false,
            "默认关闭特殊色带（不剪切）",
            DRIVER
        );
        set!(p, mirror, false, "默认关闭镜像", DRIVER);
        if let Some(series) = crate::models::brother_series(&printer.config.model) {
            let feed = series.standard;
            set!(
                p,
                margin_mm,
                Some(f64::from(feed.margin.0) * 25.4 / f64::from(feed.dpi)),
                "使用默认设备边距",
                DRIVER
            );
        }
    }
    if source == "device" && is_epson {
        match &device_defaults {
            Ok(defaults) => {
                set!(p, mode, defaults.mode, "按当前耗材设置速度", EPSON);
                set!(p, density, defaults.density, "按当前耗材设置浓度", EPSON);
                set!(p, mirror, defaults.mirror, "按当前耗材设置镜像", EPSON);
            }
            Err(error) => p.unknown(format!("无法获取配置：{error}"), true),
        }
    }
    if p.settings.mode == PrintMode::Default {
        match &device_defaults {
            Ok(defaults) => set!(p, mode, defaults.mode, "采用默认打印模式", PLATFORM),
            Err(error) => p.unknown(format!("默认模式未确定：{error}"), true),
        }
    }
    set!(
        p,
        acknowledge_media_recommendations,
        false,
        "更新配置后需重新确认",
        PLATFORM
    );
    if !is_epson {
        set!(
            p,
            die_cut_width_offset,
            None,
            "该机型不支持模切标签对齐",
            PLATFORM
        );
        set!(
            p,
            die_cut_length_offset,
            None,
            "该机型不支持模切标签对齐",
            PLATFORM
        );
        if p.settings.pre_print_cut.is_some() {
            set!(p, pre_print_cut, None, "该机型不支持打印前裁切", PLATFORM);
        }
    }
    if is_brother {
        brother_rules::apply(printer, source, &mut p);
    } else if is_ql {
        ql_fbpl_rules::apply_ql(printer, source, &mut p);
    } else if is_ql2 {
        ql2_rules::apply_ql2(printer, source, &mut p);
    } else if is_fbpl {
        ql_fbpl_rules::apply_fbpl(printer, source, &mut p);
    } else if is_tdrj {
        tdrj_rules::apply_tdrj(printer, source, &mut p);
    } else if is_vc500w {
        vc500w_rules::apply_vc500w(printer, source, &mut p);
    } else {
        epson_rules(printer, source, &mut p);
    }
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);
    // A dormant interval is not an additional cutting request. Preserve actual
    // EveryN intent; invalid/out-of-range N is reported, never guessed/clamped.
    if p.settings.cut_mode != CutMode::EveryN {
        set!(p, cut_every_n, None, "非间隔切割，已清除间隔张数", PLATFORM);
    }
    if is_brother && let Some(mm) = p.settings.margin_mm {
        let mut probe = p.settings.clone();
        probe.margin_mm = None;
        if (0.0..=127.0).contains(&mm)
            && let Ok(options) = print_profiles::brother_options(&probe, printer)
            && let Ok(feed) = options.feed()
            && let Ok((minimum, maximum)) = options.margin_limits()
        {
            // Respect the medium's documented margin bounds (fixed 70 dots for FLe;
            // 28-dot floor for heat-shrink tubes; feed floor for continuous tape).
            let dpi = feed.dpi;
            let dots = (mm * f64::from(dpi) / 25.4).round();
            if minimum == maximum {
                if dots != f64::from(minimum) {
                    set!(
                        p,
                        margin_mm,
                        Some(f64::from(minimum) * 25.4 / f64::from(dpi)),
                        "FLe 模切旗帜边距固定，不可调整",
                        BROTHER
                    );
                }
            } else if dots < f64::from(minimum) {
                set!(
                    p,
                    margin_mm,
                    Some(f64::from(minimum) * 25.4 / f64::from(dpi)),
                    "边距低于设备下限，已调至最小值",
                    BROTHER
                );
            }
        }
    }
    match print_profiles::profile(printer, &p.settings) {
        Ok(profile) => {
            if is_brother || is_ql || is_ql2 || is_tdrj {
                set!(
                    p,
                    margin_mm,
                    Some(profile.actual_margin_mm),
                    "已按设备规格对齐边距",
                    PLATFORM
                );
            }
        }
        Err(error) => {
            if !p.blocked {
                p.unknown(format!("设置存在冲突：{error}"), true);
            }
        }
    }
    if !printer.config.enabled {
        p.warn("设备已停用，启用后才能打印");
    }
    let previous = current
        .map(serde_json::to_value)
        .transpose()?
        .unwrap_or(Value::Null);
    let proposed = serde_json::to_value(&p.settings)?;
    let (source_reason, source_evidence) = match source {
        "driver_default" => ("使用默认设置", DRIVER),
        "device" => (
            "按当前设备和耗材配置",
            if is_brother || is_ql || is_ql2 || is_fbpl || is_tdrj || is_vc500w {
                BROTHER
            } else {
                EPSON
            },
        ),
        "last_used" => ("沿用上次打印设置", PLATFORM),
        _ => ("保留当前设置", PLATFORM),
    };
    let mut changes = Vec::new();
    for (field, to) in proposed.as_object().context("设置数据无效")? {
        let from = previous.get(field).unwrap_or(&Value::Null);
        if from == to {
            continue;
        }
        let (reason, evidence) = p
            .reasons
            .get(field.as_str())
            .map(|(r, e)| (r.as_str(), e.as_str()))
            .unwrap_or((source_reason, source_evidence));
        changes
            .push(json!({"field":field,"from":from,"to":to,"reason":reason,"evidence":evidence}));
    }
    Ok(
        json!({"source":source,"proposed_settings":proposed,"changes":changes,
        "warnings":p.warnings,"unresolved":p.unresolved,"apply_allowed":!p.blocked}),
    )
}

pub(super) fn select_material(
    p: &mut Proposal,
    source: &str,
    actual: Option<u8>,
    evidence: &str,
) -> Option<u8> {
    if let Some(kind) = actual {
        if source == "current"
            && p.settings
                .expected_media_type
                .is_some_and(|expected| expected != kind)
        {
            p.unknown("所选耗材与装载不符，请改自动", true);
        } else {
            set!(
                p,
                expected_media_type,
                Some(kind),
                "已匹配当前装载耗材",
                evidence
            );
        }
    }
    p.settings.expected_media_type.or(actual)
}

fn epson_rules(printer: &Printer, source: &str, p: &mut Proposal) {
    p.settings.custom_record = None;
    // Epson page command T only masks the leading edge without extending label length;
    // margins are implemented in editor canvas whitespace, so clear any carried/historic value.
    let had_nonzero_margin = p.settings.margin_mm.is_some_and(|mm| mm != 0.0);
    set!(p, margin_mm, None, "余白请在布局中设置", EPSON);
    if source == "last_used" && had_nonzero_margin {
        p.warn("设备余白已清除，请在布局中设置");
    }
    // Options the configured model's command set lacks give way before the media rules apply.
    let Ok(model) = epson::profile(&printer.config.model) else {
        p.unknown("该机型不在支持列表中", true);
        return;
    };
    if !model.supports_low_speed() {
        if p.settings.mode != PrintMode::Standard {
            set!(
                p,
                mode,
                PrintMode::Standard,
                "该机型为固定速度，已改为标准",
                EPSON_MODEL
            );
        }
    } else if !model.middle_speed && p.settings.mode == PrintMode::Medium {
        set!(
            p,
            mode,
            PrintMode::Slow,
            "该机型不支持中速，已改为低速",
            EPSON_MODEL
        );
    }
    if !model.half_cut {
        set!(p, half_cut, false, "该机型不支持半切", EPSON_MODEL);
    }
    if !model.continuous_half_cut {
        set!(
            p,
            half_cut_continuous,
            false,
            "该机型不支持连续半切",
            EPSON_MODEL
        );
    }
    if !model.half_cut_error_detection {
        set!(
            p,
            half_cut_error_detection,
            false,
            "该机型不支持半切异常检测",
            EPSON_MODEL
        );
    }
    if !model.drop_stop {
        set!(p, drop_stop, false, "该机型不支持智能感应裁切", EPSON_MODEL);
    }
    if !matches!(
        model.family,
        crate::models::EpsonFamily::L4_78b | crate::models::EpsonFamily::Usb20bZ900
    ) {
        if p.settings.die_cut_width_offset.is_some() {
            set!(
                p,
                die_cut_width_offset,
                None,
                "该机型不支持模切标签对齐",
                EPSON_MODEL
            );
        }
        if p.settings.die_cut_length_offset.is_some() {
            set!(
                p,
                die_cut_length_offset,
                None,
                "该机型不支持模切标签对齐",
                EPSON_MODEL
            );
        }
    }
    let status = match serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()) {
        Ok(value) => value,
        Err(_) => {
            p.unknown("请先同步设备状态", true);
            return;
        }
    };
    select_material(p, source, Some(status.media_type), EPSON);
    let constraints = match epson::options::MediaConstraints::from_status(&status) {
        Ok(value) => value,
        Err(error) => {
            p.unknown(format!("无法读取耗材限制：{error}"), true);
            return;
        }
    };
    if !constraints.native_material_supported {
        p.unknown("当前耗材或带宽暂不支持打印", true);
    }
    if !constraints.limits_readable {
        p.warn(epson::options::UNREADABLE_LIMITS);
    }
    if status.model != printer.config.model
        || status.media_width_mm != printer.config.media_width_mm
    {
        p.unknown("设备型号或带宽与配置不符", true);
    }
    if p.settings.chain_print {
        set!(p, chain_print, false, "Epson 不支持链式打印", PLATFORM);
        p.unknown("Epson 不支持链式打印", true);
    }
    if p.settings.special_tape_no_cut {
        set!(p, cut_mode, CutMode::None, "已改为不切割", EPSON);
        set!(p, special_tape_no_cut, false, "Epson 使用不切割选项", EPSON);
    }
    let allowed_cuts = epson::options::allowed_cut_modes(
        &constraints,
        epson::options::big_roll_spec_from_status(&status),
    );
    let current_epson_cut = match p.settings.cut_mode {
        CutMode::EachLabel => epson::options::CutMode::EachLabel,
        CutMode::AfterJob => epson::options::CutMode::AfterJob,
        CutMode::None => epson::options::CutMode::None,
        CutMode::EveryN => epson::options::CutMode::EveryN,
    };
    if !allowed_cuts.contains(&current_epson_cut) {
        let fallback = match allowed_cuts[0] {
            epson::options::CutMode::None => CutMode::None,
            epson::options::CutMode::AfterJob => CutMode::AfterJob,
            epson::options::CutMode::EachLabel => CutMode::EachLabel,
            epson::options::CutMode::EveryN => CutMode::EveryN,
        };
        let (reason, evidence) = if !constraints.full_cut_allowed {
            if constraints.manual_cut_only {
                (
                    epson::options::SCISSORS_REASON,
                    epson::options::SCISSORS_EVIDENCE,
                )
            } else {
                ("当前耗材不支持全切，已改为不切割", EPSON)
            }
        } else {
            ("该模切仅支持结束后切断，已调整", EPSON)
        };
        set!(p, cut_mode, fallback, reason, evidence);
    }
    if !epson::options::supports_die_cut_alignment(model, &status) {
        if p.settings.die_cut_width_offset.is_some() {
            set!(
                p,
                die_cut_width_offset,
                None,
                "当前耗材不支持模切标签对齐",
                EPSON
            );
        }
        if p.settings.die_cut_length_offset.is_some() {
            set!(
                p,
                die_cut_length_offset,
                None,
                "当前耗材不支持模切标签对齐",
                EPSON
            );
        }
    }
    if !constraints.half_cut_allowed {
        let (reason, evidence) = if constraints.manual_cut_only {
            (
                epson::options::SCISSORS_REASON,
                epson::options::SCISSORS_EVIDENCE,
            )
        } else if epson::options::half_cut_forbidden_36mm_to(&status) {
            (
                epson::options::HALF_CUT_36MM_TO_REASON,
                epson::options::HALF_CUT_36MM_TO_EVIDENCE,
            )
        } else {
            ("当前耗材不支持半切，已关闭半切", EPSON)
        };
        set!(p, half_cut, false, reason, evidence);
    }
    if !epson::options::supports_half_cut_error_detection(model, &constraints) {
        set!(
            p,
            half_cut_error_detection,
            false,
            "当前耗材不支持半切异常检测",
            EPSON
        );
    }
    if matches!(p.settings.cut_mode, CutMode::None | CutMode::EveryN) {
        set!(p, half_cut, false, "当前切割方式不支持半切，已关闭", EPSON);
    }
    if !p.settings.half_cut {
        set!(
            p,
            half_cut_continuous,
            false,
            "未开启半切，已关闭连续半切",
            EPSON
        );
    }
    if p.settings.drop_stop {
        if status.raw_fields.get("TWS") == Some(&1) {
            set!(
                p,
                drop_stop,
                false,
                "已装复卷机，已关闭智能感应裁切",
                EPSON_DRIVER
            );
        } else if p.settings.cut_mode != CutMode::EachLabel || p.settings.half_cut {
            set!(
                p,
                drop_stop,
                false,
                "智能感应裁切仅限全切，已关闭",
                EPSON_DRIVER
            );
        }
    }
    if p.settings.cut_mode != CutMode::EveryN {
        set!(p, cut_every_n, None, "非间隔切割，已清除间隔张数", EPSON);
    }
    let effective_media_type = p.settings.expected_media_type.unwrap_or(status.media_type);
    let pre_cut = print_profiles::epson_pre_print_cut_support(
        model,
        status.media_width_mm,
        effective_media_type,
        Some(&status),
        p.settings.cut_mode,
    );
    if !pre_cut.supported {
        if p.settings.pre_print_cut.is_some() {
            set!(
                p,
                pre_print_cut,
                None,
                pre_cut.reason.unwrap_or("当前耗材不支持打印前裁切"),
                EPSON
            );
        }
    } else if source == "device" {
        set!(p, pre_print_cut, Some(true), "默认开启打印前裁切", EPSON);
    }
    if p.settings.density.is_none() {
        set!(p, density, Some(0), "未指定浓度，使用默认浓度 0", EPSON);
    }
    let recommendation = &constraints.recommended_settings;
    let suggested_mode = if !model.supports_low_speed() {
        PrintMode::Standard
    } else {
        match recommendation.speed {
            epson::options::Speed::High => PrintMode::Fast,
            epson::options::Speed::Middle => PrintMode::Medium,
            epson::options::Speed::Low => PrintMode::Slow,
        }
    };
    let raw = constraints.suggestion_bits();
    if (raw & (4 | 64) != 0 && p.settings.mode != suggested_mode)
        || (raw & 8 != 0 && p.settings.density != Some(recommendation.density))
        || (raw & 2 != 0 && p.settings.mirror != recommendation.mirror)
    {
        p.warn("设置与耗材要求不同，需确认");
    }
    let state = epson::status::evaluate(&status);
    if state.blocking {
        p.warn(format!("设备未就绪：{}", state.label));
    }
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut p.settings);
    if let Ok(mut options) = print_profiles::epson_options(&printer.config.model, &p.settings) {
        // Only bypass optional recommendation acknowledgement for proposal
        // feasibility; it stays false in returned settings. Hard rules remain.
        options.acknowledge_media_recommendations = true;
        if let Err(error) = options.validate_media_rules(&status, &constraints) {
            p.unknown(format!("当前设置不符合耗材限制：{error}"), true);
        }
    }
}
