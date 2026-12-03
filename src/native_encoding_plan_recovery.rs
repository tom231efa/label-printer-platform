//! Multi-chunk manual recovery continuation planning.
//!
//! When a high-copy native job interrupts mid-set (collated) or mid-run (uncollated), the remaining
//! sequence cannot always be compacted into a single stored job within `MAX_SOURCE_PAGES` (100),
//! `MAX_SOURCE_BYTES` (20 MiB), or `copies_max` without skipping pages. This module decomposes
//! such non-single-chunk remainders into the minimum number of ordered, cut-phase-preserving
//! chunks — strictly without relaxing channel or codec byte budgets.
use super::{
    DeviceEncodingPlan, assemble_device_plan, attach_authoritative_records, channel_payload_limit,
    validate_channel_budget,
};
use crate::{
    model::Printer,
    models,
    native_dispatch::measure_compressed_size_table,
    native_payload::{MAX_SOURCE_BYTES, MAX_SOURCE_PAGES},
    native_pool::{epson_leading_blanks_if_needed, plan_resolved_with_budget},
    native_pool_precut::png_dims_list,
    print_profiles,
    print_settings::{CutMode, PrintSettings, continuation_cut_first_group},
    scheduling::{self, SchedulingStrategy},
    scheduling_split::plan_slice,
};
use anyhow::{Result, ensure};
use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub(crate) struct RecoveryChunkPlan {
    /// 0-based page offset within the recovery remainder slice.
    pub offset: usize,
    /// Number of output pages covered by this chunk (`== encoding.plan.order.len()`).
    pub page_count: usize,
    pub encoding: DeviceEncodingPlan,
}

#[allow(clippy::too_many_arguments)]
fn plan_single_recovery_chunk(
    target: &Printer,
    source_pages: &[Vec<u8>],
    dims: &[(u32, u32)],
    slice: &[usize],
    chunk_settings: &PrintSettings,
    strategy: SchedulingStrategy,
    is_retry: bool,
    copies_max: u16,
) -> Result<DeviceEncodingPlan> {
    let (indices, mat_copies, mut mat_settings) =
        plan_slice(source_pages, slice, copies_max).map(|(idx, c, collate)| {
            let mut s = chunk_settings.clone();
            s.reverse_order = false;
            s.collate = collate;
            (idx, c, s)
        })?;
    mat_settings = scheduling::candidate_settings(target, &mat_settings, strategy);
    if is_retry || strategy == SchedulingStrategy::ModelAndMedia {
        print_profiles::adapt_for_model(target, &mut mat_settings);
    }
    let (resolved, profile) = print_profiles::resolve(target, mat_settings)?;
    ensure!(
        mat_copies <= copies_max,
        "该机型单次最多打印 {copies_max} 份"
    );
    let seg_pages: Vec<Vec<u8>> = indices.iter().map(|&i| source_pages[i].clone()).collect();
    let seg_meta: Vec<(u32, u32, usize)> = indices
        .iter()
        .map(|&i| (dims[i].0, dims[i].1, source_pages[i].len()))
        .collect();
    let leading_blanks = epson_leading_blanks_if_needed(target, &seg_pages, &resolved)?;
    let mut planned = plan_resolved_with_budget(
        target,
        &seg_meta,
        mat_copies,
        resolved.clone(),
        profile,
        leading_blanks.as_deref(),
        channel_payload_limit(target),
        || measure_compressed_size_table(target, &seg_pages, &resolved),
    )?;
    let warnings = print_profiles::validate_media(target, &planned.settings)?;
    planned.warnings.extend(warnings);
    validate_channel_budget(target, planned.encoded_bytes)?;
    let seg_slices: Vec<&[u8]> = seg_pages.iter().map(Vec::as_slice).collect();
    attach_authoritative_records(target, &seg_slices, mat_copies, &mut planned)?;
    ensure!(
        planned.order.len() == slice.len(),
        "续打分段张数与剩余序列不一致"
    );
    Ok(assemble_device_plan(planned, indices, mat_copies))
}

fn is_cut_aligned_boundary(pos: usize, total: usize, cut_every_n: usize, first_cut: usize) -> bool {
    pos == total || (pos >= first_cut && (pos - first_cut).is_multiple_of(cut_every_n))
}

