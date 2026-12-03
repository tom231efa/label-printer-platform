//! Dynamic multi-copy pool batch planning and confirmation-preview upper-bound summaries
//! built on `native_encoding_plan`'s single-source-of-truth per-segment planner.
#[path = "native_encoding_plan_dynamic_sheets.rs"]
pub(crate) mod sheets;
#[path = "native_encoding_plan_dynamic_summary.rs"]
mod summary;

pub(crate) use sheets::{PoolSheetRecord, encode_segment_sheets};

use super::{
    DeviceEncodingPlan, PlannedRangeSegment, PoolDeviceSpec, build_pool_device_specs,
    channel_payload_limit, exclude_candidates, physical_page_length_mm, plan_candidate_slice,
    plan_range_distribution, screen_single_device_pool_candidates, validate_slice_printable_area,
};
use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::Printer,
    models::ADAPTER_EPSON_LABELWORKS,
    native_pool::ValidatedVariant,
    native_pool_precut::precheck_err,
    print_profiles,
    print_settings::{CutMode, PrintSettings},
    protocol::epson,
    scheduling::PoolPlan,
    scheduling_copies::{PageRange, SplitAlignment, compute_split_alignment},
    scheduling_split::{cut_first_group_size, cut_group_size},
};
use anyhow::Result;
use std::collections::BTreeMap;

/// Per-variant (model tab) dynamic preview summary aggregated directly from the actual encoded
/// per-sheet records of all active feasible segments belonging to that variant's device classes.
#[derive(Debug, Clone)]
pub(crate) struct DynamicVariantSummary {
    pub leading_pad_dots: Vec<u32>,
    pub leading_pad_mm: Vec<f64>,
    pub pre_print_cut_before: Vec<bool>,
    pub pre_print_cut_uncertain: Vec<bool>,
    pub pre_print_cut_estimated: bool,
    pub page_lengths_mm: Vec<f64>,
    pub total_length_mm: f64,
    pub length_estimated: bool,
    pub cut_after: Vec<bool>,
    pub cut_after_uncertain: Vec<bool>,
    pub half_cut_after: Vec<Option<bool>>,
    pub half_cut_after_uncertain: Vec<bool>,
}

/// Upper-bound dynamic pool preview summary covering physical lengths (including device margins
/// and leading padding), Epson `pre_print_cut`, and cut-position uncertainty (`cut_after_uncertain`,
/// `half_cut_after_uncertain`, `pre_print_cut_uncertain`), aggregated from actual encoded
/// per-sheet records across all feasible allocations.
#[derive(Debug, Clone)]
pub(crate) struct DynamicPreviewSummary {
    pub leading_pad_dots: Vec<u32>,
    pub leading_pad_mm: Vec<f64>,
    pub pre_print_cut_before: Vec<bool>,
    pub pre_print_cut_uncertain: Vec<bool>,
    pub pre_print_cut_estimated: bool,
    pub page_lengths_mm: Vec<f64>,
    pub total_length_mm: f64,
    pub length_estimated: bool,
    pub cut_after: Vec<bool>,
    pub cut_after_uncertain: Vec<bool>,
    pub half_cut_after: Vec<Option<bool>>,
    pub half_cut_after_uncertain: Vec<bool>,
    pub by_variant: BTreeMap<String, DynamicVariantSummary>,
}

/// Result of planning a multi-copy (`copies > 1`) pool batch for both preview and enqueue.
pub(crate) enum DynamicPoolPlan {
    /// Dynamic multi-device distribution is active; `initial_segments` are pre-verified and ready
    /// to insert with zero failed-on-create jobs.
    Dynamic {
        initial_segments: Vec<PlannedRangeSegment>,
        summary: Box<DynamicPreviewSummary>,
        excluded_printers: Vec<String>,
    },
    /// Batch cannot or should not split across multiple devices (<= 1 feasible parallel device or
    /// unsplittable alignment); falls back to single-device pool selection with exact encoding plan.
    SingleDevice {
        selected_plan: Option<Box<DeviceEncodingPlan>>,
        excluded_printers: Vec<String>,
    },
}

fn epson_continuous_precut_info<'a>(
    dev: &'a PoolDeviceSpec<'a>,
    resolved: &PrintSettings,
) -> Option<(u32, u32, &'a [u32])> {
    if dev.ctx.printer.config.adapter != ADAPTER_EPSON_LABELWORKS
        || resolved.cut_mode == CutMode::None
    {
        return None;
    }
    let width_mm = print_profiles::width(dev.ctx.printer).ok()?;
    let device = epson::profile(&dev.ctx.printer.config.model).ok()?;
    let status = serde_json::from_value::<epson::EpsonStatus>(dev.ctx.printer.capabilities.clone())
        .ok()
        .filter(|s| s.model == dev.ctx.printer.config.model);
    let media_type = status
        .as_ref()
        .map(|s| s.media_type)
        .or(resolved.expected_media_type)
        .unwrap_or(0);
    if epson::options::precut::is_fixed_length_media(device, width_mm, media_type, status.as_ref())
    {
        return None;
    }
    let blanks = dev.ctx.leading_blanks.as_deref()?;
    Some((
        device.head_to_cutter_dots(),
        epson::max_length_dots(device),
        blanks,
    ))
}

