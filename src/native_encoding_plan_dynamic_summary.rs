//! Budget-feasible partition DP and exact dynamic preview aggregation (full cut, half cut,
//! pre-print cut, leading blank pad, and physical tape length) computed directly from actual
//! per-segment encoded sheet records — with zero global-index phase guessing.
use super::{
    DynamicPreviewSummary, DynamicVariantSummary, PlannedRangeSegment, PoolDeviceSpec,
    channel_payload_limit, epson_continuous_precut_info, plan_candidate_slice,
    sheets::{PoolSheetRecord, encode_segment_sheets, sheets_from_device_plan},
};
use crate::{
    native_encoding_plan::DeviceEncodingPlan, native_payload, print_profiles,
    print_settings::PrintSettings, scheduling, scheduling_copies::compute_split_alignment,
};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Upper bound on total unique-page decodes across DP representative segments for running the
/// full protocol wire encoder on every single DP segment (all `initial_segments` and
/// `greedy_by_class` segments are always wire-encoded unconditionally).
const FULL_ENCODE_DP_WORK_BUDGET: usize = 256;

struct DeviceClass<'a> {
    dev: &'a PoolDeviceSpec<'a>,
    resolved: PrintSettings,
    profile: print_profiles::PrintProfile,
    /// Per 0-based `start`, feasible non-final ends (`start < e < total`).
    non_final_ends: Vec<Vec<usize>>,
    /// Per 0-based `start`, whether final segment `[start..total)` is feasible.
    final_ok: Vec<bool>,
}

fn device_class_key(
    dev: &PoolDeviceSpec<'_>,
    resolved: &PrintSettings,
    profile: &print_profiles::PrintProfile,
) -> String {
    let channel = channel_payload_limit(dev.ctx.printer).unwrap_or(0);
    let epson_key = epson_continuous_precut_info(dev, resolved)
        .map(|(h, m, b)| format!("{h}:{m}:{b:?}"))
        .unwrap_or_default();
    let media_sig = print_profiles::media_signature(dev.ctx.printer)
        .ok()
        .flatten()
        .unwrap_or_default();
    let brother_init = dev.ctx.printer.capabilities["can_switch_mode_for_print"] == true;
    let profile_json = serde_json::to_string(profile).unwrap_or_default();
    let settings_json = serde_json::to_string(resolved).unwrap_or_default();
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        dev.ctx.printer.config.adapter,
        dev.ctx.printer.config.model,
        scheduling::profile_key(profile),
        media_sig,
        brother_init,
        channel,
        dev.variant_id,
        profile_json,
        settings_json,
        epson_key
    )
}