fn find_min_chunk_partition(
    source_pages: &[Vec<u8>],
    slice: &[usize],
    copies_max: u16,
    cut_alignment: Option<(usize, usize)>,
) -> Option<Vec<(usize, usize)>> {
    let total = slice.len();
    if total == 0 {
        return None;
    }
    let max_copies = usize::from(copies_max.min(1000)).max(1);
    let max_period = source_pages.len().clamp(1, MAX_SOURCE_PAGES);
    let is_valid_end = |pos: usize| -> bool {
        match cut_alignment {
            Some((n, first)) => is_cut_aligned_boundary(pos, total, n, first),
            None => true,
        }
    };

    let mut dist = vec![usize::MAX; total + 1];
    let mut parent: Vec<Option<usize>> = vec![None; total + 1];
    let mut queue = VecDeque::new();
    dist[0] = 0;
    queue.push_back(0usize);

    let try_push = |from: usize,
                    to: usize,
                    dist: &mut [usize],
                    parent: &mut [Option<usize>],
                    queue: &mut VecDeque<usize>| {
        if to <= from || to > total || dist[to] <= dist[from] + 1 {
            return;
        }
        if !is_valid_end(to) {
            return;
        }
        if plan_slice(source_pages, &slice[from..to], copies_max).is_ok() {
            dist[to] = dist[from] + 1;
            parent[to] = Some(from);
            queue.push_back(to);
        }
    };

    while let Some(i) = queue.pop_front() {
        if i == total {
            break;
        }
        // 1. Direct whole-tail jump (covers factor_uncollated & factor_collated tails at once).
        if dist[total] > dist[i] + 1 {
            try_push(i, total, &mut dist, &mut parent, &mut queue);
            if dist[total] == dist[i] + 1 {
                break;
            }
        }

        // 2. Maximal single-page uncollated run starting at `i`.
        let val = slice[i];
        let mut run_end = i + 1;
        while run_end < total && slice[run_end] == val && run_end - i < max_copies {
            run_end += 1;
        }
        if run_end > i + 1 {
            let mut cand = run_end;
            if let Some((n, first)) = cut_alignment {
                // Step back at most `n - 1` positions to the largest cut-aligned end in this run.
                let min_cand = (i + 1).max(run_end.saturating_sub(n));
                while cand > min_cand && !is_cut_aligned_boundary(cand, total, n, first) {
                    cand -= 1;
                }
            }
            try_push(i, cand, &mut dist, &mut parent, &mut queue);
        }

        // 3. Literal prefix jumps (bridges incomplete first set or EveryN run transitions, and
        //    on equal minimum chunk count naturally prefers "incomplete first set + full sets").
        let lit_limit = total.min(i + MAX_SOURCE_PAGES);
        let mut cum_bytes = 0usize;
        for j in (i + 1)..=lit_limit {
            cum_bytes = cum_bytes.saturating_add(source_pages[slice[j - 1]].len());
            if cum_bytes > MAX_SOURCE_BYTES {
                break;
            }
            if dist[j] <= dist[i] + 1 || !is_valid_end(j) {
                continue;
            }
            dist[j] = dist[i] + 1;
            parent[j] = Some(i);
            queue.push_back(j);
        }

        // 4. Maximal collated periodic runs starting at `i`.
        for period in 1..=max_period {
            if i + 2 * period > total || slice[i + period] != slice[i] {
                continue;
            }
            let block_bytes = slice[i..i + period].iter().fold(0usize, |acc, &idx| {
                acc.saturating_add(source_pages[idx].len())
            });
            if block_bytes > MAX_SOURCE_BYTES {
                break;
            }
            let max_reps = ((total - i) / period).min(max_copies);
            let mut reps = 1usize;
            while reps < max_reps
                && (0..period).all(|k| slice[i + reps * period + k] == slice[i + k])
            {
                reps += 1;
            }
            if reps < 2 {
                continue;
            }
            let mut best_reps = reps;
            if let Some((n, first)) = cut_alignment {
                while best_reps >= 2
                    && !is_cut_aligned_boundary(i + best_reps * period, total, n, first)
                {
                    best_reps -= 1;
                }
            }
            if best_reps >= 2 {
                try_push(
                    i,
                    i + best_reps * period,
                    &mut dist,
                    &mut parent,
                    &mut queue,
                );
            }
        }
    }

    if dist[total] == usize::MAX {
        return None;
    }
    let mut ranges = Vec::with_capacity(dist[total]);
    let mut cur = total;
    while cur > 0 {
        let prev = parent[cur]?;
        ranges.push((prev, cur));
        cur = prev;
    }
    ranges.reverse();
    Some(ranges)
}