fn reachable_chunk_starts(
    total_pages: usize,
    source_pages: usize,
    devices: &[PoolDeviceSpec<'_>],
) -> Vec<bool> {
    let mut reachable = vec![false; total_pages];
    if total_pages == 0 {
        return reachable;
    }
    reachable[0] = true;
    for start in 0..total_pages {
        if !reachable[start] {
            continue;
        }
        for dev in devices {
            if let SplitAlignment::Periodic { first, step } =
                compute_split_alignment(source_pages, &dev.ctx.base_settings, start + 1)
            {
                let step = step.max(1);
                let mut next = start.saturating_add(first);
                while next < total_pages {
                    reachable[next] = true;
                    next = next.saturating_add(step);
                }
            }
        }
    }
    reachable
}

fn candidate_possible_group_starts(
    settings: &PrintSettings,
    total: usize,
    reachable: &[bool],
) -> Vec<bool> {
    let mut marks = vec![false; total];
    let cut_n = (settings.cut_mode == CutMode::EveryN)
        .then(|| cut_group_size(settings))
        .filter(|&n| n >= 1);
    for (start, &is_start) in reachable.iter().enumerate() {
        if !is_start {
            continue;
        }
        marks[start] = true;
        if let Some(n) = cut_n {
            let phase = if start == 0 {
                cut_first_group_size(settings).unwrap_or(n)
            } else {
                n
            };
            let mut pos = start.saturating_add(phase);
            while pos < total {
                marks[pos] = true;
                pos = pos.saturating_add(n);
            }
        }
    }
    marks
}

/// Validates every possible group-first position on one candidate (Epson `pre_print_cut`
/// leading-pad length limits, media rules, and minimal-segment channel budget).
fn validate_dynamic_candidate_bounds(
    dev: &PoolDeviceSpec<'_>,
    order: &[usize],
    source_pages: usize,
    reachable: &[bool],
) -> Result<()> {
    let total = order.len();
    validate_slice_printable_area(&dev.ctx.page_masked_out, order)?;
    let (resolved, _) = print_profiles::resolve(dev.ctx.printer, dev.ctx.base_settings.clone())
        .map_err(|e| precheck_err(e.to_string()))?;
    print_profiles::validate_media(dev.ctx.printer, &resolved)
        .map_err(|e| precheck_err(e.to_string()))?;

    if resolved.pre_print_cut == Some(false)
        && let Some((head_to_cutter, max_length, blanks)) =
            epson_continuous_precut_info(dev, &resolved)
    {
        let possible = candidate_possible_group_starts(&resolved, total, reachable);
        for (pos, &is_start) in possible.iter().enumerate() {
            if !is_start {
                continue;
            }
            let src_idx = order[pos];
            let width = dev.ctx.variant_dims.get(src_idx).map_or(0, |&(w, _)| w);
            let existing = blanks.get(src_idx).copied().unwrap_or(0);
            epson::options::precut::compute_extra_lead_dots(
                existing,
                head_to_cutter,
                width,
                max_length,
            )
            .map_err(|e| precheck_err(e.to_string()))?;
        }
    }

    if channel_payload_limit(dev.ctx.printer).is_some() {
        let min_len = match compute_split_alignment(source_pages, &dev.ctx.base_settings, 1) {
            SplitAlignment::Periodic { first, .. } => first.min(total),
            SplitAlignment::Unsplittable => total,
        };
        if min_len >= 1 {
            plan_candidate_slice(&dev.ctx, &order[..min_len], 1, min_len == total)?;
        }
    }
    Ok(())
}

/// Unified planner for multi-copy (`copies > 1`) print pools shared by BOTH `POST /api/print/preview`
/// and `Store::enqueue_native_pool_dynamic_with_capacity`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_dynamic_pool_batch(
    printers: &[Printer],
    eval_plan: &mut PoolPlan,
    primary_pages: &[Vec<u8>],
    primary_dims: &[(u32, u32)],
    primary_settings: &PrintSettings,
    primary_feed_dpi: u32,
    variants: &[ValidatedVariant],
    order: &[usize],
    copies: u16,
    frozen_targets: Option<&[crate::scheduling::Target]>,
    capacity: Option<&PoolCapacitySnapshot>,
) -> Result<DynamicPoolPlan> {
    let total = order.len();
    let eligible_ids: Vec<String> = eval_plan
        .candidates
        .iter()
        .filter(|c| c.eligible)
        .map(|c| c.printer_id.clone())
        .collect();
    if eligible_ids.is_empty() {
        return Ok(DynamicPoolPlan::SingleDevice {
            selected_plan: None,
            excluded_printers: Vec::new(),
        });
    }
    let active_target_ids = |plan: &PoolPlan, excluded: &[String]| -> Vec<String> {
        match frozen_targets {
            Some(targets) => targets
                .iter()
                .filter(|t| !excluded.contains(&t.printer_id))
                .map(|t| t.printer_id.clone())
                .collect(),
            None => plan
                .targets
                .iter()
                .filter(|t| !excluded.contains(&t.printer_id))
                .map(|t| t.printer_id.clone())
                .collect(),
        }
    };
    let initial_target_ids = active_target_ids(eval_plan, &[]);
    let parallel_count = capacity.map_or(initial_target_ids.len(), |cap| {
        cap.parallel_capacity_count(&initial_target_ids)
    });
    if initial_target_ids.len() <= 1 || parallel_count <= 1 {
        let (excluded, selected_plan) = screen_single_device_pool_candidates(
            printers,
            eval_plan,
            primary_pages,
            primary_dims,
            primary_settings,
            variants,
            copies,
            capacity,
        )?;
        return Ok(DynamicPoolPlan::SingleDevice {
            selected_plan: selected_plan.map(Box::new),
            excluded_printers: excluded,
        });
    }

    let raw_specs = build_pool_device_specs(
        printers,
        eval_plan,
        primary_pages,
        primary_dims,
        primary_settings,
        variants,
    );
    let mut init_failures = Vec::new();
    let mut specs = Vec::new();
    for item in raw_specs {
        match item {
            Ok(spec) => specs.push(spec),
            Err(pair) => init_failures.push(pair),
        }
    }
    let mut excluded_all = exclude_candidates(eval_plan, &init_failures);
    if specs.is_empty() {
        let msg = init_failures
            .first()
            .map(|(_, m)| m.clone())
            .unwrap_or_else(|| "当前无可用设备".into());
        return Err(precheck_err(msg));
    }

    let any_splittable = specs.iter().any(|dev| {
        compute_split_alignment(primary_pages.len(), &dev.ctx.base_settings, 1)
            .first_boundary()
            .is_some_and(|first| first < total)
    });
    if !any_splittable {
        let (more_excluded, selected_plan) = screen_single_device_pool_candidates(
            printers,
            eval_plan,
            primary_pages,
            primary_dims,
            primary_settings,
            variants,
            copies,
            capacity,
        )?;
        excluded_all.extend(more_excluded);
        return Ok(DynamicPoolPlan::SingleDevice {
            selected_plan: selected_plan.map(Box::new),
            excluded_printers: excluded_all,
        });
    }

    let reachable_all = reachable_chunk_starts(total, primary_pages.len(), &specs);
    let mut bound_failures = Vec::new();
    let mut surviving = Vec::with_capacity(specs.len());
    for dev in specs {
        match validate_dynamic_candidate_bounds(&dev, order, primary_pages.len(), &reachable_all) {
            Ok(()) => surviving.push(dev),
            Err(err) => bound_failures.push((dev.printer_id.clone(), err.to_string())),
        }
    }
    if !bound_failures.is_empty() {
        excluded_all.extend(exclude_candidates(eval_plan, &bound_failures));
    }
    if surviving.is_empty() {
        let msg = bound_failures
            .first()
            .map(|(_, m)| m.clone())
            .unwrap_or_else(|| "当前无可用设备".into());
        return Err(precheck_err(msg));
    }

    let target_ids = active_target_ids(eval_plan, &excluded_all);
    let parallel_target_count = capacity.map_or(target_ids.len(), |cap| {
        cap.parallel_capacity_count(&target_ids)
    });
    if target_ids.len() <= 1 || parallel_target_count <= 1 {
        let (more_excluded, selected_plan) = screen_single_device_pool_candidates(
            printers,
            eval_plan,
            primary_pages,
            primary_dims,
            primary_settings,
            variants,
            copies,
            capacity,
        )?;
        excluded_all.extend(more_excluded);
        return Ok(DynamicPoolPlan::SingleDevice {
            selected_plan: selected_plan.map(Box::new),
            excluded_printers: excluded_all,
        });
    }
    let parallel_devices = match capacity {
        Some(cap) => cap.filter_parallel_devices(surviving, |d| &d.printer_id),
        None => surviving,
    };

    let dist = plan_range_distribution(
        PageRange {
            start: 1,
            end: total,
        },
        order,
        primary_pages.len(),
        total,
        &parallel_devices,
    )?;

    let all_surviving_specs: Vec<PoolDeviceSpec<'_>> = build_pool_device_specs(
        printers,
        eval_plan,
        primary_pages,
        primary_dims,
        primary_settings,
        variants,
    )
    .into_iter()
    .filter_map(Result::ok)
    .collect();
    let summary = summary::compute_dynamic_preview_summary(
        &all_surviving_specs,
        order,
        primary_pages.len(),
        primary_feed_dpi,
        &dist.segments,
    )?;

    Ok(DynamicPoolPlan::Dynamic {
        initial_segments: dist.segments,
        summary: Box::new(summary),
        excluded_printers: excluded_all,
    })
}
