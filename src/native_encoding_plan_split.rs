//! Multi-device range distribution, runtime prefix re-slicing, and static split batch planning
//! built on `native_encoding_plan`'s single-source-of-truth per-segment planner.
use super::{
    CandidateContext, DeviceEncodingPlan, plan_candidate_slice, plan_candidate_whole_job,
    rerank_pool_plan, variant_ref_for_candidate,
};
use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::Printer,
    native_pool::ValidatedVariant,
    native_pool_precut::precheck_err,
    print_settings::PrintSettings,
    scheduling::{self, PoolPlan},
    scheduling_copies::{PageRange, compute_split_alignment},
    scheduling_split::{SplitSegment, water_fill_loads},
};
use anyhow::Result;
use std::cmp::Reverse;

/// One eligible device ready for multi-device range planning, pre-sorted by ascending load rank.
pub(crate) struct PoolDeviceSpec<'a> {
    pub printer_id: String,
    pub name: String,
    pub variant_id: String,
    pub queue_pages: u64,
    pub queued_jobs: u64,
    pub oldest_queued_at: Option<i64>,
    pub ctx: CandidateContext<'a>,
}

/// One verified segment produced by `plan_range_distribution` or `plan_prefix_chunks`.
#[derive(Debug, Clone)]
pub(crate) struct PlannedRangeSegment {
    pub segment: SplitSegment,
    pub encoding: DeviceEncodingPlan,
}

#[derive(Debug, Clone)]
pub(crate) struct RangeDistribution {
    pub segments: Vec<PlannedRangeSegment>,
    pub split_active: bool,
}

pub(super) fn make_split_segment(
    index: usize,
    dev: &PoolDeviceSpec<'_>,
    page_start: usize,
    page_end: usize,
) -> SplitSegment {
    let page_count = page_end - page_start + 1;
    SplitSegment {
        segment_index: index,
        printer_id: dev.printer_id.clone(),
        name: dev.name.clone(),
        variant_id: dev.variant_id.clone(),
        page_start,
        page_end,
        page_count,
        queue_pages_before: dev.queue_pages,
        queue_pages_after: dev.queue_pages.saturating_add(page_count as u64),
    }
}

pub(super) fn build_pool_device_specs<'a>(
    printers: &'a [Printer],
    eval_plan: &PoolPlan,
    primary_pages: &'a [Vec<u8>],
    primary_dims: &'a [(u32, u32)],
    primary_settings: &'a PrintSettings,
    variants: &'a [ValidatedVariant],
) -> Vec<Result<PoolDeviceSpec<'a>, (String, String)>> {
    let mut ranked: Vec<&scheduling::Candidate> =
        eval_plan.candidates.iter().filter(|c| c.eligible).collect();
    ranked.sort_by_key(|c| c.rank.unwrap_or(usize::MAX));
    let mut out = Vec::with_capacity(ranked.len());
    for cand in ranked {
        let Some(printer) = printers.iter().find(|p| p.id == cand.printer_id) else {
            continue;
        };
        let vid = cand
            .variant_id
            .as_deref()
            .unwrap_or(scheduling::PRIMARY_VARIANT_ID);
        let (var_pages, var_dims, var_settings) =
            variant_ref_for_candidate(vid, primary_pages, primary_dims, primary_settings, variants);
        match CandidateContext::build(
            printer,
            var_pages,
            var_dims,
            var_settings,
            eval_plan.strategy,
        ) {
            Ok(ctx) => out.push(Ok(PoolDeviceSpec {
                printer_id: cand.printer_id.clone(),
                name: cand.name.clone(),
                variant_id: vid.to_owned(),
                queue_pages: cand.queue_pages,
                queued_jobs: cand.queued_jobs,
                oldest_queued_at: cand.oldest_queued_at,
                ctx,
            })),
            Err(err) => out.push(Err((cand.printer_id.clone(), err.to_string()))),
        }
    }
    out
}

pub(super) fn exclude_candidates(
    eval_plan: &mut PoolPlan,
    failures: &[(String, String)],
) -> Vec<String> {
    let mut excluded = Vec::new();
    for (pid, msg) in failures {
        if let Some(cand) = eval_plan
            .candidates
            .iter_mut()
            .find(|c| c.printer_id == *pid)
        {
            cand.eligible = false;
            cand.rank = None;
            if !cand.reasons.iter().any(|r| r == msg) {
                cand.reasons.push(msg.clone());
            }
            excluded.push(pid.clone());
        }
    }
    if !excluded.is_empty() {
        eval_plan
            .targets
            .retain(|t| !excluded.contains(&t.printer_id));
        rerank_pool_plan(eval_plan);
    }
    excluded
}

