//! Pure pool eligibility and load-based scheduling evaluation. No probes, routing mutation or retries.
#[path = "scheduling_profile.rs"]
mod profile;

use profile::{compare_profiles, native_geometry_hint, profiles_match, push_unique};
pub use profile::{printable_area_signature, profile_key};

use crate::{
    model::Printer,
    print_profiles::{self, PrintProfile},
    print_settings::{PrintMode, PrintSettings},
    protocol::brother,
    supplies,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const MAX_CANDIDATES: usize = 16;
pub const MAX_STATUS_AGE_SECONDS: i64 = 180;
pub const MAX_VARIANTS: usize = 4;
pub const PRIMARY_VARIANT_ID: &str = "primary";

/// Validated non-primary raster variant supplied for cross-vendor / cross-resolution pools.
#[derive(Debug, Clone)]
pub struct VariantSpec {
    pub variant_id: String,
    pub profile: PrintProfile,
    pub settings: PrintSettings,
}

/// Optional multi-variant evaluation context for `evaluate_with_options`.
#[derive(Default)]
pub struct VariantEvaluation<'a> {
    pub variants: &'a [VariantSpec],
    pub group_rejections: Option<&'a BTreeMap<String, String>>,
    pub copies: Option<u16>,
}

/// Pool matching policy: either exact model + media signature, or width + normalized colour with
/// matching raster geometry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulingStrategy {
    #[default]
    ModelAndMedia,
    WidthAndColor,
}

impl SchedulingStrategy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelAndMedia => "model_and_media",
            Self::WidthAndColor => "width_and_color",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "model_and_media" => Some(Self::ModelAndMedia),
            "width_and_color" => Some(Self::WidthAndColor),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ModelAndMedia => "型号与标签带一致",
            Self::WidthAndColor => "宽度与颜色一致",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub printer_id: String,
    pub target_fingerprint: String,
    pub media_signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QueueLoad {
    pub queued_jobs: u64,
    pub queue_pages: u64,
    pub unsettled_jobs: u64,
    pub oldest_queued_at: Option<i64>,
}

/// Canonical ascending load-ranking key shared by pool dispatch and recovery replacement choice:
/// fewest queued pages, fewest queued jobs, oldest queued job first (idle last), then printer id.
pub fn candidate_rank_key(
    queue_pages: u64,
    queued_jobs: u64,
    oldest_queued_at: Option<i64>,
    printer_id: &str,
) -> (u64, u64, i64, &str) {
    (
        queue_pages,
        queued_jobs,
        oldest_queued_at.unwrap_or(i64::MAX),
        printer_id,
    )
}

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub printer_id: String,
    pub name: String,
    pub status: String,
    pub eligible: bool,
    pub reasons: Vec<String>,
    pub queue_pages: u64,
    pub queued_jobs: u64,
    pub unsettled_jobs: u64,
    pub oldest_queued_at: Option<i64>,
    pub last_seen: Option<i64>,
    pub status_age_seconds: Option<i64>,
    pub feed_dpi: Option<u32>,
    pub head_dpi: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printable_height_points: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<String>,
    pub rank: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PoolPlan {
    pub strategy: SchedulingStrategy,
    pub selected_printer_id: Option<String>,
    pub reason: String,
    pub candidates: Vec<Candidate>,
    pub targets: Vec<Target>,
    pub max_status_age_seconds: i64,
    pub warnings: Vec<String>,
}

pub struct EvaluationInput<'a> {
    pub reference: &'a Printer,
    pub settings: &'a PrintSettings,
    pub confirmed_signature: &'a str,
    pub printers: &'a [Printer],
    pub loads: &'a BTreeMap<String, QueueLoad>,
    pub frozen: Option<&'a [Target]>,
    pub strategy: SchedulingStrategy,
    pub at: i64,
}

