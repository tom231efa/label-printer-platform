//! Load-balanced contiguous page splitting and slice materialization for multi-device batches.
use crate::{
    native_payload::{MAX_SOURCE_BYTES, MAX_SOURCE_PAGES},
    print_settings::{CutMode, PrintSettings},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// One contiguous page range assigned to a device in a split batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitSegment {
    pub segment_index: usize,
    pub printer_id: String,
    pub name: String,
    pub variant_id: String,
    /// 1-based inclusive start page in the global output sequence.
    pub page_start: usize,
    /// 1-based inclusive end page in the global output sequence.
    pub page_end: usize,
    pub page_count: usize,
    pub queue_pages_before: u64,
    pub queue_pages_after: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitPlan {
    pub total_pages: usize,
    pub split_active: bool,
    pub segments: Vec<SplitSegment>,
}

/// Effective periodic-cut group size for split boundary alignment.
/// Returns `n` when `cut_mode == CutMode::EveryN` with `n > 1`, otherwise `1`.
pub fn cut_group_size(settings: &PrintSettings) -> usize {
    if settings.cut_mode == CutMode::EveryN {
        settings.cut_every_n.map_or(1, usize::from).max(1)
    } else {
        1
    }
}

/// Optional leading short group size (`1 <= F < cut_every_n`) for segment 0 of a split batch.
pub fn cut_first_group_size(settings: &PrintSettings) -> Option<usize> {
    if settings.cut_mode == CutMode::EveryN {
        let n = settings.cut_every_n.map(usize::from)?;
        settings
            .cut_first_group_n
            .map(usize::from)
            .filter(|&f| f >= 1 && f < n)
    } else {
        None
    }
}

/// Derives per-segment settings for a split batch.
///
/// Only the final segment (which prints the batch's last page) retains "do not cut at the end"
/// (`chain_print`, supported on Brother); every earlier segment ends with a normal cut so its
/// labels are delivered instead of remaining held in the printer. When `CutMode::None` was paired
/// with `chain_print` (Brother half-cut + chain or no-cut + chain), clearing `chain_print`
/// promotes `cut_mode` to `CutMode::AfterJob` so the segment finishes with an end-of-job cut
/// rather than falling into `special_tape_no_cut`.
pub fn segment_settings_for_split(base: &PrintSettings, is_final_segment: bool) -> PrintSettings {
    derive_segment_settings(base, 1, is_final_segment)
}

/// Derives per-segment settings for a segment starting at 1-based global `page_start`.
///
/// Segment 0 (`page_start == 1`) retains `base.cut_first_group_n`; every subsequent split
/// segment (`page_start > 1`) starts right after the preceding segment's final cut on a fresh
/// device cut group, so `cut_first_group_n` is cleared. Clears `chain_print` on non-final
/// segments (promoting `CutMode::None` to `CutMode::AfterJob` so non-final segments always
/// deliver cut labels).
pub fn derive_segment_settings(
    base: &PrintSettings,
    page_start: usize,
    is_final_segment: bool,
) -> PrintSettings {
    let mut settings = base.clone();
    if page_start > 1 {
        settings.cut_first_group_n = None;
    } else {
        settings.cut_first_group_n =
            crate::print_settings::continuation_cut_first_group(base, &settings, 1, 1);
    }
    if !is_final_segment && settings.chain_print {
        settings.chain_print = false;
        if settings.cut_mode == CutMode::None {
            settings.cut_mode = CutMode::AfterJob;
        }
    }
    settings
}

/// Segment-index-aware variant retained for legacy unit tests.
#[cfg(test)]
pub(crate) fn segment_settings_for_split_at(
    base: &PrintSettings,
    is_first_segment: bool,
    is_final_segment: bool,
) -> PrintSettings {
    let mut settings = derive_segment_settings(base, 1, is_final_segment);
    if !is_first_segment {
        settings.cut_first_group_n = None;
    }
    settings
}

/// Discrete water-filling over ascending `queue_pages`, returning `(device_index, page_count)` for
/// every device in `queue_pages` that receives at least one page.
pub(crate) fn water_fill_loads(total_pages: usize, queue_pages: &[u64]) -> Vec<(usize, usize)> {
    if total_pages == 0 || queue_pages.is_empty() {
        return Vec::new();
    }
    let n = total_pages as u64;
    let mut active_count = 1usize;
    let mut needed = 0u64;
    for k in 2..=queue_pages.len() {
        let level = queue_pages[k - 1];
        let prev_level = queue_pages[k - 2];
        let step = level.saturating_sub(prev_level);
        let next_needed = needed.saturating_add(step.saturating_mul((k - 1) as u64));
        if next_needed < n {
            active_count = k;
            needed = next_needed;
        } else {
            break;
        }
    }

    let level = queue_pages[active_count - 1];
    let rem = n - needed;
    let base_add = rem / (active_count as u64);
    let extra = (rem % (active_count as u64)) as usize;

    let mut counts = Vec::with_capacity(active_count);
    for (idx, &qp) in queue_pages.iter().take(active_count).enumerate() {
        let assigned = level
            .saturating_sub(qp)
            .saturating_add(base_add)
            .saturating_add(u64::from(idx < extra));
        if assigned > 0 {
            counts.push((idx, assigned as usize));
        }
    }
    counts
}

/// Materializes a split segment slice using exact 1-based `page_start` cut-phase derivation.
pub(crate) fn materialize_split_slice_at(
    variant_pages: &[Vec<u8>],
    slice: &[usize],
    base_settings: &PrintSettings,
    copies_max: u16,
    page_start: usize,
    is_final_segment: bool,
) -> Result<(Vec<Vec<u8>>, u16, PrintSettings)> {
    let split_settings = derive_segment_settings(base_settings, page_start, is_final_segment);
    materialize_slice(variant_pages, slice, &split_settings, copies_max)
}

/// Plans a split segment slice without cloning PNG bytes, deriving cut phase from `page_start`.
pub(crate) fn plan_split_slice_at(
    variant_pages: &[Vec<u8>],
    slice: &[usize],
    base_settings: &PrintSettings,
    copies_max: u16,
    page_start: usize,
    is_final_segment: bool,
) -> Result<(Vec<usize>, u16, PrintSettings)> {
    let (indices, copies, collate) = plan_slice(variant_pages, slice, copies_max)?;
    let mut settings = derive_segment_settings(base_settings, page_start, is_final_segment);
    settings.reverse_order = false;
    settings.collate = collate;
    Ok((indices, copies, settings))
}

/// Materializes a slice of global source-page indices (from `output_order`) into a standalone
/// `(source_pages, copies, settings)` triple for one segment or continuation job.
///
/// Order is already resolved in `slice`, so `reverse_order` is cleared to prevent double reversal.
/// Uses compact repetition (`copies > 1`) whenever `slice` repeats a single page or a uniform block
/// so large copy counts stay within `MAX_SOURCE_PAGES` (100) and avoid duplicating PNG bytes.
pub fn materialize_slice(
    variant_pages: &[Vec<u8>],
    slice: &[usize],
    base_settings: &PrintSettings,
    copies_max: u16,
) -> Result<(Vec<Vec<u8>>, u16, PrintSettings)> {
    let (indices, copies, collate) = plan_slice(variant_pages, slice, copies_max)?;
    let mut settings = base_settings.clone();
    settings.reverse_order = false;
    settings.collate = collate;
    let pages = indices
        .into_iter()
        .map(|i| variant_pages[i].clone())
        .collect();
    Ok((pages, copies, settings))
}

/// Determine the stored source slots and copy settings without copying any PNGs.
pub(crate) fn plan_slice(
    variant_pages: &[Vec<u8>],
    slice: &[usize],
    copies_max: u16,
) -> Result<(Vec<usize>, u16, bool)> {
    ensure!(!slice.is_empty(), "任务至少包含 1 张标签");
    for &idx in slice {
        ensure!(idx < variant_pages.len(), "张号超出范围");
    }
    let len = slice.len();
    let max_copies = usize::from(copies_max.min(1000));
    let (indices, copies, collate) =
        if let Some((indices, copies)) = factor_uncollated(slice, max_copies) {
            (indices, copies, false)
        } else if let Some((indices, copies)) = factor_collated(slice, max_copies) {
            (indices, copies, true)
        } else {
            ensure!(
                len <= MAX_SOURCE_PAGES,
                "单段超过 {MAX_SOURCE_PAGES} 张，请减少份数"
            );
            (slice.to_vec(), 1, false)
        };
    // Compaction can still leave repeated copies of a large source PNG in one segment.
    let bytes = indices
        .iter()
        .fold(0usize, |n, &i| n.saturating_add(variant_pages[i].len()));
    ensure!(bytes <= MAX_SOURCE_BYTES, "图像总大小超过 20 MB");
    Ok((indices, copies, collate))
}

fn factor_uncollated(slice: &[usize], max_copies: usize) -> Option<(Vec<usize>, u16)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut g = 0usize;
    let mut i = 0usize;
    while i < slice.len() {
        let val = slice[i];
        let mut len = 1usize;
        while i + len < slice.len() && slice[i + len] == val {
            len += 1;
        }
        g = if g == 0 {
            len
        } else {
            crate::scheduling_copies::gcd(g, len)
        };
        if g < 2 {
            return None;
        }
        runs.push((val, len));
        i += len;
    }
    let copies = if g <= max_copies {
        g
    } else {
        (2..=max_copies.min(g))
            .rev()
            .find(|&d| g.is_multiple_of(d))?
    };
    let groups = slice.len() / copies;
    if groups > MAX_SOURCE_PAGES {
        return None;
    }
    let mut unique = Vec::with_capacity(groups);
    for (val, len) in runs {
        for _ in 0..(len / copies) {
            unique.push(val);
        }
    }
    Some((unique, copies as u16))
}

