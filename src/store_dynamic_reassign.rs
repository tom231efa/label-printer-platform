//! Verified runtime reassignment for dynamic multi-copy pool batches.
//!
//! Enforces Option (a): runtime reassignment never breaks the confirmation preview's per-sheet
//! contract (cuts, half-cuts, pre-print cuts, leading blank padding, pixel output, or total tape
//! length upper bound).
//!
//! Strategy per pending segment:
//! 1. Whole-segment reassignment to an eligible device whose actual encoded `PoolSheetRecord`s
//!    match the segment's original records sheet-for-sheet and stay within confirmed bounds.
//! 2. Record-preserving re-split (only when no single device can take the segment whole): split
//!    the segment and accept ONLY if the concatenated encoded `PoolSheetRecord`s match the
//!    original segment's records sheet-for-sheet and stay within confirmed bounds.
//! 3. Cross-variant (`width_and_color`) whole-segment fallback: accept ONLY if every encoded sheet
//!    satisfies the confirmation preview's `ConfirmedDynamicBounds` (every definite cut/half-cut/
//!    pre-print-cut, per-page upper bound, and batch-wide total tape length upper bound).
//! 4. Otherwise do not auto-reassign: record the segment as a `failed` job for manual handling on
//!    the recovery page with a concise reason.
use super::{DynamicBatchState, ops};
use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::{Job, Printer},
    native_encoding_plan::{
        CandidateContext, DynamicPreviewSummary, PlannedRangeSegment, PoolDeviceSpec,
        PoolSheetRecord, encode_segment_sheets, plan_candidate_slice, plan_prefix_chunks,
        plan_range_distribution,
    },
    native_payload,
    native_pool::{NativeBatchMeta, StoredVariantMeta},
    native_pool_precut::{AGENT_PAYLOAD_LIMIT_ERROR, png_dims_list},
    scheduling::{self, SchedulingStrategy},
    scheduling_copies::{PageRange, insert_range, remove_range},
    scheduling_split::SplitSegment,
    store::batch::load_batch_variant_payload,
};
use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub(super) const REASSIGN_CONTRACT_CONFLICT_ERROR: &str = "自动改派与确认不符，请手动处理";

/// Pool-wide mechanical and physical-length bounds frozen at confirmation preview / enqueue time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in crate::store) struct ConfirmedDynamicBounds {
    pub cut_after: Vec<bool>,
    pub cut_after_uncertain: Vec<bool>,
    pub half_cut_after: Vec<Option<bool>>,
    pub half_cut_after_uncertain: Vec<bool>,
    pub pre_print_cut_before: Vec<bool>,
    pub pre_print_cut_uncertain: Vec<bool>,
    pub leading_pad_dots: Vec<u32>,
    #[serde(default)]
    pub leading_pad_mm: Vec<f64>,
    pub page_lengths_mm: Vec<f64>,
    pub total_length_mm: f64,
}

impl ConfirmedDynamicBounds {
    pub(super) fn from_summary(summary: &DynamicPreviewSummary) -> Self {
        Self {
            cut_after: summary.cut_after.clone(),
            cut_after_uncertain: summary.cut_after_uncertain.clone(),
            half_cut_after: summary.half_cut_after.clone(),
            half_cut_after_uncertain: summary.half_cut_after_uncertain.clone(),
            pre_print_cut_before: summary.pre_print_cut_before.clone(),
            pre_print_cut_uncertain: summary.pre_print_cut_uncertain.clone(),
            leading_pad_dots: summary.leading_pad_dots.clone(),
            leading_pad_mm: summary.leading_pad_mm.clone(),
            page_lengths_mm: summary.page_lengths_mm.clone(),
            total_length_mm: summary.total_length_mm,
        }
    }
}

/// One returned segment awaiting reassignment, preserving its confirmed per-sheet records and
/// original variant identity so cut boundaries are never blindly coalesced across segments.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in crate::store) struct PendingSegmentRecord {
    pub range: PageRange,
    pub origin_printer_id: String,
    pub origin_variant_id: String,
    #[serde(default)]
    pub sheets: Vec<PoolSheetRecord>,
}

pub(super) fn push_pending_segment(
    alloc: &mut DynamicBatchState,
    range: PageRange,
    origin_printer_id: String,
    origin_variant_id: String,
    sheets: Vec<PoolSheetRecord>,
) {
    if range.is_empty() {
        return;
    }
    insert_range(&mut alloc.unassigned_ranges, range);
    alloc
        .pending_segments
        .retain(|seg| seg.range.end < range.start || seg.range.start > range.end);
    alloc.pending_segments.push(PendingSegmentRecord {
        range,
        origin_printer_id,
        origin_variant_id,
        sheets,
    });
    alloc.pending_segments.sort_by_key(|seg| seg.range.start);
}