/// Attempts to partition `range` across `raw` devices (`k >= 2`) such that EVERY segment satisfies:
/// - `SplitAlignment` (collated whole-set boundaries + exact `EveryN` / `cut_first_group_n` phase),
/// - `plan_slice` compaction (`MAX_SOURCE_PAGES = 100`, `MAX_SOURCE_BYTES = 20 MiB`, `copies_max`),
/// - target media rules, Epson leading-pad `max_length_dots`, 64 MB codec limit, and 10 MB agent
///   payload limit.
#[allow(clippy::too_many_arguments)]
fn try_split_across_devices(
    range: PageRange,
    global_order: &[usize],
    source_pages: usize,
    total_batch_pages: usize,
    devices: &[PoolDeviceSpec<'_>],
    raw: &[(usize, usize)],
    first_error: &mut Option<String>,
) -> Option<Vec<PlannedRangeSegment>> {
    let k = raw.len();
    debug_assert!(k >= 2);
    let range_len = range.len();
    let mut planned = Vec::with_capacity(k);
    let mut cursor_offset = 0usize;
    let mut raw_end = 0usize;

    for (j, &(dev_idx, raw_count)) in raw[..k - 1].iter().enumerate() {
        raw_end = raw_end.saturating_add(raw_count);
        let rem_len = range_len.saturating_sub(cursor_offset);
        if rem_len <= 1 {
            return None;
        }
        let target_len = raw_end.saturating_sub(cursor_offset).max(1);
        let seg_start = range.start + cursor_offset;
        let dev = &devices[dev_idx];
        let alignment = compute_split_alignment(source_pages, &dev.ctx.base_settings, seg_start);
        let mut cands = alignment.non_final_lengths(rem_len);
        if cands.is_empty() {
            return None;
        }
        cands.sort_by_key(|&len| (len.abs_diff(target_len), Reverse(len)));

        if j + 2 == k {
            let last_dev = &devices[raw[k - 1].0];
            let right_is_final = range.end == total_batch_pages;
            for len in cands {
                let left_end = seg_start + len - 1;
                let left_slice = &global_order[seg_start - 1..left_end];
                let left_enc = match plan_candidate_slice(&dev.ctx, left_slice, seg_start, false) {
                    Ok(enc) => enc,
                    Err(err) => {
                        if first_error.is_none() {
                            *first_error = Some(err.to_string());
                        }
                        continue;
                    }
                };
                let right_start = left_end + 1;
                let right_slice = &global_order[right_start - 1..range.end];
                match plan_candidate_slice(&last_dev.ctx, right_slice, right_start, right_is_final)
                {
                    Ok(right_enc) => {
                        planned.push(PlannedRangeSegment {
                            segment: make_split_segment(planned.len(), dev, seg_start, left_end),
                            encoding: left_enc,
                        });
                        planned.push(PlannedRangeSegment {
                            segment: make_split_segment(
                                planned.len(),
                                last_dev,
                                right_start,
                                range.end,
                            ),
                            encoding: right_enc,
                        });
                        return Some(planned);
                    }
                    Err(err) => {
                        if first_error.is_none() {
                            *first_error = Some(err.to_string());
                        }
                    }
                }
            }
            return None;
        }

        let mut chosen = None;
        for len in cands {
            let seg_end = seg_start + len - 1;
            let slice = &global_order[seg_start - 1..seg_end];
            match plan_candidate_slice(&dev.ctx, slice, seg_start, false) {
                Ok(enc) => {
                    chosen = Some((len, seg_end, enc));
                    break;
                }
                Err(err) => {
                    if first_error.is_none() {
                        *first_error = Some(err.to_string());
                    }
                }
            }
        }
        let (len, seg_end, enc) = chosen?;
        planned.push(PlannedRangeSegment {
            segment: make_split_segment(planned.len(), dev, seg_start, seg_end),
            encoding: enc,
        });
        cursor_offset += len;
    }
    None
}

/// Distributes one contiguous `range` across `devices` (pre-sorted by ascending load rank) using
/// water-filling while verifying EVERY segment through `plan_candidate_slice`.
///
/// Falls back to fewer devices — and ultimately a single feasible device — whenever no aligned
/// multi-device split satisfies all constraints. Rejects with the concrete failure reason when
/// even a single device cannot carry the range.
pub(crate) fn plan_range_distribution(
    range: PageRange,
    global_order: &[usize],
    source_pages: usize,
    total_batch_pages: usize,
    devices: &[PoolDeviceSpec<'_>],
) -> Result<RangeDistribution> {
    if range.is_empty() || devices.is_empty() {
        return Ok(RangeDistribution {
            segments: Vec::new(),
            split_active: false,
        });
    }
    let mut first_error: Option<String> = None;
    let is_final = range.end == total_batch_pages;
    let whole_slice = &global_order[range.start - 1..range.end];

    if devices.len() >= 2 {
        let mut limit = devices.len();
        while limit >= 2 {
            let loads: Vec<u64> = devices[..limit].iter().map(|d| d.queue_pages).collect();
            let raw = water_fill_loads(range.len(), &loads);
            if raw.len() <= 1 {
                let dev0 = &devices[0];
                if let Ok(enc) = plan_candidate_slice(&dev0.ctx, whole_slice, range.start, is_final)
                {
                    return Ok(RangeDistribution {
                        segments: vec![PlannedRangeSegment {
                            segment: make_split_segment(0, dev0, range.start, range.end),
                            encoding: enc,
                        }],
                        split_active: false,
                    });
                }
                let mut spill_raw = Vec::with_capacity(limit);
                spill_raw.push((0, range.len().saturating_sub(limit - 1).max(1)));
                for idx in 1..limit {
                    spill_raw.push((idx, 1));
                }
                if let Some(segs) = try_split_across_devices(
                    range,
                    global_order,
                    source_pages,
                    total_batch_pages,
                    devices,
                    &spill_raw,
                    &mut first_error,
                ) {
                    return Ok(RangeDistribution {
                        split_active: segs.len() > 1,
                        segments: segs,
                    });
                }
                limit -= 1;
                continue;
            }
            if let Some(segs) = try_split_across_devices(
                range,
                global_order,
                source_pages,
                total_batch_pages,
                devices,
                &raw,
                &mut first_error,
            ) {
                return Ok(RangeDistribution {
                    split_active: segs.len() > 1,
                    segments: segs,
                });
            }
            limit = raw.len() - 1;
        }
    }

    for dev in devices {
        match plan_candidate_slice(&dev.ctx, whole_slice, range.start, is_final) {
            Ok(enc) => {
                return Ok(RangeDistribution {
                    segments: vec![PlannedRangeSegment {
                        segment: make_split_segment(0, dev, range.start, range.end),
                        encoding: enc,
                    }],
                    split_active: false,
                });
            }
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err.to_string());
                }
            }
        }
    }

    Err(precheck_err(
        first_error.unwrap_or_else(|| "当前无可用设备".into()),
    ))
}