fn factor_collated(slice: &[usize], max_copies: usize) -> Option<(Vec<usize>, u16)> {
    let len = slice.len();
    for period in 1..=len.min(MAX_SOURCE_PAGES) {
        if !len.is_multiple_of(period) {
            continue;
        }
        let cycles = len / period;
        if cycles < 2 || cycles > max_copies {
            continue;
        }
        let head = &slice[..period];
        if slice.chunks_exact(period).all(|chunk| chunk == head) {
            return Some((head.to_vec(), cycles as u16));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print_settings::output_order;

    #[test]
    fn water_fill_loads_balances_equal_and_skewed_queues() {
        assert_eq!(water_fill_loads(100, &[0, 0]), vec![(0, 50), (1, 50)]);
        assert_eq!(
            water_fill_loads(7, &[0, 0, 0]),
            vec![(0, 3), (1, 2), (2, 2)]
        );
        assert_eq!(water_fill_loads(100, &[0, 20]), vec![(0, 60), (1, 40)]);
        assert_eq!(water_fill_loads(10, &[0, 50]), vec![(0, 10)]);
        assert_eq!(water_fill_loads(2, &[0, 0, 0, 0]), vec![(0, 1), (1, 1)]);
        assert_eq!(water_fill_loads(1, &[0, 0]), vec![(0, 1)]);
    }

    #[test]
    fn materializing_a_slice_respects_the_source_byte_budget() {
        let page = vec![0; crate::native_payload::MAX_SOURCE_BYTES / 4 + 1];
        let pages = vec![page.clone(), page];
        assert!(materialize_slice(&pages, &[0, 1, 0, 0], &PrintSettings::default(), 1000).is_err());
        assert!(materialize_slice(&pages, &[0, 1, 0, 1], &PrintSettings::default(), 1000).is_ok());
    }

    #[test]
    fn materialize_slice_preserves_exact_order_for_copies_reverse_and_collate() {
        let pages: Vec<Vec<u8>> = (0..4).map(|i| vec![i]).collect();
        let mut settings = PrintSettings {
            reverse_order: true,
            collate: false,
            ..Default::default()
        };
        let order = output_order(4, 2, &settings).unwrap();
        assert_eq!(order, vec![3, 3, 2, 2, 1, 1, 0, 0]);
        // Split across a non-aligned boundary: [3, 3, 2] and [2, 1, 1, 0, 0]
        for slice in [&order[0..3], &order[3..8]] {
            let (mat_pages, copies, mat_settings) =
                materialize_slice(&pages, slice, &settings, 1000).unwrap();
            let expanded: Vec<u8> = output_order(mat_pages.len(), copies, &mat_settings)
                .unwrap()
                .into_iter()
                .map(|i| mat_pages[i][0])
                .collect();
            let expected: Vec<u8> = slice.iter().map(|&i| i as u8).collect();
            assert_eq!(expanded, expected);
            assert!(!mat_settings.reverse_order);
        }

        // Single page repeated 250 times stays compact as 1 PNG with copies=250.
        let single_slice = vec![0usize; 250];
        let (mat_pages, copies, _) =
            materialize_slice(&pages, &single_slice, &settings, 1000).unwrap();
        assert_eq!(mat_pages.len(), 1);
        assert_eq!(copies, 250);

        // Uncollated runs sharing a GCD > 1 compact beyond MAX_SOURCE_PAGES.
        let mut mixed_uncollated = vec![0usize; 100];
        mixed_uncollated.extend(std::iter::repeat_n(1usize, 50));
        let (mat_pages, copies, mat_settings) =
            materialize_slice(&pages, &mixed_uncollated, &settings, 1000).unwrap();
        assert_eq!(mat_pages.len(), 3);
        assert_eq!(copies, 50);
        assert!(!mat_settings.collate);
        let expanded: Vec<usize> = output_order(mat_pages.len(), copies, &mat_settings)
            .unwrap()
            .into_iter()
            .map(|i| usize::from(mat_pages[i][0]))
            .collect();
        assert_eq!(expanded, mixed_uncollated);

        // Collated repeat stays compact too.
        settings.collate = true;
        settings.reverse_order = false;
        let collated = vec![0, 1, 2, 0, 1, 2, 0, 1, 2];
        let (mat_pages, copies, mat_settings) =
            materialize_slice(&pages, &collated, &settings, 1000).unwrap();
        assert_eq!(mat_pages.len(), 3);
        assert_eq!(copies, 3);
        assert!(mat_settings.collate);
        let expanded: Vec<u8> = output_order(mat_pages.len(), copies, &mat_settings)
            .unwrap()
            .into_iter()
            .map(|i| mat_pages[i][0])
            .collect();
        assert_eq!(expanded, vec![0, 1, 2, 0, 1, 2, 0, 1, 2]);
    }

    #[test]
    fn segment_settings_clears_chain_only_on_non_final_segments_and_promotes_none_to_after_job() {
        let base_each = PrintSettings {
            cut_mode: CutMode::EachLabel,
            chain_print: true,
            ..Default::default()
        };
        assert!(!segment_settings_for_split(&base_each, false).chain_print);
        assert_eq!(
            segment_settings_for_split(&base_each, false).cut_mode,
            CutMode::EachLabel
        );
        assert!(segment_settings_for_split(&base_each, true).chain_print);

        let base_half_chain = PrintSettings {
            cut_mode: CutMode::None,
            half_cut: true,
            chain_print: true,
            ..Default::default()
        };
        let earlier = segment_settings_for_split(&base_half_chain, false);
        assert!(!earlier.chain_print);
        assert_eq!(earlier.cut_mode, CutMode::AfterJob);
        assert!(earlier.half_cut);
        let final_seg = segment_settings_for_split(&base_half_chain, true);
        assert!(final_seg.chain_print);
        assert_eq!(final_seg.cut_mode, CutMode::None);

        let special_no_cut = PrintSettings {
            cut_mode: CutMode::None,
            special_tape_no_cut: true,
            chain_print: false,
            ..Default::default()
        };
        let special_earlier = segment_settings_for_split(&special_no_cut, false);
        assert_eq!(special_earlier.cut_mode, CutMode::None);
        assert!(special_earlier.special_tape_no_cut);

        // Leading short group stays on segment 0 and is cleared on later segments.
        let phased = PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(3),
            cut_first_group_n: Some(2),
            ..Default::default()
        };
        assert_eq!(
            segment_settings_for_split_at(&phased, true, false).cut_first_group_n,
            Some(2)
        );
        assert_eq!(
            segment_settings_for_split_at(&phased, false, true).cut_first_group_n,
            None
        );
    }
}