fn decompose_recovery_slice(
    source_pages: &[Vec<u8>],
    slice: &[usize],
    effective_settings: &PrintSettings,
    copies_max: u16,
) -> Option<Vec<(usize, usize)>> {
    if effective_settings.cut_mode == CutMode::EveryN
        && let Some(n_u16) = effective_settings.cut_every_n
        && n_u16 >= 2
    {
        let n = usize::from(n_u16);
        let first = effective_settings
            .cut_first_group_n
            .filter(|&f| f >= 1 && f < n_u16)
            .map_or(n, usize::from);
        if let Some(aligned) =
            find_min_chunk_partition(source_pages, slice, copies_max, Some((n, first)))
        {
            return Some(aligned);
        }
    }
    find_min_chunk_partition(source_pages, slice, copies_max, None)
}

fn derive_chunk_settings(
    target: &Printer,
    base_settings: &PrintSettings,
    offset: usize,
    chunk_len: usize,
    is_final_chunk: bool,
    is_retry: bool,
) -> PrintSettings {
    let mut chunk_settings = base_settings.clone();
    chunk_settings.cut_first_group_n =
        if !is_retry || crate::models::supports_cut_first_group(&target.config.adapter) {
            continuation_cut_first_group(base_settings, &chunk_settings, offset + 1, offset + 1)
        } else {
            None
        };
    if !is_final_chunk
        && chunk_settings.cut_mode == CutMode::AfterJob
        && matches!(
            target.config.adapter.as_str(),
            models::ADAPTER_EPSON_LABELWORKS
                | models::ADAPTER_BROTHER_RASTER
                | models::ADAPTER_BROTHER_QL
                | models::ADAPTER_BROTHER_QL2
                | models::ADAPTER_BROTHER_TDRJ
        )
    {
        // Suppress intermediate job-end cuts on non-final AfterJob chunks so only the final
        // chunk cuts at the original job end.
        chunk_settings.cut_mode = CutMode::None;
        chunk_settings.cut_at_end = None;
        chunk_settings.pre_print_cut = None;
    }
    if !is_final_chunk
        && matches!(
            target.config.adapter.as_str(),
            models::ADAPTER_BROTHER_QL | models::ADAPTER_BROTHER_QL2
        )
    {
        // QL/QL2 hardware uses `cut_at_end` exclusively on the final page of each sub-job, even
        // when that page falls on an `EveryN` boundary; align non-final chunk tails to the exact
        // periodic cut boundary of the original job.
        match chunk_settings.cut_mode {
            CutMode::EachLabel => {
                chunk_settings.cut_at_end = Some(true);
            }
            CutMode::EveryN => {
                let n = usize::from(chunk_settings.cut_every_n.unwrap_or(1).max(1));
                let first = chunk_settings
                    .cut_first_group_n
                    .map(usize::from)
                    .unwrap_or(n);
                let end_is_cut = chunk_len >= first && (chunk_len - first).is_multiple_of(n);
                chunk_settings.cut_at_end = Some(end_is_cut);
            }
            _ => {}
        }
    }
    if !is_final_chunk && chunk_settings.chain_print {
        chunk_settings.chain_print = false;
        if chunk_settings.cut_mode == CutMode::None {
            chunk_settings.cut_mode = CutMode::AfterJob;
        }
    }
    chunk_settings
}