fn slice_pending(seg: &PendingSegmentRecord, start: usize, end: usize) -> PendingSegmentRecord {
    let offset = start - seg.range.start;
    let len = end - start + 1;
    let sheets = if seg.sheets.len() == seg.range.len() {
        seg.sheets[offset..offset + len].to_vec()
    } else {
        Vec::new()
    };
    PendingSegmentRecord {
        range: PageRange { start, end },
        origin_printer_id: seg.origin_printer_id.clone(),
        origin_variant_id: seg.origin_variant_id.clone(),
        sheets,
    }
}

pub(super) fn remove_pending_range(alloc: &mut DynamicBatchState, range: PageRange) {
    if range.is_empty() {
        return;
    }
    remove_range(&mut alloc.unassigned_ranges, range);
    let mut next = Vec::with_capacity(alloc.pending_segments.len());
    for seg in std::mem::take(&mut alloc.pending_segments) {
        if seg.range.end < range.start || seg.range.start > range.end {
            next.push(seg);
            continue;
        }
        if seg.range.start < range.start {
            next.push(slice_pending(&seg, seg.range.start, range.start - 1));
        }
        if seg.range.end > range.end {
            next.push(slice_pending(&seg, range.end + 1, seg.range.end));
        }
    }
    next.sort_by_key(|seg| seg.range.start);
    alloc.pending_segments = next;
}

pub(super) fn sheets_total_mm(sheets: &[PoolSheetRecord]) -> f64 {
    sheets.iter().map(|s| s.feed_length_mm).sum()
}

pub(super) fn sheets_match_records(
    actual: &[PoolSheetRecord],
    expected: &[PoolSheetRecord],
    require_same_pixels: bool,
) -> bool {
    actual.len() == expected.len()
        && actual.iter().zip(expected).all(|(a, b)| {
            a.cut_after == b.cut_after
                && a.half_cut_active == b.half_cut_active
                && a.pre_print_cut_before == b.pre_print_cut_before
                && a.leading_pad_dots == b.leading_pad_dots
                && (a.feed_length_mm - b.feed_length_mm).abs() <= 0.02
                && (!require_same_pixels || a.pixel_digest == b.pixel_digest)
        })
}

pub(super) fn sheets_satisfy_confirmed_bounds(
    range_start: usize,
    actual: &[PoolSheetRecord],
    bounds: &ConfirmedDynamicBounds,
    committed_and_reserved_mm: f64,
) -> bool {
    if range_start == 0 || range_start - 1 + actual.len() > bounds.cut_after.len() {
        return false;
    }
    let flag = |v: &[bool], i: usize| v.get(i).copied().unwrap_or(false);
    let mut seg_mm = 0.0_f64;
    for (offset, sheet) in actual.iter().enumerate() {
        let idx = range_start - 1 + offset;
        if !flag(&bounds.cut_after_uncertain, idx)
            && flag(&bounds.cut_after, idx) != sheet.cut_after
        {
            return false;
        }
        if !flag(&bounds.half_cut_after_uncertain, idx) && idx < bounds.half_cut_after.len() {
            let expected_half_active = !matches!(bounds.half_cut_after[idx], Some(false));
            if expected_half_active != sheet.half_cut_active {
                return false;
            }
        }
        if !flag(&bounds.pre_print_cut_uncertain, idx)
            && flag(&bounds.pre_print_cut_before, idx) != sheet.pre_print_cut_before
        {
            return false;
        }
        if let Some(&max_pad_mm) = bounds.leading_pad_mm.get(idx) {
            if sheet.leading_pad_mm > max_pad_mm + 0.02 {
                return false;
            }
        } else if let Some(&max_pad_dots) = bounds.leading_pad_dots.get(idx)
            && sheet.leading_pad_dots > max_pad_dots
        {
            return false;
        }
        if let Some(&max_len_mm) = bounds.page_lengths_mm.get(idx)
            && sheet.feed_length_mm > max_len_mm + 0.02
        {
            return false;
        }
        seg_mm += sheet.feed_length_mm;
    }
    committed_and_reserved_mm + seg_mm <= bounds.total_length_mm + 0.02
}

