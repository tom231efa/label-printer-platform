//! Whole-copy allocation math for instant multi-copy pool distribution.
use crate::{
    print_settings::PrintSettings,
    scheduling_split::{cut_first_group_size, cut_group_size},
};
use serde::{Deserialize, Serialize};

/// Inclusive 1-based page range `[start, end]` in the batch's global output order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRange {
    pub start: usize,
    pub end: usize,
}

impl PageRange {
    pub fn new(start: usize, end: usize) -> Option<Self> {
        (start >= 1 && start <= end).then_some(Self { start, end })
    }

    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start) + 1
    }

    pub fn is_empty(&self) -> bool {
        self.start == 0 || self.start > self.end
    }
}

/// Whole-copy allocation unit before cut-group alignment:
/// - Collated order with 2+ source pages: one complete set (`source_pages`).
/// - Otherwise (1 source page, or uncollated page-by-page repetition): one label (`1`).
pub fn allocation_unit(source_pages: usize, settings: &PrintSettings) -> usize {
    if settings.collate && source_pages >= 2 {
        source_pages
    } else {
        1
    }
}

/// Effective allocation granule for a printer group's resolved settings:
/// `lcm(allocation_unit, cut_group_size)`.
pub fn allocation_granule(source_pages: usize, settings: &PrintSettings) -> usize {
    let unit = allocation_unit(source_pages, settings).max(1);
    let cut_n = cut_group_size(settings).max(1);
    lcm(unit, cut_n)
}

/// Valid non-final segment lengths starting at a 1-based global page position, simultaneously
/// satisfying whole-set (`allocation_unit`) and periodic cut (`cut_every_n` + `cut_first_group_n`)
/// constraints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitAlignment {
    /// Non-final segment lengths must be `first + k * step` (`k >= 0`, `1 <= first <= step`).
    Periodic { first: usize, step: usize },
    /// No internal split boundary satisfies both whole-set and periodic-cut phases simultaneously.
    Unsplittable,
}

impl SplitAlignment {
    /// Smallest valid non-final segment length, or `None` when unsplittable.
    pub fn first_boundary(self) -> Option<usize> {
        match self {
            Self::Periodic { first, .. } => Some(first),
            Self::Unsplittable => None,
        }
    }

    /// True if `len` is a valid non-final segment length (`len >= 1`).
    pub fn allows_length(self, len: usize) -> bool {
        match self {
            Self::Periodic { first, step } => {
                len >= first && (len - first).is_multiple_of(step.max(1))
            }
            Self::Unsplittable => false,
        }
    }

    /// Smallest valid boundary `>= value` (clamped to `max_len`), used on failure shrinking so
    /// partially transmitted sets or periodic cut groups are never split.
    pub fn ceil_boundary(self, value: usize, max_len: usize) -> usize {
        if value == 0 {
            return 0;
        }
        match self {
            Self::Unsplittable => max_len,
            Self::Periodic { first, step } => {
                let step = step.max(1);
                let aligned = if value <= first {
                    first
                } else {
                    first.saturating_add((value - first).div_ceil(step).saturating_mul(step))
                };
                aligned.min(max_len)
            }
        }
    }

    /// Returns all valid non-final segment lengths strictly inside `1..max_len`.
    pub fn non_final_lengths(self, max_len: usize) -> Vec<usize> {
        let Self::Periodic { first, step } = self else {
            return Vec::new();
        };
        let step = step.max(1);
        let mut out = Vec::new();
        let mut cur = first;
        while cur < max_len {
            out.push(cur);
            cur = cur.saturating_add(step);
        }
        out
    }
}

/// Computes the exact set of valid non-final segment lengths starting at 1-based `page_start`
/// that preserve both whole collated sets (`allocation_unit`) and original periodic cut positions
/// (including `cut_first_group_n` phase).
pub fn compute_split_alignment(
    source_pages: usize,
    settings: &PrintSettings,
    page_start: usize,
) -> SplitAlignment {
    let unit = allocation_unit(source_pages, settings).max(1);
    let start = page_start.max(1);
    let need_mod_unit = (unit - ((start - 1) % unit)) % unit;
    let cut_n = cut_group_size(settings).max(1);
    if cut_n <= 1 {
        let first = if need_mod_unit == 0 {
            unit
        } else {
            need_mod_unit
        };
        return SplitAlignment::Periodic { first, step: unit };
    }
    let phase_first = if start == 1 {
        cut_first_group_size(settings).unwrap_or(cut_n)
    } else {
        // Every preceding split segment ended on a cut boundary, so a segment at `start > 1`
        // begins a fresh cut group on its assigned device.
        cut_n
    };
    let g = gcd(unit, cut_n);
    if phase_first % g != need_mod_unit % g {
        return SplitAlignment::Unsplittable;
    }
    let step = lcm(unit, cut_n);
    let mut cand = phase_first;
    while cand % unit != need_mod_unit {
        cand = cand.saturating_add(cut_n);
    }
    debug_assert!(cand >= 1 && cand <= step);
    SplitAlignment::Periodic { first: cand, step }
}

