//! Durable per-page output record storage, recovery cut/pixel verification, and continuation
//! sequence dependency ordering (schema v11).
use super::Store;
use crate::{
    model::{Job, Printer},
    native_encoding_plan::RecoveryChunkPlan,
    native_page_records::encode_adapter_records_slices,
    native_payload,
    print_settings::output_order,
    protocol::page_record::{
        EncodedPageRecord, PageCutChange, RecoveryRecordComparison, StoredJobPageRecords,
    },
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) fn initialize(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS job_page_records(
           job_id TEXT PRIMARY KEY,
           data TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS job_dependencies(
           job_id TEXT PRIMARY KEY,
           after_job_id TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS job_dependencies_after ON job_dependencies(after_job_id);",
    )?;
    Ok(())
}

pub(super) fn save_job_page_records(
    c: &Connection,
    job_id: &str,
    records: &[EncodedPageRecord],
) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let stored = StoredJobPageRecords::from_records(records);
    let data = serde_json::to_string(&stored)?;
    c.execute(
        "INSERT OR REPLACE INTO job_page_records(job_id, data) VALUES(?1, ?2)",
        params![job_id, data],
    )?;
    Ok(())
}

pub(super) fn load_job_page_records(
    c: &Connection,
    job_id: &str,
) -> Result<Option<Vec<EncodedPageRecord>>> {
    let raw: Option<String> = c
        .query_row(
            "SELECT data FROM job_page_records WHERE job_id=?1",
            [job_id],
            |r| r.get(0),
        )
        .optional()?;
    match raw {
        Some(json_str) => {
            let stored: StoredJobPageRecords =
                serde_json::from_str(&json_str).context("任务逐张记录损坏")?;
            Ok(Some(stored.into_records()?))
        }
        None => Ok(None),
    }
}

/// Loads saved per-page output records for `job`, transparently computing them from the stored
/// payload and original printer when the job predates schema v11 or came from a path that did not
/// pre-save records.
pub(super) fn load_or_backfill_job_page_records(
    c: &Connection,
    job: &Job,
    orig_printer: Option<&Printer>,
    orig_payload: &[u8],
) -> Result<Option<Vec<EncodedPageRecord>>> {
    if let Some(records) = load_job_page_records(c, &job.id)? {
        return Ok(Some(records));
    }
    let (Some(native), Some(printer)) = (&job.native, orig_printer) else {
        return Ok(None);
    };
    if orig_payload.is_empty() {
        return Ok(None);
    }
    let cap = crate::imaging::job_color_capability(printer, &native.settings);
    let Ok(pages) = native_payload::unpack_for_capability(orig_payload, cap) else {
        return Ok(None);
    };
    let Ok(copies) = u16::try_from(job.copies) else {
        return Ok(None);
    };
    let Ok(order) = output_order(pages.len(), copies, &native.settings) else {
        return Ok(None);
    };
    let Ok(encoded) =
        encode_adapter_records_slices(printer, &pages, &order, copies, &native.settings, false)
    else {
        return Ok(None);
    };
    Ok(Some(encoded.page_records))
}

pub(super) fn has_dependents(c: &Connection, job_id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM job_dependencies WHERE after_job_id=?1)",
        [job_id],
        |r| r.get(0),
    )?)
}