/// Runtime re-slicing helper for dynamic batches when surviving device(s) cannot carry a returned
/// range in one chunk (e.g., 2 of 3 agents drop offline leaving 500 copies > 10 MB on 1 agent,
/// or a returned range exceeds `MAX_SOURCE_PAGES` without compaction).
pub(crate) fn plan_prefix_chunks(
    range: PageRange,
    global_order: &[usize],
    source_pages: usize,
    total_batch_pages: usize,
    devices: &[PoolDeviceSpec<'_>],
) -> (Vec<PlannedRangeSegment>, Option<(PageRange, String)>) {
    if range.is_empty() || devices.is_empty() {
        return (Vec::new(), None);
    }
    let mut virtual_loads: Vec<(u64, u64, Option<i64>)> = devices
        .iter()
        .map(|d| (d.queue_pages, d.queued_jobs, d.oldest_queued_at))
        .collect();
    let mut out = Vec::new();
    let mut cursor = range.start;

    while cursor <= range.end {
        let mut order_idx: Vec<usize> = (0..devices.len()).collect();
        order_idx.sort_by(|&a, &b| {
            scheduling::candidate_rank_key(
                virtual_loads[a].0,
                virtual_loads[a].1,
                virtual_loads[a].2,
                &devices[a].printer_id,
            )
            .cmp(&scheduling::candidate_rank_key(
                virtual_loads[b].0,
                virtual_loads[b].1,
                virtual_loads[b].2,
                &devices[b].printer_id,
            ))
        });

        let rem_len = range.end - cursor + 1;
        let whole_slice = &global_order[cursor - 1..range.end];
        let whole_is_final = range.end == total_batch_pages;
        let mut first_err: Option<String> = None;
        let mut made_progress = false;

        for &idx in &order_idx {
            let dev = &devices[idx];
            match plan_candidate_slice(&dev.ctx, whole_slice, cursor, whole_is_final) {
                Ok(enc) => {
                    let mut seg = make_split_segment(out.len(), dev, cursor, range.end);
                    seg.queue_pages_before = virtual_loads[idx].0;
                    seg.queue_pages_after = virtual_loads[idx].0.saturating_add(rem_len as u64);
                    out.push(PlannedRangeSegment {
                        segment: seg,
                        encoding: enc,
                    });
                    return (out, None);
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err.to_string());
                    }
                }
            }
        }

        for &idx in &order_idx {
            let dev = &devices[idx];
            let alignment = compute_split_alignment(source_pages, &dev.ctx.base_settings, cursor);
            let cands = alignment.non_final_lengths(rem_len);
            for len in cands.into_iter().rev() {
                let seg_end = cursor + len - 1;
                let slice = &global_order[cursor - 1..seg_end];
                match plan_candidate_slice(&dev.ctx, slice, cursor, false) {
                    Ok(enc) => {
                        let mut seg = make_split_segment(out.len(), dev, cursor, seg_end);
                        seg.queue_pages_before = virtual_loads[idx].0;
                        seg.queue_pages_after = virtual_loads[idx].0.saturating_add(len as u64);
                        virtual_loads[idx].0 = seg.queue_pages_after;
                        virtual_loads[idx].1 = virtual_loads[idx].1.saturating_add(1);
                        out.push(PlannedRangeSegment {
                            segment: seg,
                            encoding: enc,
                        });
                        cursor = seg_end + 1;
                        made_progress = true;
                        break;
                    }
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err.to_string());
                        }
                    }
                }
            }
            if made_progress {
                break;
            }
        }

        if !made_progress {
            return (
                out,
                Some((
                    PageRange {
                        start: cursor,
                        end: range.end,
                    },
                    first_err.unwrap_or_else(|| "当前设备无法规划剩余分段".into()),
                )),
            );
        }
    }
    (out, None)
}