/// Adapts `expected_media_type` for a candidate under `WidthAndColor` so safety rules validate
/// against the candidate's actual loaded media type rather than requiring the baseline's media type.
pub fn candidate_settings(
    printer: &Printer,
    settings: &PrintSettings,
    strategy: SchedulingStrategy,
) -> PrintSettings {
    if strategy == SchedulingStrategy::ModelAndMedia {
        return settings.clone();
    }
    let mut adapted = settings.clone();
    print_profiles::drop_foreign_options(&printer.config.adapter, &mut adapted);
    if printer.capabilities["source"] != "brother_web" {
        adapted.expected_media_type = printer.capabilities["media_type"]
            .as_u64()
            .and_then(|value| u8::try_from(value).ok());
    }
    adapted
}

/// Per-printer pool readiness shared by scheduling evaluation and printer API payloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrinterPoolStatus {
    pub ready: bool,
    pub reason: Option<String>,
    pub media_signature: Option<String>,
    pub unsettled_jobs: u64,
    pub queue_pages: u64,
}

fn device_unavailable_label(printer: &Printer) -> Option<String> {
    let blocking = printer.capabilities["device_state"]["blocking"] == true;
    if printer.status == "ready" && !blocking {
        return None;
    }
    if printer.status == "offline" {
        return Some("离线".into());
    }
    if let Some(label) = printer.capabilities["device_state"]["label"]
        .as_str()
        .filter(|s| !s.is_empty() && *s != "就绪")
    {
        return Some(label.to_owned());
    }
    let fallback = match printer.status.as_str() {
        "stopped" => "停机",
        "busy" => "忙碌",
        "unknown" if printer.last_seen.is_none() => "请先同步",
        "unknown" => "未同步",
        _ if blocking => "设备异常",
        _ => "未就绪",
    };
    Some(fallback.into())
}

fn is_status_fresh(printer: &Printer, at: i64) -> bool {
    printer
        .last_seen
        .is_some_and(|seen| (0..=MAX_STATUS_AGE_SECONDS).contains(&at.saturating_sub(seen)))
}

fn valid_media_signature(printer: &Printer) -> Option<String> {
    print_profiles::media_signature(printer)
        .ok()
        .flatten()
        .filter(|value| !value.is_empty())
}

fn brother_colors_known(printer: &Printer) -> bool {
    if printer.config.adapter != "brother_raster" {
        return true;
    }
    serde_json::from_value::<brother::BrotherStatus>(printer.capabilities.clone()).is_ok_and(|s| {
        s.tape_color != 2
            && s.text_color != 2
            && brother::media::tape_color_name(s.tape_color).is_some()
            && brother::media::text_color_name(s.text_color).is_some()
    })
}

/// Evaluates per-device runtime prerequisites for joining a print pool at timestamp `at`.
pub fn printer_pool_status(
    printer: &Printer,
    load: Option<&QueueLoad>,
    at: i64,
) -> PrinterPoolStatus {
    let unsettled_jobs = load.map_or(0, |l| l.unsettled_jobs);
    let queue_pages = load.map_or(0, |l| l.queue_pages);
    let media_signature = valid_media_signature(printer);
    let reason = if !printer.config.enabled {
        Some("已停用".into())
    } else if !crate::models::supports_print_pool(&printer.config.adapter) {
        Some("不支持打印池".into())
    } else if let Some(label) = device_unavailable_label(printer) {
        Some(label)
    } else if printer.last_error.is_some() {
        Some("同步失败".into())
    } else if unsettled_jobs > 0 {
        Some("存在未决任务".into())
    } else if printer.last_seen.is_none() {
        Some("请先同步".into())
    } else if !is_status_fresh(printer, at) {
        Some("状态已过期".into())
    } else if media_signature.is_none() {
        Some("耗材未识别".into())
    } else if !brother_colors_known(printer) {
        Some("颜色未知".into())
    } else {
        None
    };
    PrinterPoolStatus {
        ready: reason.is_none(),
        reason,
        media_signature,
        unsettled_jobs,
        queue_pages,
    }
}