/// Computes how many pages of a job of length `job_len` must remain on the failed job when
/// `transmitted_pages` pages were transmitted, respecting an exact `SplitAlignment`.
pub fn kept_pages_for_alignment(
    job_len: usize,
    transmitted_pages: usize,
    alignment: SplitAlignment,
) -> usize {
    alignment.ceil_boundary(transmitted_pages, job_len)
}

pub fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

pub fn lcm(a: usize, b: usize) -> usize {
    if a == 0 || b == 0 {
        return 0;
    }
    let g = gcd(a, b);
    (a / g).saturating_mul(b)
}

/// Sorts ranges by start page and coalesces adjacent or overlapping ranges.
pub fn normalize_ranges(ranges: &mut Vec<PageRange>) {
    ranges.retain(|r| !r.is_empty());
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<PageRange> = Vec::with_capacity(ranges.len());
    for range in ranges.drain(..) {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end.saturating_add(1)
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    *ranges = merged;
}

/// Inserts a range into an unassigned range list and re-normalizes.
pub fn insert_range(ranges: &mut Vec<PageRange>, range: PageRange) {
    if range.is_empty() {
        return;
    }
    ranges.push(range);
    normalize_ranges(ranges);
}

/// Removes `taken` from a normalized list of unassigned ranges.
pub fn remove_range(ranges: &mut Vec<PageRange>, taken: PageRange) {
    if taken.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(ranges.len() + 1);
    for range in ranges.drain(..) {
        if range.end < taken.start || range.start > taken.end {
            out.push(range);
        } else {
            if range.start < taken.start {
                out.push(PageRange {
                    start: range.start,
                    end: taken.start - 1,
                });
            }
            if range.end > taken.end {
                out.push(PageRange {
                    start: taken.end + 1,
                    end: range.end,
                });
            }
        }
    }
    *ranges = out;
}

/// Total output pages remaining across all unassigned ranges.
pub fn total_pages(ranges: &[PageRange]) -> usize {
    ranges.iter().map(PageRange::len).sum()
}

/// Computes how many pages of a job of length `job_len` must remain on the failed job when
/// `transmitted_pages` pages were transmitted to the printer.
///
/// Only whole granules with zero transmitted pages may be returned to the pool, so `kept` rounds
/// `transmitted_pages` UP to the next granule boundary (clamped to `job_len`).
pub fn kept_pages_for_transmitted(
    job_len: usize,
    transmitted_pages: usize,
    granule: usize,
    first_cut: Option<usize>,
) -> usize {
    if transmitted_pages == 0 {
        return 0;
    }
    let g = granule.max(1);
    let first = first_cut.filter(|&f| f >= 1 && f < g).unwrap_or(g);
    SplitAlignment::Periodic { first, step: g }.ceil_boundary(transmitted_pages, job_len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print_settings::CutMode;

    fn every_n(n: u16, collate: bool) -> PrintSettings {
        PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(n),
            collate,
            ..Default::default()
        }
    }

    #[test]
    fn allocation_unit_and_granule_follow_collate_and_cut_every_n() {
        let single_page = every_n(3, true);
        assert_eq!(allocation_unit(1, &single_page), 1);
        assert_eq!(allocation_granule(1, &single_page), 3);

        let collated_sets = every_n(2, true);
        assert_eq!(allocation_unit(5, &collated_sets), 5);
        assert_eq!(allocation_granule(5, &collated_sets), 10);

        let uncollated = every_n(2, false);
        assert_eq!(allocation_unit(5, &uncollated), 1);
        assert_eq!(allocation_granule(5, &uncollated), 2);

        let each_label = PrintSettings {
            cut_mode: CutMode::EachLabel,
            collate: true,
            ..Default::default()
        };
        assert_eq!(allocation_unit(4, &each_label), 4);
        assert_eq!(allocation_granule(4, &each_label), 4);
    }

    #[test]
    fn kept_pages_never_returns_partially_transmitted_granules() {
        assert_eq!(kept_pages_for_transmitted(20, 0, 10, None), 0);
        assert_eq!(kept_pages_for_transmitted(20, 1, 10, None), 10);
        assert_eq!(kept_pages_for_transmitted(20, 10, 10, None), 10);
        assert_eq!(kept_pages_for_transmitted(20, 11, 10, None), 20);
        assert_eq!(kept_pages_for_transmitted(20, 20, 10, None), 20);
        assert_eq!(kept_pages_for_transmitted(15, 11, 10, None), 15);
        assert_eq!(kept_pages_for_transmitted(25, 4, 1, None), 4);
        assert_eq!(kept_pages_for_transmitted(8, 1, 3, Some(2)), 2);
        assert_eq!(kept_pages_for_transmitted(8, 3, 3, Some(2)), 5);
    }

    #[test]
    fn compute_split_alignment_handles_collated_short_first_group_and_unsplittable_phases() {
        // Blocker 1: unit=2, N=3, first=1 -> cuts at 1,4,7,10; whole sets at 2,4,6,8,10 -> 4,10,...
        let mut s = every_n(3, true);
        s.cut_first_group_n = Some(1);
        assert_eq!(
            compute_split_alignment(2, &s, 1),
            SplitAlignment::Periodic { first: 4, step: 6 }
        );
        // After segment 1..=4, segment starting at page 5 is in full-group phase -> 6, 12, ...
        assert_eq!(
            compute_split_alignment(2, &s, 5),
            SplitAlignment::Periodic { first: 6, step: 6 }
        );
        assert_eq!(
            kept_pages_for_alignment(12, 1, compute_split_alignment(2, &s, 1)),
            4
        );
        assert_eq!(
            kept_pages_for_alignment(12, 5, compute_split_alignment(2, &s, 1)),
            10
        );

        // Unsplittable: unit=2, N=4, first=1 -> cuts at 1,5,9 never hit even whole sets.
        let mut unsplittable = every_n(4, true);
        unsplittable.cut_first_group_n = Some(1);
        assert_eq!(
            compute_split_alignment(2, &unsplittable, 1),
            SplitAlignment::Unsplittable
        );
        assert_eq!(
            kept_pages_for_alignment(10, 1, compute_split_alignment(2, &unsplittable, 1)),
            10
        );

        // Aligned short group: unit=2, N=4, first=2 -> valid boundaries 2, 6, 10...
        let mut aligned = every_n(4, true);
        aligned.cut_first_group_n = Some(2);
        assert_eq!(
            compute_split_alignment(2, &aligned, 1),
            SplitAlignment::Periodic { first: 2, step: 4 }
        );

        // N does not divide set length: unit=3, N=2 -> boundaries 6, 12...
        let non_div = every_n(2, true);
        assert_eq!(
            compute_split_alignment(3, &non_div, 1),
            SplitAlignment::Periodic { first: 6, step: 6 }
        );
    }

    #[test]
    fn normalize_and_remove_ranges_coalesce_and_subtract_cleanly() {
        let mut ranges = vec![
            PageRange {
                start: 51,
                end: 100,
            },
            PageRange { start: 5, end: 25 },
            PageRange { start: 26, end: 50 },
        ];
        normalize_ranges(&mut ranges);
        assert_eq!(ranges, vec![PageRange { start: 5, end: 100 }]);

        remove_range(&mut ranges, PageRange { start: 5, end: 50 });
        assert_eq!(
            ranges,
            vec![PageRange {
                start: 51,
                end: 100
            }]
        );

        remove_range(&mut ranges, PageRange { start: 61, end: 80 });
        assert_eq!(
            ranges,
            vec![
                PageRange { start: 51, end: 60 },
                PageRange {
                    start: 81,
                    end: 100
                },
            ]
        );

        remove_range(&mut ranges, PageRange { start: 51, end: 60 });
        remove_range(
            &mut ranges,
            PageRange {
                start: 81,
                end: 100,
            },
        );
        assert!(ranges.is_empty());
    }
}