fn committed_live_length_mm(batch_jobs: &[Job], alloc: &DynamicBatchState) -> f64 {
    let mut total = 0.0_f64;
    for job in batch_jobs {
        if job.status == "canceled" {
            continue;
        }
        let returned_or_canceled = job
            .recovery()
            .and_then(|r| r.handled_action.as_deref())
            .is_some_and(|a| matches!(a, "returned" | "canceled"));
        if returned_or_canceled {
            continue;
        }
        if let Some(sheets) = alloc.job_sheet_records.get(&job.id) {
            total += sheets_total_mm(sheets);
        }
    }
    total
}

fn plan_single_device_segment(
    dev: &PoolDeviceSpec<'_>,
    range: PageRange,
    output_order: &[usize],
    total_pages: usize,
) -> Result<(PlannedRangeSegment, Vec<PoolSheetRecord>)> {
    let slice = &output_order[range.start - 1..range.end];
    let is_final = range.end == total_pages;
    let encoding = plan_candidate_slice(&dev.ctx, slice, range.start, is_final)?;
    let sheets = encode_segment_sheets(
        dev.ctx.printer,
        dev.ctx.variant_pages,
        dev.ctx.variant_dims,
        &encoding,
    )?;
    let planned = PlannedRangeSegment {
        segment: SplitSegment {
            segment_index: 0,
            printer_id: dev.printer_id.clone(),
            name: dev.name.clone(),
            variant_id: dev.variant_id.clone(),
            page_start: range.start,
            page_end: range.end,
            page_count: range.len(),
            queue_pages_before: dev.queue_pages,
            queue_pages_after: dev.queue_pages.saturating_add(range.len() as u64),
        },
        encoding,
    };
    Ok((planned, sheets))
}