fn evaluate_strict(
    reference: &Printer,
    printer: &Printer,
    settings: &PrintSettings,
    baseline_profile: &Result<PrintProfile>,
    confirmed_signature: &str,
    signature: Option<&str>,
    reasons: &mut Vec<String>,
) -> (Option<u32>, Option<u32>, Option<u32>, Option<String>) {
    if printer.config.adapter != reference.config.adapter
        || printer.config.model != reference.config.model
    {
        push_unique(reasons, "型号不同");
    }
    if printer.config.media_width_mm != reference.config.media_width_mm {
        push_unique(reasons, "标签带宽不同");
    }
    let profile = print_profiles::profile(printer, settings);
    match (baseline_profile, &profile) {
        (Ok(base), Ok(value)) => compare_profiles(base, value, reasons),
        (_, Err(error)) => push_unique(reasons, format!("设置不兼容：{error}")),
        _ => {}
    }
    if let Err(error) = print_profiles::validate_media(printer, settings) {
        push_unique(reasons, format!("状态或耗材不满足：{error}"));
    }
    // Brother defines explicit unknown/other colors; equal unknown values cannot prove same media.
    if !brother_colors_known(printer) {
        push_unique(reasons, "耗材颜色未知");
    }
    if signature != Some(confirmed_signature) || signature.is_none() {
        push_unique(reasons, "耗材与基准不同");
    }
    (
        profile.as_ref().ok().map(|p| p.feed_dpi),
        profile.as_ref().ok().map(|p| p.head_dpi),
        profile.as_ref().ok().map(|p| p.printable_height_points),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_width_and_color(
    reference: &Printer,
    printer: &Printer,
    settings: &PrintSettings,
    baseline_profile: &Result<PrintProfile>,
    baseline_width: Option<f64>,
    baseline_colors: Option<supplies::NormalizedMediaColors>,
    signature: Option<&str>,
    options: &VariantEvaluation<'_>,
    reasons: &mut Vec<String>,
) -> (Option<u32>, Option<u32>, Option<u32>, Option<String>) {
    let is_native = matches!(
        printer.config.adapter.as_str(),
        "brother_raster" | "epson_labelworks"
    );
    if !is_native {
        push_unique(reasons, "不支持打印池");
        return (None, None, None, None);
    }
    let cand_width = supplies::reported_width_mm(printer);
    match (baseline_width, cand_width) {
        (_, None) => push_unique(reasons, "带宽未知"),
        (Some(base_w), Some(cand_w)) if (base_w - cand_w).abs() >= 0.01 => {
            push_unique(reasons, "标签带宽不同");
        }
        _ => {}
    }
    let cand_colors = supplies::normalized_colors(printer);
    match (baseline_colors, cand_colors) {
        (_, None) => push_unique(reasons, "颜色未知"),
        (Some(base_c), Some(cand_c)) if base_c != cand_c => {
            push_unique(reasons, "颜色不同");
        }
        _ => {}
    }
    if let Some(copies) = options.copies
        && copies > print_profiles::copies_max(printer)
    {
        push_unique(reasons, "份数超出机型上限");
    }
    if let Some(rejected) = options
        .group_rejections
        .and_then(|map| map.get(&printer.id))
        .filter(|reason| !reason.trim().is_empty())
    {
        push_unique(reasons, rejected.as_str());
    }
    let adapted = candidate_settings(printer, settings, SchedulingStrategy::WidthAndColor);
    let hint = native_geometry_hint(printer, &adapted);
    let mut feed_dpi = None;
    let mut head_dpi = hint.map(|(head, _, _)| head);
    let mut printable_height = hint.and_then(|(_, height, _)| height);
    let mut matched_variant: Option<String> = None;

    if let Ok(base) = baseline_profile {
        // 1. Try matching the baseline ("primary") raster profile directly.
        let mut matched_primary = false;
        if printer.config.adapter == reference.config.adapter
            && let Ok(value) = print_profiles::profile(printer, &adapted)
            && profiles_match(base, &value)
        {
            feed_dpi = Some(value.feed_dpi);
            head_dpi = Some(value.head_dpi);
            printable_height = Some(value.printable_height_points);
            matched_variant = Some(PRIMARY_VARIANT_ID.to_owned());
            matched_primary = true;
            if let Err(error) = print_profiles::validate_media(printer, &adapted) {
                push_unique(reasons, format!("状态或耗材不满足：{error}"));
            }
        }
        // 2. If not matching baseline, check supplied cross-vendor / cross-resolution variants.
        if !matched_primary && !options.variants.is_empty() {
            for variant in options.variants {
                if variant.profile.adapter != printer.config.adapter {
                    continue;
                }
                let variant_adapted = candidate_settings(
                    printer,
                    &variant.settings,
                    SchedulingStrategy::WidthAndColor,
                );
                if let Ok(value) = print_profiles::profile(printer, &variant_adapted)
                    && profiles_match(&variant.profile, &value)
                {
                    feed_dpi = Some(value.feed_dpi);
                    head_dpi = Some(value.head_dpi);
                    printable_height = Some(value.printable_height_points);
                    matched_variant = Some(variant.variant_id.clone());
                    if let Err(error) = print_profiles::validate_media(printer, &variant_adapted) {
                        push_unique(reasons, format!("状态或耗材不满足：{error}"));
                    }
                    break;
                }
            }
        }
        // 3. Report concise raster incompatibility when no variant matched.
        if matched_variant.is_none()
            && options
                .group_rejections
                .and_then(|m| m.get(&printer.id))
                .is_none()
        {
            if printer.config.adapter == reference.config.adapter {
                if hint.is_some_and(|(head, _, _)| head != base.head_dpi) {
                    push_unique(reasons, "分辨率不同");
                } else {
                    match print_profiles::profile(printer, &adapted) {
                        Ok(value) => {
                            feed_dpi = Some(value.feed_dpi);
                            head_dpi = Some(value.head_dpi);
                            printable_height = Some(value.printable_height_points);
                            compare_profiles(base, &value, reasons);
                            if let Err(error) = print_profiles::validate_media(printer, &adapted) {
                                push_unique(reasons, format!("状态或耗材不满足：{error}"));
                            }
                        }
                        Err(error) => push_unique(reasons, format!("设置不兼容：{error}")),
                    }
                }
            } else {
                match hint {
                    None => push_unique(reasons, "不支持该机型"),
                    Some((cand_head, cand_height, cand_has_margin)) => {
                        if cand_head != base.head_dpi {
                            push_unique(reasons, "分辨率不同");
                        } else if cand_height != Some(base.printable_height_points) {
                            push_unique(reasons, "可打印高度不同");
                        } else if cand_has_margin != (base.margin_dots > 0) {
                            push_unique(reasons, "设备边距不同");
                        } else {
                            match print_profiles::profile(printer, &adapted) {
                                Ok(value) => {
                                    feed_dpi = Some(value.feed_dpi);
                                    head_dpi = Some(value.head_dpi);
                                    printable_height = Some(value.printable_height_points);
                                    compare_profiles(base, &value, reasons);
                                    if let Err(error) =
                                        print_profiles::validate_media(printer, &adapted)
                                    {
                                        push_unique(reasons, format!("状态或耗材不满足：{error}"));
                                    }
                                }
                                Err(_) => push_unique(reasons, "设备参数不兼容"),
                            }
                        }
                    }
                }
            }
        }
    }
    if signature.is_none()
        && !reasons.iter().any(|reason| {
            matches!(
                reason.as_str(),
                "颜色未知" | "带宽未知" | "不支持打印池" | "分辨率不同"
            )
        })
    {
        push_unique(reasons, "耗材状态不完整");
    }
    (feed_dpi, head_dpi, printable_height, matched_variant)
}

/// `reference` is always the original base printer, including when it is not among frozen eligible
/// targets. Its confirmed material signature must remain equal. Eligibility is rechecked under the
/// Store lock at insertion time using the same strategy.
pub fn evaluate(input: EvaluationInput<'_>) -> Result<PoolPlan> {
    evaluate_with_options(input, &VariantEvaluation::default())
}

/// Evaluates pool candidates with optional multi-variant raster specs and group rejections.
pub fn evaluate_with_options(
    input: EvaluationInput<'_>,
    options: &VariantEvaluation<'_>,
) -> Result<PoolPlan> {
    let EvaluationInput {
        reference,
        settings,
        confirmed_signature,
        printers,
        loads,
        frozen,
        strategy,
        at,
    } = input;
    ensure!(settings.mode != PrintMode::Default, "请先确认打印模式");
    if strategy == SchedulingStrategy::ModelAndMedia {
        ensure!(options.variants.is_empty(), "多机型打印须选宽度与颜色一致");
    }
    let has_variants = !options.variants.is_empty()
        || frozen.is_some_and(|targets| targets.iter().any(|t| t.variant_id.is_some()));
    let count = frozen.map_or(printers.len(), <[Target]>::len);
    ensure!(
        (1..=MAX_CANDIDATES).contains(&count),
        "打印池最多选择 16 台设备"
    );
    let mut ids = HashSet::new();
    for id in frozen
        .map(|v| v.iter().map(|x| x.printer_id.as_str()).collect::<Vec<_>>())
        .unwrap_or_else(|| printers.iter().map(|p| p.id.as_str()).collect())
    {
        ensure!(ids.insert(id), "候选设备重复");
    }
    let mut baseline_errors = Vec::new();
    if !crate::models::supports_print_pool(&reference.config.adapter) {
        baseline_errors.push("该机型暂不支持打印池".into());
    }
    if confirmed_signature.is_empty() {
        baseline_errors.push("基准耗材状态不完整，请先同步".into());
    }
    match print_profiles::media_signature(reference) {
        Ok(Some(value)) if value == confirmed_signature && !value.is_empty() => {}
        _ => baseline_errors.push("基准耗材已变化，请重新预览".into()),
    }
    let baseline_profile = print_profiles::profile(reference, settings);
    if let Err(error) = &baseline_profile {
        baseline_errors.push(format!("基准设备设置无效：{error}"));
    }
    let baseline_width = supplies::reported_width_mm(reference);
    let baseline_colors = supplies::normalized_colors(reference);
    if strategy == SchedulingStrategy::WidthAndColor {
        if baseline_width.is_none() {
            baseline_errors.push("基准耗材宽度未知".into());
        }
        if baseline_colors.is_none() {
            baseline_errors.push("基准耗材颜色未知".into());
        }
    }
    let by_id: BTreeMap<&str, &Printer> = printers.iter().map(|p| (p.id.as_str(), p)).collect();
    let requested: Vec<(&str, Option<&Target>)> = if let Some(targets) = frozen {
        targets
            .iter()
            .map(|t| (t.printer_id.as_str(), Some(t)))
            .collect()
    } else {
        printers.iter().map(|p| (p.id.as_str(), None)).collect()
    };
    let mut candidates = Vec::with_capacity(count);
    let mut targets = Vec::new();
    for (id, frozen_target) in requested {
        let load = loads.get(id).cloned().unwrap_or_default();
        let Some(printer) = by_id.get(id).copied() else {
            candidates.push(Candidate {
                printer_id: id.into(),
                name: "设备已不存在".into(),
                status: "missing".into(),
                eligible: false,
                reasons: vec!["候选设备已删除".into()],
                queue_pages: load.queue_pages,
                queued_jobs: load.queued_jobs,
                unsettled_jobs: load.unsettled_jobs,
                oldest_queued_at: load.oldest_queued_at,
                last_seen: None,
                status_age_seconds: None,
                feed_dpi: None,
                head_dpi: None,
                printable_height_points: None,
                variant_id: None,
                rank: None,
            });
            continue;
        };
        let mut reasons = baseline_errors.clone();
        if !crate::models::supports_print_pool(&printer.config.adapter) {
            push_unique(&mut reasons, "该机型暂不支持打印池");
        }
        if !printer.config.enabled {
            push_unique(&mut reasons, "设备已停用");
        }
        if let Some(detail) = device_unavailable_label(printer) {
            push_unique(&mut reasons, format!("设备未就绪：{detail}"));
        }
        if printer.last_error.is_some() {
            push_unique(&mut reasons, "上次同步失败");
        }
        let age = printer.last_seen.map(|seen| at.saturating_sub(seen));
        if !is_status_fresh(printer, at) {
            push_unique(&mut reasons, "状态已过期，请重新同步");
        }
        if load.unsettled_jobs > 0 {
            push_unique(&mut reasons, "存在未决任务");
        }
        let signature = valid_media_signature(printer);
        let (feed_dpi, head_dpi, printable_height_points, matched_variant) = match strategy {
            SchedulingStrategy::ModelAndMedia => evaluate_strict(
                reference,
                printer,
                settings,
                &baseline_profile,
                confirmed_signature,
                signature.as_deref(),
                &mut reasons,
            ),
            SchedulingStrategy::WidthAndColor => evaluate_width_and_color(
                reference,
                printer,
                settings,
                &baseline_profile,
                baseline_width,
                baseline_colors,
                signature.as_deref(),
                options,
                &mut reasons,
            ),
        };
        let target_fingerprint = printer.config.target_fingerprint();
        if let Some(target) = frozen_target {
            if target.target_fingerprint != target_fingerprint
                || signature.as_ref() != Some(&target.media_signature)
                || target.media_signature.is_empty()
            {
                push_unique(&mut reasons, "候选设备已变化，请重新预览");
            }
            if let Some(expected_variant) = &target.variant_id
                && matched_variant.as_deref() != Some(expected_variant.as_str())
            {
                push_unique(&mut reasons, "候选设备配置已变化，请重新预览");
            }
        }
        if reasons.is_empty() && signature.is_none() {
            push_unique(&mut reasons, "耗材状态不完整");
        }
        let eligible = reasons.is_empty();
        let bound_variant = if has_variants {
            matched_variant.clone()
        } else {
            None
        };
        if eligible {
            targets.push(Target {
                printer_id: printer.id.clone(),
                target_fingerprint,
                media_signature: signature.expect("eligible requires a known signature"),
                variant_id: bound_variant.clone(),
            });
        }
        candidates.push(Candidate {
            printer_id: printer.id.clone(),
            name: printer.config.name.clone(),
            status: printer.status.clone(),
            eligible,
            reasons,
            queue_pages: load.queue_pages,
            queued_jobs: load.queued_jobs,
            unsettled_jobs: load.unsettled_jobs,
            oldest_queued_at: load.oldest_queued_at,
            last_seen: printer.last_seen,
            status_age_seconds: age,
            feed_dpi,
            head_dpi,
            printable_height_points,
            variant_id: bound_variant,
            rank: None,
        });
    }
    let mut order: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.eligible)
        .map(|(i, _)| i)
        .collect();
    order.sort_by(|&a, &b| {
        let ca = &candidates[a];
        let cb = &candidates[b];
        candidate_rank_key(
            ca.queue_pages,
            ca.queued_jobs,
            ca.oldest_queued_at,
            &ca.printer_id,
        )
        .cmp(&candidate_rank_key(
            cb.queue_pages,
            cb.queued_jobs,
            cb.oldest_queued_at,
            &cb.printer_id,
        ))
    });
    for (rank, &index) in order.iter().enumerate() {
        candidates[index].rank = Some(rank + 1);
    }
    let selected_printer_id = order.first().map(|&i| candidates[i].printer_id.clone());
    let reason = if let Some(&index) = order.first() {
        let c = &candidates[index];
        format!("预计由 {} 打印（排队 {} 张）", c.name, c.queue_pages)
    } else {
        "无可用候选设备".into()
    };
    Ok(PoolPlan {
        strategy,
        selected_printer_id,
        reason,
        candidates,
        targets,
        max_status_age_seconds: MAX_STATUS_AGE_SECONDS,
        warnings: vec![],
    })
}

#[cfg(test)]
#[path = "scheduling_tests.rs"]
mod tests;