/// Unified planner for static split (`copies == 1`, `split == true`) shared by preview and enqueue.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_static_split_batch(
    printers: &[Printer],
    eval_plan: &mut PoolPlan,
    primary_pages: &[Vec<u8>],
    primary_dims: &[(u32, u32)],
    primary_settings: &PrintSettings,
    variants: &[ValidatedVariant],
    order: &[usize],
    copies: u16,
    allow_split: bool,
    capacity: Option<&PoolCapacitySnapshot>,
) -> Result<(RangeDistribution, Vec<String>)> {
    let raw_specs = build_pool_device_specs(
        printers,
        eval_plan,
        primary_pages,
        primary_dims,
        primary_settings,
        variants,
    );
    let mut failures = Vec::new();
    let mut specs = Vec::new();
    for item in raw_specs {
        match item {
            Ok(spec) => {
                let all_masked = !order.is_empty()
                    && order
                        .iter()
                        .all(|&idx| spec.ctx.page_masked_out.get(idx).copied().unwrap_or(false));
                if all_masked {
                    failures.push((
                        spec.printer_id,
                        super::printable_area::MASKED_CONTENT_ERROR.to_owned(),
                    ));
                } else {
                    specs.push(spec);
                }
            }
            Err(pair) => failures.push(pair),
        }
    }
    let excluded = exclude_candidates(eval_plan, &failures);
    if specs.is_empty() {
        if !failures.is_empty() {
            return Err(precheck_err(failures[0].1.clone()));
        }
        return Ok((
            RangeDistribution {
                segments: Vec::new(),
                split_active: false,
            },
            excluded,
        ));
    }
    if !allow_split {
        let dev = specs.remove(0);
        let enc = plan_candidate_whole_job(&dev.ctx, copies)?;
        let seg = make_split_segment(0, &dev, 1, order.len());
        return Ok((
            RangeDistribution {
                segments: vec![PlannedRangeSegment {
                    segment: seg,
                    encoding: enc,
                }],
                split_active: false,
            },
            excluded,
        ));
    }
    let parallel_devices = match capacity {
        Some(cap) => cap.filter_parallel_devices(specs, |d| &d.printer_id),
        None => specs,
    };
    let dist = plan_range_distribution(
        PageRange {
            start: 1,
            end: order.len(),
        },
        order,
        primary_pages.len(),
        order.len(),
        &parallel_devices,
    )?;
    Ok((dist, excluded))
}