fn try_record_preserving_split(
    pending: &PendingSegmentRecord,
    candidate_devices: &[PoolDeviceSpec<'_>],
    meta: &NativeBatchMeta,
    bounds: Option<&ConfirmedDynamicBounds>,
    committed_and_reserved_mm: f64,
    first_precheck_err: &mut Option<String>,
    saw_contract_conflict: &mut bool,
) -> Option<Vec<(PlannedRangeSegment, Vec<PoolSheetRecord>)>> {
    if candidate_devices.is_empty() || pending.sheets.len() != pending.range.len() {
        return None;
    }
    let planned_segments = match plan_range_distribution(
        pending.range,
        &meta.output_order,
        meta.source_pages,
        meta.total_pages,
        candidate_devices,
    ) {
        Ok(dist) => dist.segments,
        Err(err) => {
            let (prefix_segs, unplannable) = plan_prefix_chunks(
                pending.range,
                &meta.output_order,
                meta.source_pages,
                meta.total_pages,
                candidate_devices,
            );
            if let Some((_, reason)) = unplannable {
                if first_precheck_err.is_none() && reason != AGENT_PAYLOAD_LIMIT_ERROR {
                    *first_precheck_err = Some(reason);
                }
                return None;
            }
            if prefix_segs.is_empty() {
                let msg = err.to_string();
                if first_precheck_err.is_none() && msg != AGENT_PAYLOAD_LIMIT_ERROR {
                    *first_precheck_err = Some(msg);
                }
                return None;
            }
            prefix_segs
        }
    };
    if planned_segments.is_empty() {
        return None;
    }
    let mut encoded_pairs = Vec::with_capacity(planned_segments.len());
    let mut concat_sheets = Vec::with_capacity(pending.range.len());
    let mut all_same_variant = true;
    for planned in planned_segments {
        let dev = candidate_devices
            .iter()
            .find(|d| d.printer_id == planned.segment.printer_id)?;
        if dev.variant_id != pending.origin_variant_id {
            all_same_variant = false;
        }
        match encode_segment_sheets(
            dev.ctx.printer,
            dev.ctx.variant_pages,
            dev.ctx.variant_dims,
            &planned.encoding,
        ) {
            Ok(sheets) => {
                concat_sheets.extend(sheets.iter().cloned());
                encoded_pairs.push((planned, sheets));
            }
            Err(err) => {
                let msg = err.to_string();
                if first_precheck_err.is_none() && msg != AGENT_PAYLOAD_LIMIT_ERROR {
                    *first_precheck_err = Some(msg);
                }
                return None;
            }
        }
    }
    if !sheets_match_records(&concat_sheets, &pending.sheets, all_same_variant) {
        *saw_contract_conflict = true;
        return None;
    }
    if let Some(b) = bounds
        && !sheets_satisfy_confirmed_bounds(
            pending.range.start,
            &concat_sheets,
            b,
            committed_and_reserved_mm,
        )
    {
        *saw_contract_conflict = true;
        return None;
    }
    Some(encoded_pairs)
}

enum ReassignChoice {
    Planned(Vec<(PlannedRangeSegment, Vec<PoolSheetRecord>)>),
    Failed(String),
}

fn sort_devices_by_rank(devices: &mut [PoolDeviceSpec<'_>]) {
    devices.sort_by(|a, b| {
        scheduling::candidate_rank_key(
            a.queue_pages,
            a.queued_jobs,
            a.oldest_queued_at,
            &a.printer_id,
        )
        .cmp(&scheduling::candidate_rank_key(
            b.queue_pages,
            b.queued_jobs,
            b.oldest_queued_at,
            &b.printer_id,
        ))
    });
}

fn record_non_payload_err(slot: &mut Option<String>, msg: String) {
    if msg != AGENT_PAYLOAD_LIMIT_ERROR && slot.is_none() {
        *slot = Some(msg);
    }
}

fn choose_verified_reassignment(
    pending: &PendingSegmentRecord,
    devices: &mut [PoolDeviceSpec<'_>],
    meta: &NativeBatchMeta,
    bounds: Option<&ConfirmedDynamicBounds>,
    committed_and_reserved_mm: f64,
) -> ReassignChoice {
    let has_saved_sheets = pending.sheets.len() == pending.range.len();
    let mut first_non_payload_err: Option<String> = None;
    let mut saw_contract_conflict = false;

    // Pass 1: Whole-segment reassignment onto an eligible device whose encoded sheets match
    // the original segment's confirmed records sheet-for-sheet.
    if has_saved_sheets {
        for dev in devices.iter() {
            match plan_single_device_segment(
                dev,
                pending.range,
                &meta.output_order,
                meta.total_pages,
            ) {
                Ok((planned, sheets)) => {
                    let same_variant = dev.variant_id == pending.origin_variant_id;
                    if sheets_match_records(&sheets, &pending.sheets, same_variant)
                        && bounds.is_none_or(|b| {
                            sheets_satisfy_confirmed_bounds(
                                pending.range.start,
                                &sheets,
                                b,
                                committed_and_reserved_mm,
                            )
                        })
                    {
                        return ReassignChoice::Planned(vec![(planned, sheets)]);
                    }
                    saw_contract_conflict = true;
                }
                Err(err) => record_non_payload_err(&mut first_non_payload_err, err.to_string()),
            }
        }

        // Pass 2: Record-preserving re-split (same-variant pool first, then all eligible devices).
        let same_count = devices
            .iter()
            .filter(|d| d.variant_id == pending.origin_variant_id)
            .count();
        if same_count > 0 && same_count < devices.len() {
            // Stable-partition same-variant devices to the front, preserving rank order.
            devices.sort_by_key(|d| d.variant_id != pending.origin_variant_id);
            let split = try_record_preserving_split(
                pending,
                &devices[..same_count],
                meta,
                bounds,
                committed_and_reserved_mm,
                &mut first_non_payload_err,
                &mut saw_contract_conflict,
            );
            sort_devices_by_rank(devices);
            if let Some(split) = split {
                return ReassignChoice::Planned(split);
            }
        }
        if let Some(split) = try_record_preserving_split(
            pending,
            devices,
            meta,
            bounds,
            committed_and_reserved_mm,
            &mut first_non_payload_err,
            &mut saw_contract_conflict,
        ) {
            return ReassignChoice::Planned(split);
        }
    }

    // Pass 3: Cross-variant (`width_and_color`) whole-segment fallback within confirmed bounds.
    if meta.strategy == SchedulingStrategy::WidthAndColor
        && let Some(b) = bounds
    {
        for dev in devices.iter() {
            if has_saved_sheets && dev.variant_id == pending.origin_variant_id {
                continue;
            }
            match plan_single_device_segment(
                dev,
                pending.range,
                &meta.output_order,
                meta.total_pages,
            ) {
                Ok((planned, sheets)) => {
                    if sheets_satisfy_confirmed_bounds(
                        pending.range.start,
                        &sheets,
                        b,
                        committed_and_reserved_mm,
                    ) {
                        return ReassignChoice::Planned(vec![(planned, sheets)]);
                    }
                    saw_contract_conflict = true;
                }
                Err(err) => record_non_payload_err(&mut first_non_payload_err, err.to_string()),
            }
        }
    }

    // Legacy fallback ONLY for pre-existing DB rows created before `confirmed_bounds` existed.
    if !has_saved_sheets && bounds.is_none() {
        let (planned_segments, unplannable) = match plan_range_distribution(
            pending.range,
            &meta.output_order,
            meta.source_pages,
            meta.total_pages,
            devices,
        ) {
            Ok(dist) => (dist.segments, None),
            Err(_) => plan_prefix_chunks(
                pending.range,
                &meta.output_order,
                meta.source_pages,
                meta.total_pages,
                devices,
            ),
        };
        if unplannable.is_none() && !planned_segments.is_empty() {
            let mut pairs = Vec::with_capacity(planned_segments.len());
            let mut all_ok = true;
            for planned in planned_segments {
                if let Some(dev) = devices
                    .iter()
                    .find(|d| d.printer_id == planned.segment.printer_id)
                    && let Ok(sheets) = encode_segment_sheets(
                        dev.ctx.printer,
                        dev.ctx.variant_pages,
                        dev.ctx.variant_dims,
                        &planned.encoding,
                    )
                {
                    pairs.push((planned, sheets));
                } else {
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                return ReassignChoice::Planned(pairs);
            }
        }
        if let Some((_, reason)) = unplannable {
            return ReassignChoice::Failed(reason);
        }
    }

    // Pass 4: No safe reassignment exists — surface a concise recovery error.
    let reason = if saw_contract_conflict {
        REASSIGN_CONTRACT_CONFLICT_ERROR.to_owned()
    } else if let Some(msg) = first_non_payload_err {
        msg
    } else {
        REASSIGN_CONTRACT_CONFLICT_ERROR.to_owned()
    };
    ReassignChoice::Failed(reason)
}

fn build_pending_work_items(alloc: &DynamicBatchState) -> Vec<PendingSegmentRecord> {
    let mut items = alloc.pending_segments.clone();
    // Include any legacy `unassigned_ranges` not already represented in `pending_segments`.
    let mut covered = alloc.unassigned_ranges.clone();
    for seg in &items {
        remove_range(&mut covered, seg.range);
    }
    for range in covered {
        items.push(PendingSegmentRecord {
            range,
            origin_printer_id: alloc.reference_snapshot.id.clone(),
            origin_variant_id: scheduling::PRIMARY_VARIANT_ID.to_owned(),
            sheets: Vec::new(),
        });
    }
    items.sort_by_key(|seg| seg.range.start);
    items
}

/// Dispatches all pending unassigned segments of an active dynamic batch while enforcing
/// confirmation-preview per-sheet record invariance and tape-length upper bounds.
#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch_pending_segments_tx(
    tx: &Connection,
    batch_id: &str,
    idem: &str,
    fingerprint: &str,
    at: i64,
    eligible: &[&scheduling::Candidate],
    printers: &[Printer],
    batch_jobs: &[Job],
    capacity: Option<&PoolCapacitySnapshot>,
    meta: &mut NativeBatchMeta,
    alloc: &mut DynamicBatchState,
    state_dirty: &mut bool,
) -> Result<Vec<Job>> {
    type DynamicVariantCache = HashMap<String, (StoredVariantMeta, Vec<Vec<u8>>, Vec<(u32, u32)>)>;
    let mut variant_cache: DynamicVariantCache = HashMap::new();
    for cand in eligible {
        let vid = cand
            .variant_id
            .as_deref()
            .unwrap_or(scheduling::PRIMARY_VARIANT_ID);
        if !variant_cache.contains_key(vid)
            && let Some((v_meta, v_payload)) = load_batch_variant_payload(tx, batch_id, vid)?
        {
            let pages: Vec<Vec<u8>> = native_payload::unpack(&v_payload)?
                .into_iter()
                .map(|p| p.to_vec())
                .collect();
            let dims = png_dims_list(&pages)?;
            variant_cache.insert(vid.to_owned(), (v_meta, pages, dims));
        }
    }

    let mut devices: Vec<PoolDeviceSpec<'_>> = Vec::with_capacity(eligible.len());
    let mut fallback_err: Option<(String, String, String)> = None;
    for cand in eligible {
        let Some(printer) = printers.iter().find(|p| p.id == cand.printer_id) else {
            continue;
        };
        if !alloc
            .targets
            .iter()
            .any(|t| t.printer_id == cand.printer_id)
        {
            continue;
        }
        let vid = cand
            .variant_id
            .as_deref()
            .unwrap_or(scheduling::PRIMARY_VARIANT_ID);
        let Some((v_meta, v_pages, v_dims)) = variant_cache.get(vid) else {
            continue;
        };
        match CandidateContext::build(printer, v_pages, v_dims, &v_meta.settings, meta.strategy) {
            Ok(ctx) => devices.push(PoolDeviceSpec {
                printer_id: cand.printer_id.clone(),
                name: cand.name.clone(),
                variant_id: vid.to_owned(),
                queue_pages: cand.queue_pages,
                queued_jobs: cand.queued_jobs,
                oldest_queued_at: cand.oldest_queued_at,
                ctx,
            }),
            Err(err) => {
                if fallback_err.is_none() {
                    fallback_err = Some((cand.printer_id.clone(), vid.to_owned(), err.to_string()));
                }
            }
        }
    }

    if let Some(cap) = capacity {
        devices = cap.filter_parallel_devices(devices, |d| &d.printer_id);
    }

    let mut created = Vec::new();
    if devices.is_empty() {
        if let Some((pid, vid, reason)) = fallback_err
            && let Some(printer) = printers.iter().find(|p| p.id == pid)
            && let Some((v_meta, v_pages, _)) = variant_cache.get(&vid)
        {
            for bad_range in alloc.unassigned_ranges.clone() {
                created.extend(ops::record_failed_dynamic_range(
                    tx,
                    batch_id,
                    idem,
                    fingerprint,
                    at,
                    bad_range,
                    &reason,
                    printer,
                    &vid,
                    v_meta,
                    v_pages,
                    meta,
                    alloc,
                    state_dirty,
                )?);
            }
        }
        return Ok(created);
    }

    let work_items = build_pending_work_items(alloc);
    let mut committed_mm = committed_live_length_mm(batch_jobs, alloc);
    let item_reserved_mm: Vec<f64> = work_items
        .iter()
        .map(|item| sheets_total_mm(&item.sheets))
        .collect();
    let mut remaining_reserved_mm: f64 = item_reserved_mm.iter().sum();
    let bounds = alloc.confirmed_bounds.clone();

    for (idx, pending) in work_items.into_iter().enumerate() {
        let self_reserved = item_reserved_mm[idx];
        remaining_reserved_mm = (remaining_reserved_mm - self_reserved).max(0.0);
        if idx > 0 {
            sort_devices_by_rank(&mut devices);
        }

        match choose_verified_reassignment(
            &pending,
            &mut devices,
            meta,
            bounds.as_ref(),
            committed_mm + remaining_reserved_mm,
        ) {
            ReassignChoice::Planned(pairs) => {
                for (planned, sheets) in pairs {
                    let pid = planned.segment.printer_id.clone();
                    let vid = planned.segment.variant_id.clone();
                    let Some(printer) = printers.iter().find(|p| p.id == pid) else {
                        continue;
                    };
                    let Some((_, v_pages, _)) = variant_cache.get(&vid) else {
                        continue;
                    };
                    let seg_mm = sheets_total_mm(&sheets);
                    let inserted = ops::insert_planned_dynamic_segment(
                        tx,
                        batch_id,
                        idem,
                        fingerprint,
                        at,
                        &planned,
                        v_pages,
                        printer,
                        Some(sheets),
                        meta,
                        alloc,
                        state_dirty,
                    )?;
                    committed_mm += seg_mm;
                    if let Some(dev) = devices.iter_mut().find(|d| d.printer_id == pid) {
                        dev.queue_pages = dev
                            .queue_pages
                            .saturating_add(planned.segment.page_count as u64);
                        dev.queued_jobs = dev.queued_jobs.saturating_add(1);
                        dev.oldest_queued_at =
                            Some(dev.oldest_queued_at.map_or(at, |old| old.min(at)));
                    }
                    created.push(inserted);
                }
            }
            ReassignChoice::Failed(reason) => {
                committed_mm += self_reserved;
                if let Some(dev0) = devices.first()
                    && let Some(printer) = printers.iter().find(|p| p.id == dev0.printer_id)
                    && let Some((v_meta, v_pages, _)) = variant_cache.get(&dev0.variant_id)
                {
                    created.extend(ops::record_failed_dynamic_range(
                        tx,
                        batch_id,
                        idem,
                        fingerprint,
                        at,
                        pending.range,
                        &reason,
                        printer,
                        &dev0.variant_id,
                        v_meta,
                        v_pages,
                        meta,
                        alloc,
                        state_dirty,
                    )?);
                }
            }
        }
    }

    Ok(created)
}
