//! Mid-chunk failure shrinking/return and dynamic batch cancellation.
use super::{
    DynamicBatchState, MODE_DYNAMIC_COPIES, STATE_ACTIVE, STATE_CANCELED, is_manual_continuation,
    reassign, schedule_dynamic_batches_tx,
};
use crate::{
    model::{Job, Printer, digest_hex, now},
    native_encoding_plan::{PlannedRangeSegment, PoolSheetRecord},
    native_payload::{self, MAX_SOURCE_PAGES},
    native_pool::{
        BatchProgressSummary, NativeBatchMeta, StoredVariantMeta, profile_snapshot,
        suffixed_job_name,
    },
    print_profiles,
    print_settings::BatchSegment,
    scheduling::{self, SchedulingStrategy},
    scheduling_copies::{
        PageRange, compute_split_alignment, kept_pages_for_alignment, total_pages,
    },
    scheduling_split::{derive_segment_settings, materialize_split_slice_at},
    store::{
        Store, audit,
        batch::{batch_jobs_conn, batch_summary_conn, load_batch_variant_payload},
        load_printer,
        queue::{bump, insert_failed_job, insert_queued_job},
        save_job,
    },
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

pub(in crate::store) fn clear_failed_printer_tx(tx: &Connection, printer_id: &str) -> Result<()> {
    let rows = tx
        .prepare(
            "SELECT id, allocation FROM native_batches WHERE mode=?1 AND state=?2 AND allocation IS NOT NULL",
        )?
        .query_map(params![MODE_DYNAMIC_COPIES, STATE_ACTIVE], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, raw) in rows {
        let mut alloc: DynamicBatchState = serde_json::from_str(&raw)?;
        if alloc.failed_printers.remove(printer_id).is_some() {
            tx.execute(
                "UPDATE native_batches SET allocation=?1 WHERE id=?2",
                params![serde_json::to_string(&alloc)?, id],
            )?;
        }
    }
    Ok(())
}

/// Hook run inside `Store::transition_with_outcome` before saving the transitioned job.
/// Returns `Some(printer_id)` to exclude from immediate re-assignment on a zero-byte pre-start
/// failure.
pub(in crate::store) fn on_job_transition_tx(
    tx: &Connection,
    job: &mut Job,
    action: &str,
    transmitted_pages: Option<usize>,
) -> Result<Option<String>> {
    let mut skip_printer = None;
    if matches!(job.status.as_str(), "failed" | "needs_review")
        && transmitted_pages.is_some()
        && handle_dynamic_chunk_failure_tx(tx, job, transmitted_pages, job.updated_at)?
        && transmitted_pages == Some(0)
    {
        skip_printer = Some(job.printer_id.clone());
    }
    if job.status == "canceled"
        && action == "job.canceled"
        && let Some(batch_id) = job.batch_id.as_deref()
    {
        drop_dynamic_remainder_tx(tx, batch_id, "已取消排队任务并停止剩余分配")?;
    }
    Ok(skip_printer)
}

/// Handles a dynamic chunk entering `failed` or `needs_review`.
///
/// Only whole granules proven to have zero transmitted pages are returned to the pool.
/// When `transmitted_pages` is `None`, returns nothing.
fn handle_dynamic_chunk_failure_tx(
    tx: &Connection,
    job: &mut Job,
    transmitted_pages: Option<usize>,
    at: i64,
) -> Result<bool> {
    if !matches!(job.status.as_str(), "failed" | "needs_review") || is_manual_continuation(job) {
        return Ok(false);
    }
    let Some(batch_id) = job.batch_id.clone() else {
        return Ok(false);
    };
    let Some(transmitted) = transmitted_pages else {
        return Ok(false);
    };
    let Some(seg) = job.native.as_ref().and_then(|n| n.batch.as_ref()).cloned() else {
        return Ok(false);
    };
    let chunk_len = job.native.as_ref().map_or(0, |n| n.output_pages);
    if chunk_len == 0
        || seg.page_end < seg.page_start
        || seg.page_end - seg.page_start + 1 != chunk_len
    {
        return Ok(false);
    }
    let row: Option<(String, String, Option<String>)> = tx
        .query_row(
            "SELECT data, mode, allocation FROM native_batches WHERE id=?1",
            [&batch_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((data_json, mode, Some(alloc_json))) = row else {
        return Ok(false);
    };
    if mode != MODE_DYNAMIC_COPIES {
        return Ok(false);
    }
    let meta: NativeBatchMeta = serde_json::from_str(&data_json)?;
    let mut alloc: DynamicBatchState = serde_json::from_str(&alloc_json)?;

    let variant_id = job
        .native
        .as_ref()
        .and_then(|n| n.assignment.as_ref())
        .and_then(|a| a.get("variant_id"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or(scheduling::PRIMARY_VARIANT_ID)
        .to_owned();
    let Some((v_meta, v_payload)) = load_batch_variant_payload(tx, &batch_id, &variant_id)? else {
        return Ok(false);
    };
    let printer = load_printer(tx, &job.printer_id)?;
    let variant_settings = match &printer {
        Some(p) => scheduling::candidate_settings(p, &v_meta.settings, meta.strategy),
        None => v_meta.settings.clone(),
    };
    let alignment = compute_split_alignment(meta.source_pages, &variant_settings, seg.page_start);
    let kept = kept_pages_for_alignment(chunk_len, transmitted, alignment);
    if kept >= chunk_len {
        return Ok(false);
    }

    if kept == 0 {
        let returned = PageRange {
            start: seg.page_start,
            end: seg.page_end,
        };
        let saved_sheets = alloc.job_sheet_records.remove(&job.id).unwrap_or_default();
        alloc.failed_printers.insert(job.printer_id.clone(), at);
        let prev = job.detail.clone().unwrap_or_default();
        if alloc.canceled {
            alloc.canceled_pages += returned.len();
            job.detail = Some(format!("{prev}（批次已取消）"));
            let rec = job.recovery_mut();
            rec.handled_action = Some("canceled".into());
            rec.handled_at = Some(at);
            rec.confirmed_completed_pages = Some(0);
        } else {
            reassign::push_pending_segment(
                &mut alloc,
                returned,
                job.printer_id.clone(),
                variant_id,
                saved_sheets,
            );
            job.detail = Some(format!("{prev}，未开始打印已退回待分配"));
            let rec = job.recovery_mut();
            rec.handled_action = Some("returned".into());
            rec.handled_at = Some(at);
            rec.confirmed_completed_pages = Some(0);
        }
        let next_state = if alloc.canceled {
            STATE_CANCELED
        } else {
            STATE_ACTIVE
        };
        tx.execute(
            "UPDATE native_batches SET state=?1, allocation=?2 WHERE id=?3",
            params![next_state, serde_json::to_string(&alloc)?, batch_id],
        )?;
        audit(
            tx,
            "batch.chunk_returned",
            &job.id,
            &format!(
                "发送前失败，第 {}-{} 张已自动重派",
                returned.start, returned.end
            ),
        )?;
        return Ok(true);
    }

    // Never auto-shrink across a non-cut interior boundary (e.g. `after_job` / `none`):
    // doing so would introduce an unauthorized cut / leading pad when the suffix is re-sent.
    if let Some(saved) = alloc.job_sheet_records.get(&job.id)
        && saved.len() == chunk_len
        && !saved[kept - 1].cut_after
    {
        return Ok(false);
    }

    let new_end = seg.page_start + kept - 1;
    let returned = PageRange {
        start: new_end + 1,
        end: seg.page_end,
    };
    let v_pages: Vec<Vec<u8>> = native_payload::unpack(&v_payload)?
        .into_iter()
        .map(|p| p.to_vec())
        .collect();
    let slice = &meta.output_order[seg.page_start - 1..new_end];
    let is_final = new_end == meta.total_pages;
    let copies_max = printer.as_ref().map_or(100, print_profiles::copies_max);
    let Ok((mat_pages, mat_copies, mat_settings)) = materialize_split_slice_at(
        &v_pages,
        slice,
        &v_meta.settings,
        copies_max,
        seg.page_start,
        is_final,
    ) else {
        return Ok(false);
    };
    let final_settings = match &printer {
        Some(p) => scheduling::candidate_settings(p, &mat_settings, meta.strategy),
        None => mat_settings,
    };
    let new_payload = native_payload::pack(&mat_pages)?;
    tx.execute(
        "UPDATE jobs SET payload=?1 WHERE id=?2",
        params![new_payload, job.id],
    )?;

    job.copies = i32::from(mat_copies);
    job.payload_sha256 = digest_hex(&new_payload);
    job.payload_bytes = new_payload.len();
    job.name = suffixed_job_name(&meta.name, &format!("（{}-{new_end}）", seg.page_start));
    if let Some(native) = job.native.as_mut() {
        native.settings = final_settings;
        native.source_pages = mat_pages.len();
        native.output_pages = kept;
        native.confirmed_pages = native.confirmed_pages.map(|c| c.min(kept));
        if let Some(b) = native.batch.as_mut() {
            b.page_end = new_end;
        }
    }
    let suffix_sheets = alloc
        .job_sheet_records
        .get_mut(&job.id)
        .filter(|s| s.len() == chunk_len)
        .map(|s| s.split_off(kept))
        .unwrap_or_default();
    let prev = job.detail.clone().unwrap_or_default();
    if alloc.canceled {
        alloc.canceled_pages += returned.len();
        job.detail = Some(format!(
            "{prev}；保留第 {}-{new_end} 张，第 {}-{} 张已取消",
            seg.page_start, returned.start, returned.end
        ));
    } else {
        reassign::push_pending_segment(
            &mut alloc,
            returned,
            job.printer_id.clone(),
            variant_id,
            suffix_sheets,
        );
        job.detail = Some(format!(
            "{prev}；保留第 {}-{new_end} 张，第 {}-{} 张已重派",
            seg.page_start, returned.start, returned.end
        ));
    }
    let next_state = if alloc.canceled {
        STATE_CANCELED
    } else {
        STATE_ACTIVE
    };
    tx.execute(
        "UPDATE native_batches SET state=?1, allocation=?2 WHERE id=?3",
        params![next_state, serde_json::to_string(&alloc)?, batch_id],
    )?;
    audit(
        tx,
        "batch.chunk_returned",
        &job.id,
        &format!(
            "打印中断，剩余第 {}-{} 张已自动重派（保留第 {}-{new_end} 张）",
            returned.start, returned.end, seg.page_start
        ),
    )?;
    Ok(true)
}

/// Drops any unassigned remainder of an active dynamic batch.
pub(in crate::store) fn drop_dynamic_remainder_tx(
    tx: &Connection,
    batch_id: &str,
    reason: &str,
) -> Result<usize> {
    let row: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT mode, allocation FROM native_batches WHERE id=?1",
            [batch_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((mode, Some(alloc_json))) = row else {
        return Ok(0);
    };
    if mode != MODE_DYNAMIC_COPIES {
        return Ok(0);
    }
    let mut alloc: DynamicBatchState = serde_json::from_str(&alloc_json)?;
    let dropped = total_pages(&alloc.unassigned_ranges);
    if dropped == 0 && alloc.canceled {
        return Ok(0);
    }
    alloc.unassigned_ranges.clear();
    alloc.pending_segments.clear();
    alloc.canceled = true;
    alloc.canceled_pages += dropped;
    tx.execute(
        "UPDATE native_batches SET state=?1, allocation=?2 WHERE id=?3",
        params![STATE_CANCELED, serde_json::to_string(&alloc)?, batch_id],
    )?;
    audit(
        tx,
        "batch.remainder_canceled",
        batch_id,
        &format!("{reason}（已取消未分配 {dropped} 张）"),
    )?;
    Ok(dropped)
}

/// Drops the dynamic remainder if abandoning `abandoned_job_id` leaves no other active or
/// unhandled jobs in the batch.
pub(in crate::store) fn maybe_drop_remainder_on_abandon_tx(
    tx: &Connection,
    batch_id: &str,
    abandoned_job_id: &str,
) -> Result<()> {
    let other_live: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE batch_id=?1 AND id!=?2 AND
         (status IN ('queued','sending','submitted','cancel_requested')
          OR (status IN ('needs_review','submitted_unconfirmed')
              AND json_extract(data,'$.native.recovery.handled_action') IS NULL)))",
        params![batch_id, abandoned_job_id],
        |r| r.get(0),
    )?;
    if !other_live {
        drop_dynamic_remainder_tx(tx, batch_id, "人工放弃任务并停止剩余分配")?;
    }
    Ok(())
}

impl Store {
    pub fn cancel_batch(&self, batch_id: &str) -> Result<Option<(BatchProgressSummary, Vec<Job>)>> {
        let c = self.lock()?;
        let row: Option<(String, Option<String>)> = c
            .query_row(
                "SELECT mode, allocation FROM native_batches WHERE id=?1",
                [batch_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((mode, alloc_json)) = row else {
            return Ok(None);
        };
        let tx = c.unchecked_transaction()?;
        let at = now();
        let mut canceled_job_ids = Vec::new();
        for mut job in batch_jobs_conn(&tx, batch_id)? {
            if job.status == "queued" {
                job.status = "canceled".into();
                job.updated_at = at;
                job.detail = Some("已取消批次中未发送的任务".into());
                save_job(&tx, &job)?;
                bump(&tx)?;
                audit(&tx, "job.canceled", &job.id, "取消批次中未发送任务")?;
                canceled_job_ids.push(job.id);
            }
        }
        let canceled_jobs = canceled_job_ids.len();
        let mut dropped = 0usize;
        if mode == MODE_DYNAMIC_COPIES
            && let Some(raw) = alloc_json
        {
            let mut alloc: DynamicBatchState = serde_json::from_str(&raw)?;
            for cid in &canceled_job_ids {
                alloc.job_sheet_records.remove(cid);
            }
            dropped = total_pages(&alloc.unassigned_ranges);
            if !alloc.canceled || dropped > 0 || !canceled_job_ids.is_empty() {
                alloc.unassigned_ranges.clear();
                alloc.pending_segments.clear();
                alloc.canceled = true;
                alloc.canceled_pages += dropped;
                tx.execute(
                    "UPDATE native_batches SET state=?1, allocation=?2 WHERE id=?3",
                    params![STATE_CANCELED, serde_json::to_string(&alloc)?, batch_id],
                )?;
            }
        }
        if dropped > 0 || canceled_jobs > 0 {
            audit(
                &tx,
                "batch.canceled",
                batch_id,
                &format!("已取消剩余任务（排队 {canceled_jobs} 个，未分配 {dropped} 张）"),
            )?;
        }
        if canceled_jobs > 0 {
            schedule_dynamic_batches_tx(&tx, at, None)?;
        }
        let summary = batch_summary_conn(&tx, batch_id)?.context("批次数据缺失")?;
        let jobs = batch_jobs_conn(&tx, batch_id)?;
        tx.commit()?;
        Ok(Some((summary, jobs)))
    }
}

/// Inserts one pre-verified dynamic segment planned by `native_encoding_plan` into `jobs` and
/// removes its range from `alloc.unassigned_ranges`.
#[allow(clippy::too_many_arguments)]
pub(super) fn insert_planned_dynamic_segment(
    tx: &Connection,
    batch_id: &str,
    idem: &str,
    fingerprint: &str,
    at: i64,
    planned: &PlannedRangeSegment,
    var_pages: &[Vec<u8>],
    printer: &Printer,
    sheets: Option<Vec<PoolSheetRecord>>,
    meta: &mut NativeBatchMeta,
    alloc: &mut DynamicBatchState,
    state_dirty: &mut bool,
) -> Result<Job> {
    let seg = &planned.segment;
    let enc = &planned.encoding;
    let range = PageRange {
        start: seg.page_start,
        end: seg.page_end,
    };
    let target = alloc
        .targets
        .iter()
        .find(|t| t.printer_id == printer.id)
        .context("设备配置缺失")?;
    let seg_pages: Vec<Vec<u8>> = enc
        .source_indices
        .iter()
        .map(|&i| var_pages[i].clone())
        .collect();
    let seg_payload = native_payload::pack(&seg_pages)?;
    let chunk_index = alloc.next_chunk_index;
    let chunk_idem = format!("{idem}#chunk-{chunk_index}");
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE idem=?1)",
        [&chunk_idem],
        |r| r.get(0),
    )?;
    ensure!(!exists, "批次任务编号冲突");
    let media_sig = if meta.strategy == SchedulingStrategy::WidthAndColor {
        Some(target.media_signature.clone())
    } else {
        Some(alloc.media_signature.clone())
    };
    let reason = format!(
        "自动分配至{}（第 {}-{} 张，共 {} 张）",
        printer.config.name,
        range.start,
        range.end,
        range.len()
    );
    let seg_job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: printer.id.clone(),
        name: suffixed_job_name(&meta.name, &format!("（{}-{}）", range.start, range.end)),
        document_format: native_payload::MIME.into(),
        copies: i32::from(enc.copies),
        status: "queued".into(),
        created_at: at,
        updated_at: at,
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(&seg_payload),
        payload_bytes: seg_payload.len(),
        target_fingerprint: printer.config.target_fingerprint(),
        recovery: None,
        native: Some(crate::print_settings::NativeJob {
            settings: enc.plan.settings.clone(),
            source_pages: seg_pages.len(),
            output_pages: enc.plan.order.len(),
            codec_version: 1,
            media_signature: media_sig,
            assignment: Some(json!({
                "dispatch_mode": "pool",
                "auto_distribute": true,
                "scheduling_strategy": meta.strategy,
                "reference_printer_id": meta.reference_printer_id,
                "selected_printer_id": printer.id,
                "variant_id": seg.variant_id,
                "candidate_printer_ids": alloc.targets.iter().map(|t| &t.printer_id).collect::<Vec<_>>(),
                "authorized_targets": alloc.targets,
                "reason": reason,
                "allocated_at": at,
                "queue_pages_at_assignment": seg.queue_pages_before,
                "max_status_age_seconds": scheduling::MAX_STATUS_AGE_SECONDS,
                "snapshot": profile_snapshot(printer, &enc.plan.profile, meta.strategy),
            })),
            batch: Some(BatchSegment {
                batch_id: batch_id.to_owned(),
                segment_index: chunk_index,
                total_segments: 0,
                page_start: range.start,
                page_end: range.end,
                batch_total_pages: meta.total_pages,
            }),
            confirmed_pages: None,
            recovery: None,
            source_ref: meta.source_ref.clone(),
            tiled: false,
        }),
        priority: alloc.priority,
        queue_order: 0,
        batch_id: Some(batch_id.to_owned()),
    };
    let inserted = insert_queued_job(tx, seg_job, &seg_payload, &chunk_idem, fingerprint)?;
    if let Some(records) = sheets {
        alloc.job_sheet_records.insert(inserted.id.clone(), records);
    }
    reassign::remove_pending_range(alloc, range);
    alloc.next_chunk_index += 1;
    meta.job_ids.push(inserted.id.clone());
    audit(tx, "job.pool_assigned", &inserted.id, &reason)?;
    audit(tx, "job.queued", &inserted.id, &inserted.name)?;
    *state_dirty = true;
    Ok(inserted)
}

/// Records an unplannable runtime dynamic range as failed job(s) while preserving real
/// materialized source-page payloads so operators can still switch/resume once a compatible
/// device comes back online.
#[allow(clippy::too_many_arguments)]
pub(super) fn record_failed_dynamic_range(
    tx: &Connection,
    batch_id: &str,
    idem: &str,
    fingerprint: &str,
    at: i64,
    range: PageRange,
    reason: &str,
    printer: &Printer,
    variant_id: &str,
    v_meta: &StoredVariantMeta,
    v_pages: &[Vec<u8>],
    meta: &mut NativeBatchMeta,
    alloc: &mut DynamicBatchState,
    state_dirty: &mut bool,
) -> Result<Vec<Job>> {
    let copies_max = print_profiles::copies_max(printer);
    let media_sig = if meta.strategy == SchedulingStrategy::WidthAndColor {
        alloc
            .targets
            .iter()
            .find(|t| t.printer_id == printer.id)
            .map(|t| t.media_signature.clone())
            .or_else(|| Some(alloc.media_signature.clone()))
    } else {
        Some(alloc.media_signature.clone())
    };
    let mut created = Vec::new();
    let mut cursor = range.start;
    while cursor <= range.end {
        let mut chunk_end = range.end;
        let materialized = loop {
            let slice = &meta.output_order[cursor - 1..chunk_end];
            let is_final = chunk_end == meta.total_pages;
            match materialize_split_slice_at(
                v_pages,
                slice,
                &v_meta.settings,
                copies_max,
                cursor,
                is_final,
            ) {
                Ok(mat) => break mat,
                Err(_) if chunk_end > cursor => {
                    let cap = (cursor + MAX_SOURCE_PAGES - 1).min(chunk_end - 1);
                    chunk_end = cap.max(cursor);
                }
                Err(_) => {
                    let fallback_settings = scheduling::candidate_settings(
                        printer,
                        &derive_segment_settings(
                            &v_meta.settings,
                            cursor,
                            chunk_end == meta.total_pages,
                        ),
                        meta.strategy,
                    );
                    let src_idx = meta.output_order[cursor - 1];
                    break (vec![v_pages[src_idx].clone()], 1u16, fallback_settings);
                }
            }
        };
        let (mat_pages, mat_copies, mat_settings) = materialized;
        let final_settings = scheduling::candidate_settings(printer, &mat_settings, meta.strategy);
        let seg_payload = native_payload::pack(&mat_pages)?;
        let chunk_range = PageRange {
            start: cursor,
            end: chunk_end,
        };
        let chunk_index = alloc.next_chunk_index;
        let chunk_idem = format!("{idem}#chunk-{chunk_index}");
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE idem=?1)",
            [&chunk_idem],
            |r| r.get(0),
        )?;
        ensure!(!exists, "批次任务编号冲突");
        let snapshot = print_profiles::profile(printer, &final_settings)
            .ok()
            .map(|prof| profile_snapshot(printer, &prof, meta.strategy));
        let failed_job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            printer_id: printer.id.clone(),
            name: suffixed_job_name(
                &meta.name,
                &format!("（{}-{}）", chunk_range.start, chunk_range.end),
            ),
            document_format: native_payload::MIME.into(),
            copies: i32::from(mat_copies),
            status: "failed".into(),
            created_at: at,
            updated_at: at,
            remote_job_id: None,
            detail: Some(reason.to_owned()),
            payload_sha256: digest_hex(&seg_payload),
            payload_bytes: seg_payload.len(),
            target_fingerprint: printer.config.target_fingerprint(),
            recovery: None,
            native: Some(crate::print_settings::NativeJob {
                settings: final_settings,
                source_pages: mat_pages.len(),
                output_pages: chunk_range.len(),
                codec_version: 1,
                media_signature: media_sig.clone(),
                assignment: Some(json!({
                    "dispatch_mode": "pool",
                    "auto_distribute": true,
                    "scheduling_strategy": meta.strategy,
                    "reference_printer_id": meta.reference_printer_id,
                    "selected_printer_id": printer.id,
                    "variant_id": variant_id,
                    "candidate_printer_ids": alloc.targets.iter().map(|t| &t.printer_id).collect::<Vec<_>>(),
                    "authorized_targets": alloc.targets,
                    "reason": reason,
                    "allocated_at": at,
                    "snapshot": snapshot,
                })),
                batch: Some(BatchSegment {
                    batch_id: batch_id.to_owned(),
                    segment_index: chunk_index,
                    total_segments: 0,
                    page_start: chunk_range.start,
                    page_end: chunk_range.end,
                    batch_total_pages: meta.total_pages,
                }),
                confirmed_pages: Some(0),
                recovery: None,
                source_ref: meta.source_ref.clone(),
                tiled: false,
            }),
            priority: alloc.priority,
            queue_order: 0,
            batch_id: Some(batch_id.to_owned()),
        };
        let inserted = insert_failed_job(tx, failed_job, &seg_payload, &chunk_idem, fingerprint)?;
        reassign::remove_pending_range(alloc, chunk_range);
        alloc.next_chunk_index += 1;
        meta.job_ids.push(inserted.id.clone());
        audit(tx, "job.failed", &inserted.id, reason)?;
        *state_dirty = true;
        created.push(inserted);
        cursor = chunk_end + 1;
    }
    Ok(created)
}
