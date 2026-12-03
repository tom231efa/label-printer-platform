//! Read/query helpers and progress summarization for split and dynamic native print batches.
use crate::{
    model::Job,
    native_pool::{BatchProgressSummary, BatchSegmentView, NativeBatchMeta, StoredVariantMeta},
    store::{batch::SplitEnqueueResult, load_printer},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashSet};

pub(in crate::store) fn batch_summary_conn(
    c: &Connection,
    batch_id: &str,
) -> Result<Option<BatchProgressSummary>> {
    let mut printer_names = BTreeMap::new();
    batch_summary_conn_with_cache(c, batch_id, &mut printer_names)
}

fn batch_summary_conn_with_cache(
    c: &Connection,
    batch_id: &str,
    printer_names: &mut BTreeMap<String, String>,
) -> Result<Option<BatchProgressSummary>> {
    let row: Option<(String, String, Option<String>)> = c
        .query_row(
            "SELECT data, mode, allocation FROM native_batches WHERE id=?1",
            [batch_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((raw, mode, alloc_raw)) = row else {
        return Ok(None);
    };
    let meta: NativeBatchMeta = serde_json::from_str(&raw)?;
    let alloc = if mode == crate::store::dynamic::MODE_DYNAMIC_COPIES {
        alloc_raw
            .as_deref()
            .map(serde_json::from_str::<crate::store::dynamic::DynamicBatchState>)
            .transpose()?
    } else {
        None
    };
    let jobs = batch_jobs_conn(c, batch_id)?;
    for job in &jobs {
        if !printer_names.contains_key(&job.printer_id) {
            let name = load_printer(c, &job.printer_id)?
                .map(|p| p.config.name)
                .unwrap_or_else(|| "已删除设备".into());
            printer_names.insert(job.printer_id.clone(), name);
        }
    }
    Ok(Some(summarize_batch(
        &meta,
        alloc.as_ref(),
        &jobs,
        printer_names,
    )))
}

pub(in crate::store) fn batch_jobs_conn(c: &Connection, batch_id: &str) -> Result<Vec<Job>> {
    let mut stmt =
        c.prepare("SELECT data FROM jobs WHERE batch_id=?1 ORDER BY created_at ASC, rowid ASC")?;
    stmt.query_map([batch_id], |r| r.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str::<Job>(&row?)?))
        .collect()
}

pub(super) fn replay_batch(c: &Connection, batch_id: &str) -> Result<SplitEnqueueResult> {
    let meta = load_batch_meta(c, batch_id)?.context("批次数据缺失")?;
    let jobs = meta
        .job_ids
        .iter()
        .map(|id| crate::store::load_job(c, id)?.context("批次历史任务缺失"))
        .collect::<Result<Vec<_>>>()?;
    Ok(SplitEnqueueResult {
        jobs,
        batch: batch_summary_conn(c, batch_id)?,
        created: false,
        scheduling: None,
        split_plan: None,
    })
}

pub(in crate::store) fn batch_summaries_for_jobs(
    c: &Connection,
    jobs: &[Job],
) -> Result<BTreeMap<String, BatchProgressSummary>> {
    let mut ids = HashSet::new();
    let mut printer_names = BTreeMap::new();
    let mut map = BTreeMap::new();
    for job in jobs {
        if let Some(batch_id) = &job.batch_id
            && ids.insert(batch_id.clone())
            && let Some(summary) = batch_summary_conn_with_cache(c, batch_id, &mut printer_names)?
        {
            map.insert(batch_id.clone(), summary);
        }
    }
    Ok(map)
}

fn summarize_batch(
    meta: &NativeBatchMeta,
    alloc: Option<&crate::store::dynamic::DynamicBatchState>,
    jobs: &[Job],
    printer_names: &BTreeMap<String, String>,
) -> BatchProgressSummary {
    let mut done = vec![false; meta.total_pages];
    let mut segments = Vec::with_capacity(jobs.len());
    for job in jobs {
        let native = job.native.as_ref();
        let output_pages = native.map_or(job.copies.max(1) as usize, |n| n.output_pages);
        let (page_start, page_end) = native
            .and_then(|n| n.batch.as_ref())
            .map_or((1, output_pages.max(1)), |b| (b.page_start, b.page_end));
        let confirmed = if job.status == "completed" {
            output_pages
        } else if let Some(c) = native
            .and_then(|n| n.recovery.as_ref())
            .and_then(|r| r.confirmed_completed_pages)
        {
            c.min(output_pages)
        } else if let Some(c) = native.and_then(|n| n.confirmed_pages) {
            c.min(output_pages)
        } else {
            0
        };
        if page_start >= 1 {
            let len = done.len();
            let start_idx = (page_start - 1).min(len);
            let limit = (start_idx + confirmed).min(page_end).min(len);
            if start_idx < limit {
                for slot in &mut done[start_idx..limit] {
                    *slot = true;
                }
            }
        }
        let recovery = native.and_then(|n| n.recovery.as_ref());
        segments.push(BatchSegmentView {
            job_id: job.id.clone(),
            printer_id: job.printer_id.clone(),
            printer_name: printer_names
                .get(&job.printer_id)
                .cloned()
                .unwrap_or_else(|| "已删除设备".into()),
            page_start,
            page_end,
            output_pages,
            confirmed_pages: confirmed,
            status: job.status.clone(),
            handled_action: recovery.and_then(|r| r.handled_action.clone()),
            resumed_from_job_id: recovery.and_then(|r| r.resumed_from_job_id.clone()),
            continuation_job_id: recovery.and_then(|r| r.continuation_job_id.clone()),
            created_at: job.created_at,
        });
    }
    segments.sort_by_key(|s| (s.page_start, s.created_at));
    let completed_pages = done.iter().filter(|&&v| v).count();
    let (dynamic, unassigned_ranges, unassigned_pages, canceled, canceled_pages) = match alloc {
        Some(a) => (
            true,
            a.unassigned_ranges.clone(),
            crate::scheduling_copies::total_pages(&a.unassigned_ranges),
            a.canceled,
            a.canceled_pages,
        ),
        None => (false, Vec::new(), 0, false, 0),
    };
    BatchProgressSummary {
        batch_id: meta.id.clone(),
        name: meta.name.clone(),
        strategy: meta.strategy,
        total_pages: meta.total_pages,
        completed_pages,
        created_at: meta.created_at,
        dynamic,
        unassigned_pages,
        unassigned_ranges,
        canceled,
        canceled_pages,
        segments,
    }
}

pub(in crate::store) fn load_batch_meta(
    c: &Connection,
    batch_id: &str,
) -> Result<Option<NativeBatchMeta>> {
    let raw: Option<String> = c
        .query_row(
            "SELECT data FROM native_batches WHERE id=?1",
            [batch_id],
            |r| r.get(0),
        )
        .optional()?;
    raw.map(|s| Ok(serde_json::from_str(&s)?)).transpose()
}

pub(in crate::store) fn load_batch_variants_meta(
    c: &Connection,
    batch_id: &str,
) -> Result<Vec<StoredVariantMeta>> {
    let mut stmt = c.prepare(
        "SELECT data FROM native_batch_variants WHERE batch_id=?1 ORDER BY variant_id ASC",
    )?;
    stmt.query_map([batch_id], |r| r.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str::<StoredVariantMeta>(&row?)?))
        .collect()
}

pub(in crate::store) fn load_batch_variant_payload(
    c: &Connection,
    batch_id: &str,
    variant_id: &str,
) -> Result<Option<(StoredVariantMeta, Vec<u8>)>> {
    let row: Option<(String, Vec<u8>)> = c
        .query_row(
            "SELECT data, payload FROM native_batch_variants WHERE batch_id=?1 AND variant_id=?2",
            params![batch_id, variant_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(data, payload)| Ok((serde_json::from_str(&data)?, payload)))
        .transpose()
}