/// Plans a manual recovery continuation remainder (`slice`) into one or more ordered chunks using
/// the same single-source-of-truth encoding planner as preview and enqueue.
///
/// When `slice` already fits in a single stored job (`plan_slice` succeeds), this returns a single
/// chunk directly — never splitting to bypass channel or codec byte budgets (such as the 10 MB
/// agent limit). Only when:
/// - `slice` requires a leading short `EveryN` group on an adapter without native
///   `cut_first_group_n` support (QL / QL2 / TD-RJ / FBPL), or
/// - `slice` cannot be represented as one stored job (e.g. an incomplete first set followed by
///   100+ remaining collated copies, unequal uncollated runs, or `copies_max` smaller than the
///   run length),
///
/// it decomposes into the minimum number of cut-phase-preserving ordered chunks and validates
/// every chunk independently.
pub(crate) fn plan_recovery_continuation_chunks(
    target: &Printer,
    source_pages: &[Vec<u8>],
    slice: &[usize],
    cont_settings: &PrintSettings,
    strategy: SchedulingStrategy,
    is_retry: bool,
) -> Result<Vec<RecoveryChunkPlan>> {
    ensure!(!slice.is_empty(), "任务至少包含 1 张标签");
    for &idx in slice {
        ensure!(idx < source_pages.len(), "张号超出范围");
    }

    // Adapters whose wire EveryN command only takes a single uniform interval (Brother QL / QL2 /
    // TD-RJ / FBPL) preserve original cut phase by peeling off the leading short group `[0..first]`
    // as a dedicated ordered prefix chunk, followed by the phase-aligned tail `[first..]`.
    if cont_settings.cut_mode == CutMode::EveryN
        && !models::supports_cut_first_group(&target.config.adapter)
        && let Some(first) = cont_settings.cut_first_group_n
        && first >= 1
    {
        let first_len = usize::from(first);
        let mut stripped = cont_settings.clone();
        stripped.cut_first_group_n = None;
        if slice.len() >= first_len {
            let mut head_settings = stripped.clone();
            if first == 1 {
                head_settings.cut_mode = CutMode::EachLabel;
                head_settings.cut_every_n = None;
            } else {
                head_settings.cut_mode = CutMode::EveryN;
                head_settings.cut_every_n = Some(first);
            }
            if slice.len() > first_len && head_settings.cut_at_end == Some(false) {
                head_settings.cut_at_end = None;
            }
            let mut chunks = plan_recovery_continuation_chunks(
                target,
                source_pages,
                &slice[..first_len],
                &head_settings,
                strategy,
                is_retry,
            )?;
            if slice.len() > first_len {
                let tail_chunks = plan_recovery_continuation_chunks(
                    target,
                    source_pages,
                    &slice[first_len..],
                    &stripped,
                    strategy,
                    is_retry,
                )?;
                for mut tc in tail_chunks {
                    tc.offset += first_len;
                    chunks.push(tc);
                }
            }
            return Ok(chunks);
        }
        return plan_recovery_continuation_chunks(
            target,
            source_pages,
            slice,
            &stripped,
            strategy,
            is_retry,
        );
    }

    let copies_max = print_profiles::copies_max(target);
    let dims = png_dims_list(source_pages)?;

    // Fast path: when `slice` already fits in one job representation, preserve exact single-chunk
    // behavior so channel/codec budget rejections (e.g. > 10 MB on agent) are never bypassed.
    if plan_slice(source_pages, slice, copies_max).is_ok() {
        let encoding = plan_single_recovery_chunk(
            target,
            source_pages,
            &dims,
            slice,
            cont_settings,
            strategy,
            is_retry,
            copies_max,
        )?;
        return Ok(vec![RecoveryChunkPlan {
            offset: 0,
            page_count: slice.len(),
            encoding,
        }]);
    }

    let mut adapted_for_split = scheduling::candidate_settings(target, cont_settings, strategy);
    if is_retry || strategy == SchedulingStrategy::ModelAndMedia {
        print_profiles::adapt_for_model(target, &mut adapted_for_split);
    }

    let ranges = decompose_recovery_slice(source_pages, slice, &adapted_for_split, copies_max)
        .ok_or_else(|| anyhow::anyhow!("剩余任务无法拆分续打，请回编辑重新提交"))?;
    let total = slice.len();
    let mut chunks = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let mut chunk_settings = derive_chunk_settings(
            target,
            cont_settings,
            start,
            end - start,
            end == total,
            is_retry,
        );
        let encoding = if start > 0
            && chunk_settings.cut_mode == CutMode::AfterJob
            && target.config.adapter == models::ADAPTER_EPSON_LABELWORKS
            && chunk_settings.pre_print_cut != Some(false)
        {
            // Suppress Epson firmware pre-print leading-tape cut at the boundary after a
            // `CutMode::None` prefix chunk so no unwanted cut occurs between Chunk 1 and Chunk 2.
            let mut no_precut = chunk_settings.clone();
            no_precut.pre_print_cut = Some(false);
            match plan_single_recovery_chunk(
                target,
                source_pages,
                &dims,
                &slice[start..end],
                &no_precut,
                strategy,
                is_retry,
                copies_max,
            ) {
                Ok(enc) => enc,
                Err(_) => {
                    chunk_settings.pre_print_cut = cont_settings.pre_print_cut;
                    plan_single_recovery_chunk(
                        target,
                        source_pages,
                        &dims,
                        &slice[start..end],
                        &chunk_settings,
                        strategy,
                        is_retry,
                        copies_max,
                    )?
                }
            }
        } else {
            plan_single_recovery_chunk(
                target,
                source_pages,
                &dims,
                &slice[start..end],
                &chunk_settings,
                strategy,
                is_retry,
                copies_max,
            )?
        };
        chunks.push(RecoveryChunkPlan {
            offset: start,
            page_count: end - start,
            encoding,
        });
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_pages(count: usize) -> Vec<Vec<u8>> {
        (0..count).map(|i| vec![i as u8; 32]).collect()
    }

    #[test]
    fn collated_mid_set_201_pages_splits_into_two_chunks_for_each_label_and_cut_aligned_for_every_n()
     {
        let pages = dummy_pages(2);
        // Remaining 201 pages after printing page 1 of `[0, 1] * 101`: `[1, 0, 1, ..., 0, 1]`.
        let mut slice = vec![1usize];
        for _ in 0..100 {
            slice.push(0);
            slice.push(1);
        }
        assert_eq!(slice.len(), 201);

        let each = PrintSettings {
            cut_mode: CutMode::EachLabel,
            ..Default::default()
        };
        let ranges_each = decompose_recovery_slice(&pages, &slice, &each, 999).unwrap();
        assert_eq!(ranges_each, vec![(0, 1), (1, 201)]);

        // EveryN=3, first_cut=2 (original EveryN=3, confirmed 1 page -> cut at offsets 2, 5, ..., 200, 201)
        let every3 = PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(3),
            cut_first_group_n: Some(2),
            ..Default::default()
        };
        let ranges_every3 = decompose_recovery_slice(&pages, &slice, &every3, 999).unwrap();
        // Leading 5 pages `[1,0,1,0,1]` (2 + 3 = cut-aligned) + remaining 98 full sets `[0,1]*98`!
        assert_eq!(ranges_every3, vec![(0, 5), (5, 201)]);
        for &(s, e) in &ranges_every3 {
            assert!(is_cut_aligned_boundary(e, slice.len(), 3, 2));
            assert!(plan_slice(&pages, &slice[s..e], 999).is_ok());
        }
    }

    #[test]
    fn uncollated_mid_run_403_pages_splits_cleanly_and_preserves_every_n_boundaries() {
        let pages = dummy_pages(2);
        let mut slice = vec![0usize; 201];
        slice.extend(std::iter::repeat_n(1usize, 202));
        assert_eq!(slice.len(), 403);

        let each = PrintSettings {
            cut_mode: CutMode::EachLabel,
            ..Default::default()
        };
        let ranges_each = decompose_recovery_slice(&pages, &slice, &each, 999).unwrap();
        assert_eq!(ranges_each, vec![(0, 201), (201, 403)]);

        let every3 = PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(3),
            cut_first_group_n: Some(2),
            ..Default::default()
        };
        let ranges_every3 = decompose_recovery_slice(&pages, &slice, &every3, 999).unwrap();
        assert_eq!(ranges_every3, vec![(0, 200), (200, 203), (203, 403)]);
        for &(s, e) in &ranges_every3 {
            assert!(is_cut_aligned_boundary(e, slice.len(), 3, 2));
            assert!(plan_slice(&pages, &slice[s..e], 999).is_ok());
        }
    }

    #[test]
    fn copies_max_bound_splits_single_page_run_into_minimal_chunks() {
        let pages = dummy_pages(1);
        let slice = vec![0usize; 201];
        let each = PrintSettings {
            cut_mode: CutMode::EachLabel,
            ..Default::default()
        };
        // With copies_max=99, 201 = 3 * 67 compacts into a single chunk.
        let compact = decompose_recovery_slice(&pages, &slice, &each, 99).unwrap();
        assert_eq!(compact, vec![(0, 201)]);
        // With copies_max=1 (no repetition possible), 201 > MAX_SOURCE_PAGES(100) splits into 3 chunks.
        let ranges = decompose_recovery_slice(&pages, &slice, &each, 1).unwrap();
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges.first().unwrap().0, 0);
        assert_eq!(ranges.last().unwrap().1, 201);
        for w in ranges.windows(2) {
            assert_eq!(w[0].1, w[1].0);
        }
        for &(s, e) in &ranges {
            assert!(plan_slice(&pages, &slice[s..e], 1).is_ok());
        }
    }
}