/// Chains a newly created continuation chunk sequence `[new_job_ids[0], ..., new_job_ids[k-1]]`
/// into `orig_job_id`'s position in `job_dependencies`:
/// - `new_job_ids[0]` inherits any predecessor that `orig_job_id` depended on.
/// - Each `new_job_ids[i]` (`i > 0`) depends on `new_job_ids[i - 1]`.
/// - Every downstream job that depended on `orig_job_id` is re-pointed to `new_job_ids.last()`.
/// - `orig_job_id`'s own dependency edge is removed.
pub(super) fn chain_continuation_dependencies(
    c: &Connection,
    orig_job_id: &str,
    new_job_ids: &[String],
) -> Result<()> {
    if new_job_ids.is_empty() {
        return Ok(());
    }
    let orig_pred: Option<String> = c
        .query_row(
            "SELECT after_job_id FROM job_dependencies WHERE job_id=?1",
            [orig_job_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(pred) = orig_pred {
        c.execute(
            "INSERT OR REPLACE INTO job_dependencies(job_id, after_job_id) VALUES(?1, ?2)",
            params![&new_job_ids[0], pred],
        )?;
    }
    for pair in new_job_ids.windows(2) {
        c.execute(
            "INSERT OR REPLACE INTO job_dependencies(job_id, after_job_id) VALUES(?1, ?2)",
            params![&pair[1], &pair[0]],
        )?;
    }
    let last_new = new_job_ids.last().expect("non-empty checked");
    c.execute(
        "UPDATE job_dependencies SET after_job_id=?1 WHERE after_job_id=?2",
        params![last_new, orig_job_id],
    )?;
    c.execute(
        "DELETE FROM job_dependencies WHERE job_id=?1",
        [orig_job_id],
    )?;
    Ok(())
}

/// Splices a canceled or abandoned job out of `job_dependencies` so downstream chunks are not
/// permanently blocked.
pub(super) fn splice_out_job_dependency(c: &Connection, job_id: &str) -> Result<()> {
    let orig_pred: Option<String> = c
        .query_row(
            "SELECT after_job_id FROM job_dependencies WHERE job_id=?1",
            [job_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(pred) = orig_pred {
        c.execute(
            "UPDATE job_dependencies SET after_job_id=?1 WHERE after_job_id=?2",
            params![pred, job_id],
        )?;
    } else {
        c.execute(
            "DELETE FROM job_dependencies WHERE after_job_id=?1",
            [job_id],
        )?;
    }
    c.execute("DELETE FROM job_dependencies WHERE job_id=?1", [job_id])?;
    Ok(())
}

/// Compares the saved remaining per-page records (starting at 1-based `resume_from`) against the
/// newly encoded per-page records produced across `chunks`.
///
/// - When `verify_pixels` is true (same-device retry or same-payload switch), effective pixel
///   digests, formats, and dimensions MUST match on every page.
/// - Full-cut (`cut_after`) and half-cut (`half_cut_active`) MUST match on every page;
///   `pre_print_cut_before` MUST match on every non-initial page (`idx > 0`, including all
///   multi-chunk boundaries). On `idx == 0` when `resume_from > 1`, starting a fresh physical job
///   after an interruption is allowed to perform its normal job-start pre-print cut.
pub(super) fn compare_recovery_chunks(
    saved_orig_records: Option<&[EncodedPageRecord]>,
    chunks: &[RecoveryChunkPlan],
    resume_from: usize,
    verify_pixels: bool,
) -> Option<RecoveryRecordComparison> {
    let orig = saved_orig_records?;
    if resume_from == 0 || resume_from > orig.len() {
        return None;
    }
    let expected = &orig[resume_from - 1..];
    let actual: Vec<&EncodedPageRecord> = chunks
        .iter()
        .flat_map(|c| c.encoding.plan.page_records.iter())
        .collect();

    let page_count_mismatch = expected.len() != actual.len();
    let mut pixel_mismatch_pages = Vec::new();
    let mut cut_changes = Vec::new();
    let mut extra_cuts = Vec::new();
    let mut missing_cuts = Vec::new();
    let mut extra_pre_print_cuts = Vec::new();
    let mut missing_pre_print_cuts = Vec::new();

    for (idx, (exp, act)) in expected.iter().zip(actual.iter()).enumerate() {
        let page_number = resume_from + idx;
        if verify_pixels
            && (exp.pixel_digest != act.pixel_digest
                || exp.pixel_format != act.pixel_format
                || exp.width_dots != act.width_dots
                || exp.height_dots != act.height_dots)
        {
            pixel_mismatch_pages.push(page_number);
        }
        let already_cut_before =
            idx > 0 && expected[idx - 1].cut_after && actual[idx - 1].cut_after;
        let pre_cut_differs = if (idx == 0 && resume_from > 1)
            || (already_cut_before && !exp.pre_print_cut_before && act.pre_print_cut_before)
        {
            false
        } else {
            exp.pre_print_cut_before != act.pre_print_cut_before
        };
        let cut_differs = exp.cut_after != act.cut_after;
        let half_differs = exp.half_cut_active() != act.half_cut_active();
        if cut_differs || half_differs || pre_cut_differs {
            if !exp.cut_after && act.cut_after {
                extra_cuts.push(page_number);
            } else if exp.cut_after && !act.cut_after {
                missing_cuts.push(page_number);
            }
            if pre_cut_differs {
                if !exp.pre_print_cut_before && act.pre_print_cut_before {
                    extra_pre_print_cuts.push(page_number);
                } else if exp.pre_print_cut_before && !act.pre_print_cut_before {
                    missing_pre_print_cuts.push(page_number);
                }
            }
            cut_changes.push(PageCutChange {
                page_number,
                original_cut_after: exp.cut_after,
                actual_cut_after: act.cut_after,
                original_half_cut_after: exp.half_cut_after,
                actual_half_cut_after: act.half_cut_after,
                original_pre_print_cut_before: exp.pre_print_cut_before,
                actual_pre_print_cut_before: act.pre_print_cut_before,
            });
        }
    }

    let identical =
        !page_count_mismatch && pixel_mismatch_pages.is_empty() && cut_changes.is_empty();

    Some(RecoveryRecordComparison {
        identical,
        page_count_mismatch,
        pixel_mismatch_pages,
        length_mismatch_pages: Vec::new(),
        cut_changes,
        extra_cuts,
        missing_cuts,
        extra_pre_print_cuts,
        missing_pre_print_cuts,
    })
}

/// Validates a recovery comparison before enqueueing continuation chunks.
pub(super) fn enforce_recovery_comparison(
    cmp: Option<&RecoveryRecordComparison>,
    confirm_cut_changes: bool,
) -> Result<()> {
    let Some(c) = cmp else {
        return Ok(());
    };
    ensure!(
        !c.page_count_mismatch && c.pixel_mismatch_pages.is_empty(),
        "续打内容与原任务不一致，请回编辑重新提交"
    );
    if !c.cut_changes.is_empty() {
        ensure!(
            confirm_cut_changes,
            "续打刀位与原任务不同，请先确认刀位变化"
        );
    }
    Ok(())
}

impl Store {
    /// Returns the persisted authoritative per-page output records for `job_id`, if stored.
    pub fn job_page_records(&self, job_id: &str) -> Result<Option<Vec<EncodedPageRecord>>> {
        let c = self.lock()?;
        load_job_page_records(&c, job_id)
    }
}