fn binary_search_max_feasible(
    dev: &PoolDeviceSpec<'_>,
    order: &[usize],
    start: usize,
    cands: &[usize],
    hint_len: Option<usize>,
) -> Option<usize> {
    if cands.is_empty() {
        return None;
    }
    let try_idx = |idx: usize| -> bool {
        let len = cands[idx];
        plan_candidate_slice(&dev.ctx, &order[start..start + len], start + 1, false).is_ok()
    };

    let last = cands.len() - 1;
    if try_idx(last) {
        return Some(last);
    }

    if let Some(hint) = hint_len
        && let Ok(idx) = cands.binary_search(&hint)
        && try_idx(idx)
        && (idx + 1 >= cands.len() || !try_idx(idx + 1))
    {
        return Some(idx);
    }

    if !try_idx(0) {
        return None;
    }
    let mut lo = 0usize;
    let mut hi = last;
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if try_idx(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(lo)
}

fn compute_non_final_ends_for_start(
    dev: &PoolDeviceSpec<'_>,
    resolved: &PrintSettings,
    order: &[usize],
    source_pages: usize,
    start: usize,
    hint_len: Option<usize>,
) -> Vec<usize> {
    let total = order.len();
    let rem = total - start;
    if rem <= 1 {
        return Vec::new();
    }
    let alignment = compute_split_alignment(source_pages, &dev.ctx.base_settings, start + 1);
    let cands = alignment.non_final_lengths(rem);
    if cands.is_empty() {
        return Vec::new();
    }
    let is_uncollated_multi = !resolved.collate && source_pages >= 2;
    if !is_uncollated_multi {
        return match binary_search_max_feasible(dev, order, start, &cands, hint_len) {
            Some(max_idx) => cands[..=max_idx].iter().map(|&len| start + len).collect(),
            None => Vec::new(),
        };
    }

    let first_page = order[start];
    let mut run_end = start + 1;
    while run_end < total && order[run_end] == first_page {
        run_end += 1;
    }
    let in_run_limit = run_end - start;
    let in_run_split = cands.partition_point(|&len| len <= in_run_limit);
    let mut ends = Vec::new();
    if let Some(max_idx) =
        binary_search_max_feasible(dev, order, start, &cands[..in_run_split], None)
    {
        ends.extend(cands[..=max_idx].iter().map(|&len| start + len));
    }

    let rest = &cands[in_run_split..];
    let short_split = rest.partition_point(|&len| len <= native_payload::MAX_SOURCE_PAGES);
    if let Some(max_idx) = binary_search_max_feasible(dev, order, start, &rest[..short_split], None)
    {
        ends.extend(rest[..=max_idx].iter().map(|&len| start + len));
    }

    let is_run_start = start == 0 || order[start] != order[start - 1];
    if is_run_start {
        for &len in &rest[short_split..] {
            let end = start + len;
            let is_run_end = end < total && order[end] != order[end - 1];
            if is_run_end
                && plan_candidate_slice(&dev.ctx, &order[start..end], start + 1, false).is_ok()
            {
                ends.push(end);
            }
        }
    }
    ends
}

fn greedy_prefix_segments(
    dev: &PoolDeviceSpec<'_>,
    resolved: &PrintSettings,
    order: &[usize],
    source_pages: usize,
) -> Vec<(usize, usize)> {
    let total = order.len();
    let mut segs = Vec::new();
    let mut cursor = 0usize;
    while cursor < total {
        if plan_candidate_slice(&dev.ctx, &order[cursor..total], cursor + 1, true).is_ok() {
            segs.push((cursor, total));
            return segs;
        }
        let ends =
            compute_non_final_ends_for_start(dev, resolved, order, source_pages, cursor, None);
        let Some(&best_end) = ends.last() else {
            return Vec::new();
        };
        segs.push((cursor, best_end));
        cursor = best_end;
    }
    segs
}

/// Intersection/union accumulator over per-sheet records observed across feasible segments.
struct SheetSummaryAccumulator {
    target_feed_dpi: u32,
    covered: Vec<bool>,
    can_cut_true: Vec<bool>,
    can_cut_false: Vec<bool>,
    can_half_true: Vec<bool>,
    can_half_false: Vec<bool>,
    any_half_explicit_true: Vec<bool>,
    can_precut_true: Vec<bool>,
    can_precut_false: Vec<bool>,
    max_pad_dots: Vec<u32>,
    max_pad_mm: Vec<f64>,
    min_pad_mm: Vec<f64>,
    max_len_mm: Vec<f64>,
    min_len_mm: Vec<f64>,
}

impl SheetSummaryAccumulator {
    fn new(total: usize, target_feed_dpi: u32) -> Self {
        Self {
            target_feed_dpi: target_feed_dpi.max(1),
            covered: vec![false; total],
            can_cut_true: vec![false; total],
            can_cut_false: vec![false; total],
            can_half_true: vec![false; total],
            can_half_false: vec![false; total],
            any_half_explicit_true: vec![false; total],
            can_precut_true: vec![false; total],
            can_precut_false: vec![false; total],
            max_pad_dots: vec![0; total],
            max_pad_mm: vec![0.0; total],
            min_pad_mm: vec![f64::INFINITY; total],
            max_len_mm: vec![0.0; total],
            min_len_mm: vec![f64::INFINITY; total],
        }
    }

    fn record_segment(&mut self, start: usize, sheets: &[PoolSheetRecord], sheet_feed_dpi: u32) {
        let feed_dpi = sheet_feed_dpi.max(1);
        for (offset, sheet) in sheets.iter().enumerate() {
            let pos = start + offset;
            if pos >= self.covered.len() {
                break;
            }
            self.covered[pos] = true;
            if sheet.cut_after {
                self.can_cut_true[pos] = true;
            } else {
                self.can_cut_false[pos] = true;
            }
            if sheet.half_cut_active {
                self.can_half_true[pos] = true;
                if sheet.half_cut_after == Some(true) {
                    self.any_half_explicit_true[pos] = true;
                }
            } else {
                self.can_half_false[pos] = true;
            }
            if sheet.pre_print_cut_before {
                self.can_precut_true[pos] = true;
            } else {
                self.can_precut_false[pos] = true;
            }
            if sheet.leading_pad_mm > self.max_pad_mm[pos]
                || ((sheet.leading_pad_mm - self.max_pad_mm[pos]).abs() < 1e-9
                    && sheet.leading_pad_dots > self.max_pad_dots[pos])
            {
                self.max_pad_mm[pos] = sheet.leading_pad_mm;
                self.max_pad_dots[pos] = if feed_dpi == self.target_feed_dpi {
                    sheet.leading_pad_dots
                } else {
                    (sheet.leading_pad_mm * f64::from(self.target_feed_dpi) / 25.4).round() as u32
                };
            }
            if sheet.leading_pad_mm < self.min_pad_mm[pos] {
                self.min_pad_mm[pos] = sheet.leading_pad_mm;
            }
            if sheet.feed_length_mm > self.max_len_mm[pos] {
                self.max_len_mm[pos] = sheet.feed_length_mm;
            }
            if sheet.feed_length_mm < self.min_len_mm[pos] {
                self.min_len_mm[pos] = sheet.feed_length_mm;
            }
        }
    }

    fn finish(self, fallback: Option<&DynamicVariantSummary>) -> DynamicVariantSummary {
        let total = self.covered.len();
        let mut cut_after = vec![false; total];
        let mut cut_after_uncertain = vec![false; total];
        let mut half_cut_after = vec![Some(false); total];
        let mut half_cut_after_uncertain = vec![false; total];
        let mut pre_print_cut_before = vec![false; total];
        let mut pre_print_cut_uncertain = vec![false; total];
        let mut leading_pad_dots = self.max_pad_dots;
        let mut leading_pad_mm = self.max_pad_mm;
        let mut page_lengths_mm = self.max_len_mm;
        let mut any_pad_uncertain = false;
        let mut any_precut_uncertain = false;
        let mut any_len_uncertain = false;

        for pos in 0..total {
            if !self.covered[pos] {
                if let Some(fb) = fallback {
                    cut_after[pos] = fb.cut_after[pos];
                    cut_after_uncertain[pos] = fb.cut_after_uncertain[pos];
                    half_cut_after[pos] = fb.half_cut_after[pos];
                    half_cut_after_uncertain[pos] = fb.half_cut_after_uncertain[pos];
                    pre_print_cut_before[pos] = fb.pre_print_cut_before[pos];
                    pre_print_cut_uncertain[pos] = fb.pre_print_cut_uncertain[pos];
                    leading_pad_dots[pos] = fb.leading_pad_dots[pos];
                    leading_pad_mm[pos] = fb.leading_pad_mm[pos];
                    page_lengths_mm[pos] = fb.page_lengths_mm[pos];
                }
                continue;
            }
            let cut_unc = self.can_cut_true[pos] && self.can_cut_false[pos];
            cut_after_uncertain[pos] = cut_unc;
            cut_after[pos] = !cut_unc && self.can_cut_true[pos];

            let half_unc = self.can_half_true[pos] && self.can_half_false[pos];
            half_cut_after_uncertain[pos] = half_unc;
            half_cut_after[pos] = if half_unc {
                Some(false)
            } else if self.can_half_true[pos] {
                if self.any_half_explicit_true[pos] {
                    Some(true)
                } else {
                    None
                }
            } else {
                Some(false)
            };

            let precut_unc = self.can_precut_true[pos] && self.can_precut_false[pos];
            pre_print_cut_uncertain[pos] = precut_unc;
            pre_print_cut_before[pos] = !precut_unc && self.can_precut_true[pos];
            if precut_unc {
                any_precut_uncertain = true;
            }

            let min_p = if self.min_pad_mm[pos].is_finite() {
                self.min_pad_mm[pos]
            } else {
                0.0
            };
            if (leading_pad_mm[pos] - min_p).abs() > 1e-6 {
                any_pad_uncertain = true;
            }
            let min_l = if self.min_len_mm[pos].is_finite() {
                self.min_len_mm[pos]
            } else {
                page_lengths_mm[pos]
            };
            if (page_lengths_mm[pos] - min_l).abs() > 1e-6 {
                any_len_uncertain = true;
            }
        }

        let total_length_mm = page_lengths_mm.iter().sum();
        DynamicVariantSummary {
            leading_pad_dots,
            leading_pad_mm,
            pre_print_cut_before,
            pre_print_cut_uncertain,
            pre_print_cut_estimated: any_pad_uncertain || any_precut_uncertain,
            page_lengths_mm,
            total_length_mm,
            length_estimated: any_len_uncertain,
            cut_after,
            cut_after_uncertain,
            half_cut_after,
            half_cut_after_uncertain,
        }
    }
}

/// Computes the exact dynamic preview summary (both pool-wide and per-variant for model tabs) by
/// taking the intersection (definite) and union-minus-intersection (uncertain) of actual per-sheet
/// records across ALL budget-feasible allocations over the surviving candidate devices.
pub(super) fn compute_dynamic_preview_summary(
    devices: &[PoolDeviceSpec<'_>],
    order: &[usize],
    source_pages: usize,
    primary_feed_dpi: u32,
    initial_segments: &[PlannedRangeSegment],
) -> Result<DynamicPreviewSummary> {
    let total = order.len();
    if total == 0 || devices.is_empty() {
        return Ok(DynamicPreviewSummary {
            leading_pad_dots: Vec::new(),
            leading_pad_mm: Vec::new(),
            pre_print_cut_before: Vec::new(),
            pre_print_cut_uncertain: Vec::new(),
            pre_print_cut_estimated: false,
            page_lengths_mm: Vec::new(),
            total_length_mm: 0.0,
            length_estimated: false,
            cut_after: Vec::new(),
            cut_after_uncertain: Vec::new(),
            half_cut_after: Vec::new(),
            half_cut_after_uncertain: Vec::new(),
            by_variant: BTreeMap::new(),
        });
    }

    let mut class_idx_by_key: HashMap<String, usize> = HashMap::new();
    let mut class_idx_by_printer: HashMap<String, usize> = HashMap::new();
    let mut classes = Vec::new();
    for dev in devices {
        let (resolved, profile) =
            print_profiles::resolve(dev.ctx.printer, dev.ctx.base_settings.clone())
                .map_err(|e| super::precheck_err(e.to_string()))?;
        let key = device_class_key(dev, &resolved, &profile);
        let ci = if let Some(&existing) = class_idx_by_key.get(&key) {
            existing
        } else {
            let idx = classes.len();
            class_idx_by_key.insert(key, idx);
            classes.push(DeviceClass {
                dev,
                resolved,
                profile,
                non_final_ends: vec![Vec::new(); total],
                final_ok: vec![false; total],
            });
            idx
        };
        class_idx_by_printer.insert(dev.printer_id.clone(), ci);
    }

    let mut greedy_by_class: Vec<Vec<(usize, usize)>> = Vec::with_capacity(classes.len());
    let mut min_greedy_chunks = usize::MAX;
    for class in &classes {
        let segs = greedy_prefix_segments(class.dev, &class.resolved, order, source_pages);
        if !segs.is_empty() && segs.len() < min_greedy_chunks {
            min_greedy_chunks = segs.len();
        }
        greedy_by_class.push(segs);
    }
    let dp_cap = if min_greedy_chunks < usize::MAX {
        devices
            .len()
            .max(min_greedy_chunks)
            .max(initial_segments.len())
    } else {
        devices.len().max(initial_segments.len())
    };

    // Forward DP: minimum feasible segments to cover `order[0..pos]`.
    let mut min_fwd = vec![usize::MAX; total + 1];
    min_fwd[0] = 0;
    let mut prev_hints: Vec<Option<usize>> = vec![None; classes.len()];
    for start in 0..total {
        let cur = min_fwd[start];
        if cur >= dp_cap {
            continue;
        }
        let next_cost = cur + 1;
        for (ci, class) in classes.iter_mut().enumerate() {
            if plan_candidate_slice(&class.dev.ctx, &order[start..total], start + 1, true).is_ok() {
                class.final_ok[start] = true;
                if next_cost < min_fwd[total] {
                    min_fwd[total] = next_cost;
                }
            }
            if next_cost < dp_cap {
                let ends = compute_non_final_ends_for_start(
                    class.dev,
                    &class.resolved,
                    order,
                    source_pages,
                    start,
                    prev_hints[ci],
                );
                prev_hints[ci] = ends.last().map(|&e| e - start);
                for &end in &ends {
                    if next_cost < min_fwd[end] {
                        min_fwd[end] = next_cost;
                    }
                }
                class.non_final_ends[start] = ends;
            }
        }
    }

    let max_chunks = if min_fwd[total] < usize::MAX {
        devices
            .len()
            .max(min_fwd[total])
            .max(initial_segments.len())
    } else {
        dp_cap
    };

    // Backward DP: minimum feasible segments to cover `order[pos..total]`.
    let mut min_bwd = vec![usize::MAX; total + 1];
    min_bwd[total] = 0;
    for start in (0..total).rev() {
        if min_fwd[start] >= max_chunks {
            continue;
        }
        let mut best = usize::MAX;
        for class in &classes {
            if class.final_ok[start] {
                best = 1;
                break;
            }
            for &end in &class.non_final_ends[start] {
                let rem = min_bwd[end];
                if rem < usize::MAX && rem + 1 < best {
                    best = rem + 1;
                }
            }
        }
        min_bwd[start] = best;
    }

    // Collect pre-planned initial segments keyed by `(class_idx, start, end)`.
    let mut initial_plans: HashMap<(usize, usize, usize), &DeviceEncodingPlan> = HashMap::new();
    let mut mandatory_encode: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
    for planned in initial_segments {
        let Some(&ci) = class_idx_by_printer.get(&planned.segment.printer_id) else {
            continue;
        };
        let s = planned.segment.page_start.saturating_sub(1);
        let e = planned.segment.page_end.min(total);
        if s < e {
            initial_plans.insert((ci, s, e), &planned.encoding);
            mandatory_encode.insert((ci, s, e));
        }
    }
    for (ci, segs) in greedy_by_class.iter().enumerate() {
        for &(s, e) in segs {
            if s < e && e <= total {
                mandatory_encode.insert((ci, s, e));
            }
        }
    }

    // Collect the exact set of representative active feasible segments `(s, e)` per class:
    // - every active final segment `(s, total)`
    // - for every `s` with active non-final edges, the longest active non-final segment `(s, E_max)`
    //   (which covers all interior pages `s..E_max-1` with exact local phase from `s`)
    // - for every active non-final end `e` not already an `E_max`, one active segment `(s_rep, e)`
    //   so its end-of-segment cut/half-cut/feed behavior at `e - 1` is observed directly
    // - plus every initial and single-device greedy fallback segment.
    let mut eval_segs_by_class: Vec<BTreeSet<(usize, usize)>> =
        vec![BTreeSet::new(); classes.len()];
    for (ci, class) in classes.iter().enumerate() {
        let segs = &mut eval_segs_by_class[ci];
        let mut end_covered = vec![false; total + 1];
        let mut rep_start_for_end: Vec<Option<usize>> = vec![None; total + 1];

        for start in 0..total {
            let fwd = min_fwd[start];
            if fwd >= max_chunks {
                continue;
            }
            if class.final_ok[start] && fwd < max_chunks {
                segs.insert((start, total));
            }
            let mut max_end: Option<usize> = None;
            for &end in &class.non_final_ends[start] {
                let bwd = min_bwd[end];
                if bwd < usize::MAX && fwd + 1 + bwd <= max_chunks {
                    if max_end.is_none_or(|prev| end > prev) {
                        max_end = Some(end);
                    }
                    // Prefer the shortest segment ending at `end` (largest `start`) as representative.
                    rep_start_for_end[end] = Some(start);
                }
            }
            if let Some(e_max) = max_end {
                segs.insert((start, e_max));
                end_covered[e_max] = true;
            }
        }
        for end in 1..total {
            if !end_covered[end]
                && let Some(s_rep) = rep_start_for_end[end]
            {
                segs.insert((s_rep, end));
            }
        }
        for &(s, e) in &greedy_by_class[ci] {
            if s < e && e <= total {
                segs.insert((s, e));
            }
        }
    }
    for &(ci, s, e) in &mandatory_encode {
        eval_segs_by_class[ci].insert((s, e));
    }

    let total_page_work: usize = eval_segs_by_class
        .iter()
        .flat_map(|set| set.iter())
        .map(|&(s, e)| e - s)
        .sum();
    let full_encode_all = total_page_work <= FULL_ENCODE_DP_WORK_BUDGET;

    let mut pool_acc = SheetSummaryAccumulator::new(total, primary_feed_dpi);
    let mut variant_accs: BTreeMap<String, SheetSummaryAccumulator> = BTreeMap::new();
    for class in &classes {
        variant_accs
            .entry(class.dev.variant_id.clone())
            .or_insert_with(|| SheetSummaryAccumulator::new(total, class.profile.feed_dpi));
    }

    for (ci, class) in classes.iter().enumerate() {
        let feed_dpi = class.profile.feed_dpi;
        let variant_id = class.dev.variant_id.as_str();
        for &(s, e) in &eval_segs_by_class[ci] {
            let owned_enc;
            let enc: &DeviceEncodingPlan = if let Some(&pre) = initial_plans.get(&(ci, s, e)) {
                pre
            } else {
                owned_enc = plan_candidate_slice(&class.dev.ctx, &order[s..e], s + 1, e == total)?;
                &owned_enc
            };
            let sheets: Vec<PoolSheetRecord> =
                if full_encode_all || mandatory_encode.contains(&(ci, s, e)) {
                    encode_segment_sheets(
                        class.dev.ctx.printer,
                        class.dev.ctx.variant_pages,
                        class.dev.ctx.variant_dims,
                        enc,
                    )?
                } else {
                    sheets_from_device_plan(class.dev.ctx.printer, class.dev.ctx.variant_pages, enc)
                };
            pool_acc.record_segment(s, &sheets, feed_dpi);
            if let Some(v_acc) = variant_accs.get_mut(variant_id) {
                v_acc.record_segment(s, &sheets, feed_dpi);
            }
        }
    }

    let pool_summary = pool_acc.finish(None);
    let mut by_variant = BTreeMap::new();
    for (vid, acc) in variant_accs {
        by_variant.insert(vid, acc.finish(Some(&pool_summary)));
    }

    Ok(DynamicPreviewSummary {
        leading_pad_dots: pool_summary.leading_pad_dots,
        leading_pad_mm: pool_summary.leading_pad_mm,
        pre_print_cut_before: pool_summary.pre_print_cut_before,
        pre_print_cut_uncertain: pool_summary.pre_print_cut_uncertain,
        pre_print_cut_estimated: pool_summary.pre_print_cut_estimated,
        page_lengths_mm: pool_summary.page_lengths_mm,
        total_length_mm: pool_summary.total_length_mm,
        length_estimated: pool_summary.length_estimated,
        cut_after: pool_summary.cut_after,
        cut_after_uncertain: pool_summary.cut_after_uncertain,
        half_cut_after: pool_summary.half_cut_after,
        half_cut_after_uncertain: pool_summary.half_cut_after_uncertain,
        by_variant,
    })
}
