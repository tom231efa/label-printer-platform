//! Instant whole-copy multi-printer scheduler, failure shrinking, and batch cancellation.
use super::{
    Store, audit,
    batch::{
        PoolEvalBundle, SplitEnqueueRequest, SplitEnqueueResult, batch_jobs_conn,
        batch_summary_conn, check_idempotent_split, enqueue_single_pool_device,
        insert_batch_variants, load_batch_variants_meta, no_available_devices_err,
        prepare_pool_eval,
    },
    load_printer,
    queue::{bump, loads},
    save_job,
};
use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::{Job, Printer, now},
    native_encoding_plan::{
        DynamicPoolPlan, PoolSheetRecord, encode_segment_sheets, plan_dynamic_pool_batch,
    },
    native_pool::{BatchProgressSummary, NativeBatchMeta, StoredVariantMeta},
    native_pool_precut::png_dims_list,
    print_profiles,
    scheduling::{self, EvaluationInput, Target, VariantEvaluation, VariantSpec},
    scheduling_copies::PageRange,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[path = "store_dynamic_ops.rs"]
mod ops;
#[path = "store_dynamic_reassign.rs"]
mod reassign;
pub(super) use ops::{
    clear_failed_printer_tx, maybe_drop_remainder_on_abandon_tx, on_job_transition_tx,
};
use reassign::{ConfirmedDynamicBounds, PendingSegmentRecord};

pub(super) const MODE_DYNAMIC_COPIES: &str = "dynamic_copies";
pub(super) const STATE_ACTIVE: &str = "active";
pub(super) const STATE_SETTLED: &str = "settled";
pub(super) const STATE_CANCELED: &str = "canceled";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct DynamicBatchState {
    pub priority: u8,
    pub reference_snapshot: Printer,
    pub media_signature: String,
    pub targets: Vec<Target>,
    pub unassigned_ranges: Vec<PageRange>,
    pub next_chunk_index: usize,
    #[serde(default)]
    pub canceled: bool,
    #[serde(default)]
    pub canceled_pages: usize,
    /// Printers that hit a pre-start failure on this batch are skipped until a fresh ready probe
    /// clears the entry, avoiding tight re-assignment loops when a device stops answering.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub failed_printers: BTreeMap<String, i64>,
    /// Encoded per-sheet records captured for each live dynamic chunk job in this batch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub job_sheet_records: BTreeMap<String, Vec<PoolSheetRecord>>,
    /// Returned segments awaiting runtime reassignment with their confirmed per-sheet records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_segments: Vec<PendingSegmentRecord>,
    /// Confirmation-preview upper bounds and definite cuts frozen at enqueue time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_bounds: Option<ConfirmedDynamicBounds>,
}

fn is_manual_continuation(job: &Job) -> bool {
    job.recovery()
        .and_then(|r| r.resumed_from_job_id.as_ref())
        .is_some()
}

fn variant_spec_from_stored(c: &Connection, v: &StoredVariantMeta) -> Result<Option<VariantSpec>> {
    let profile = match &v.profile {
        Some(p) => p.clone(),
        None => match load_printer(c, &v.representative_printer_id)? {
            Some(rep) => print_profiles::profile(&rep, &v.settings)?,
            None => return Ok(None),
        },
    };
    Ok(Some(VariantSpec {
        variant_id: v.variant_id.clone(),
        profile,
        settings: v.settings.clone(),
    }))
}

pub(super) fn schedule_dynamic_batches_tx(
    tx: &Connection,
    at: i64,
    skip_printer: Option<&str>,
) -> Result<usize> {
    schedule_dynamic_batches_tx_with_capacity(tx, at, skip_printer, None)
}

pub(super) fn schedule_dynamic_batches_tx_with_capacity(
    tx: &Connection,
    at: i64,
    skip_printer: Option<&str>,
    capacity: Option<&PoolCapacitySnapshot>,
) -> Result<usize> {
    let ids = tx
        .prepare(
            "SELECT id FROM native_batches WHERE mode=?1 AND state=?2 ORDER BY created_at ASC, rowid ASC",
        )?
        .query_map(params![MODE_DYNAMIC_COPIES, STATE_ACTIVE], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut created = 0usize;
    for batch_id in ids {
        created += schedule_batch_tx(tx, &batch_id, at, skip_printer, capacity)?.len();
    }
    Ok(created)
}

pub(super) fn waiting_batches_conn(c: &Connection) -> Result<Vec<BatchProgressSummary>> {
    let ids = c
        .prepare(
            "SELECT id FROM native_batches WHERE mode=?1 AND state=?2 ORDER BY created_at DESC, rowid DESC",
        )?
        .query_map(params![MODE_DYNAMIC_COPIES, STATE_ACTIVE], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for id in ids {
        if let Some(summary) = batch_summary_conn(c, &id)?
            && summary.unassigned_pages > 0
        {
            out.push(summary);
        }
    }
    Ok(out)
}

/// Returns true when a printer is marked ineligible solely because it is actively printing an
/// in-flight job (`sending`/`submitted`/`cancel_requested`), not because it became unusable or
/// hit a blocking error (`needs_review`/`submitted_unconfirmed`). Queued jobs waiting behind a
/// healthy active print must not be reclaimed.
fn is_blocked_only_by_inflight_print(
    tx: &Connection,
    cand: Option<&scheduling::Candidate>,
    alloc: &DynamicBatchState,
    printer_id: &str,
) -> Result<bool> {
    if alloc.failed_printers.contains_key(printer_id) {
        return Ok(false);
    }
    let Some(cand) = cand else {
        return Ok(false);
    };
    if cand.unsettled_jobs == 0
        || cand.reasons.is_empty()
        || !cand
            .reasons
            .iter()
            .all(|r| r == "存在未决任务" || r == "状态已过期，请重新同步")
    {
        return Ok(false);
    }
    let has_blocked: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE printer_id=?1 AND status IN ('needs_review','submitted_unconfirmed'))",
        [printer_id],
        |r| r.get(0),
    )?;
    Ok(!has_blocked)
}

/// Evaluates one active multi-copy batch: reclaims queued jobs whose printer became unusable, then
/// immediately distributes all unassigned whole granules across every eligible printer in the
/// frozen candidate set, balanced by current queue depth.
pub(super) fn schedule_batch_tx(
    tx: &Connection,
    batch_id: &str,
    at: i64,
    skip_printer: Option<&str>,
    capacity: Option<&PoolCapacitySnapshot>,
) -> Result<Vec<Job>> {
    type BatchRow = (String, String, String, String, String, Option<String>);
    let row: Option<BatchRow> = tx
        .query_row(
            "SELECT idem, fingerprint, data, mode, state, allocation FROM native_batches WHERE id=?1",
            [batch_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((idem, fingerprint, data_json, mode, state, Some(alloc_json))) = row else {
        return Ok(Vec::new());
    };
    if mode != MODE_DYNAMIC_COPIES || state != STATE_ACTIVE {
        return Ok(Vec::new());
    }
    let mut meta: NativeBatchMeta = serde_json::from_str(&data_json)?;
    let mut alloc: DynamicBatchState = serde_json::from_str(&alloc_json)?;
    let stored_variants = load_batch_variants_meta(tx, batch_id)?;
    let Some(primary_variant) = stored_variants
        .iter()
        .find(|v| v.variant_id == scheduling::PRIMARY_VARIANT_ID)
    else {
        return Ok(Vec::new());
    };
    let mut extra_specs = Vec::new();
    for v in &stored_variants {
        if v.variant_id != scheduling::PRIMARY_VARIANT_ID
            && let Some(spec) = variant_spec_from_stored(tx, v)?
        {
            extra_specs.push(spec);
        }
    }
    let mut printers = Vec::with_capacity(alloc.targets.len());
    for target in &alloc.targets {
        if let Some(p) = load_printer(tx, &target.printer_id)? {
            printers.push(p);
        }
    }

    let mut current_loads = loads(tx)?;
    let mut eval_plan = scheduling::evaluate_with_options(
        EvaluationInput {
            reference: &alloc.reference_snapshot,
            settings: &primary_variant.settings,
            confirmed_signature: &alloc.media_signature,
            printers: &printers,
            loads: &current_loads,
            frozen: Some(&alloc.targets),
            strategy: meta.strategy,
            at,
        },
        &VariantEvaluation {
            variants: &extra_specs,
            group_rejections: None,
            copies: None,
        },
    )?;

    let mut state_dirty = false;
    let batch_jobs = batch_jobs_conn(tx, batch_id)?;
    {
        let eval_by_id: HashMap<&str, &scheduling::Candidate> = eval_plan
            .candidates
            .iter()
            .map(|c| (c.printer_id.as_str(), c))
            .collect();
        for mut job in batch_jobs
            .iter()
            .filter(|j| j.status == "queued" && !is_manual_continuation(j))
            .cloned()
        {
            let cand = eval_by_id.get(job.printer_id.as_str()).copied();
            let ineligible = cand.is_none_or(|c| !c.eligible)
                || alloc.failed_printers.contains_key(&job.printer_id);
            if !ineligible || is_blocked_only_by_inflight_print(tx, cand, &alloc, &job.printer_id)?
            {
                continue;
            }
            let Some(seg) = job.native.as_ref().and_then(|n| n.batch.as_ref()).cloned() else {
                continue;
            };
            let reason = cand
                .and_then(|c| c.reasons.first())
                .map(String::as_str)
                .unwrap_or("设备不可用");
            let range = PageRange {
                start: seg.page_start,
                end: seg.page_end,
            };
            let origin_variant_id = job
                .native
                .as_ref()
                .and_then(|n| n.assignment.as_ref())
                .and_then(|a| a.get("variant_id"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or(scheduling::PRIMARY_VARIANT_ID)
                .to_owned();
            let saved_sheets = alloc.job_sheet_records.remove(&job.id).unwrap_or_default();
            job.status = "canceled".into();
            job.updated_at = at;
            if alloc.canceled {
                alloc.canceled_pages += range.len();
                job.detail = Some(format!(
                    "批次已取消，未开始打印（第 {}-{} 张）",
                    range.start, range.end
                ));
                let rec = job.recovery_mut();
                rec.handled_action = Some("canceled".into());
                rec.handled_at = Some(at);
                rec.confirmed_completed_pages = Some(0);
            } else {
                reassign::push_pending_segment(
                    &mut alloc,
                    range,
                    job.printer_id.clone(),
                    origin_variant_id,
                    saved_sheets,
                );
                job.detail = Some(format!("设备暂不可用（{reason}），已退回待分配"));
                let rec = job.recovery_mut();
                rec.handled_action = Some("returned".into());
                rec.handled_at = Some(at);
                rec.confirmed_completed_pages = Some(0);
            }
            save_job(tx, &job)?;
            bump(tx)?;
            audit(
                tx,
                "batch.chunk_returned",
                &job.id,
                &format!(
                    "未开始任务已退回（第 {}-{} 张）：{reason}",
                    range.start, range.end
                ),
            )?;
            state_dirty = true;
        }
    }

    let mut created = Vec::new();
    if !alloc.canceled && !alloc.unassigned_ranges.is_empty() {
        let live_batch_jobs = if state_dirty {
            current_loads = loads(tx)?;
            eval_plan = scheduling::evaluate_with_options(
                EvaluationInput {
                    reference: &alloc.reference_snapshot,
                    settings: &primary_variant.settings,
                    confirmed_signature: &alloc.media_signature,
                    printers: &printers,
                    loads: &current_loads,
                    frozen: Some(&alloc.targets),
                    strategy: meta.strategy,
                    at,
                },
                &VariantEvaluation {
                    variants: &extra_specs,
                    group_rejections: None,
                    copies: None,
                },
            )?;
            batch_jobs_conn(tx, batch_id)?
        } else {
            batch_jobs
        };

        let mut eligible: Vec<&scheduling::Candidate> = eval_plan
            .candidates
            .iter()
            .filter(|c| {
                c.eligible
                    && !alloc.failed_printers.contains_key(&c.printer_id)
                    && skip_printer != Some(c.printer_id.as_str())
            })
            .collect();
        eligible.sort_by_key(|c| c.rank.unwrap_or(usize::MAX));

        created = reassign::dispatch_pending_segments_tx(
            tx,
            batch_id,
            &idem,
            &fingerprint,
            at,
            &eligible,
            &printers,
            &live_batch_jobs,
            capacity,
            &mut meta,
            &mut alloc,
            &mut state_dirty,
        )?;
    }

    let has_running_or_queued: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE batch_id=?1 AND status IN ('queued','sending','submitted','cancel_requested'))",
        [batch_id],
        |r| r.get(0),
    )?;
    let new_state = if alloc.canceled {
        STATE_CANCELED
    } else if alloc.unassigned_ranges.is_empty() && !has_running_or_queued {
        STATE_SETTLED
    } else {
        STATE_ACTIVE
    };
    if state_dirty || new_state != state {
        tx.execute(
            "UPDATE native_batches SET data=?1, state=?2, allocation=?3 WHERE id=?4",
            params![
                serde_json::to_string(&meta)?,
                new_state,
                serde_json::to_string(&alloc)?,
                batch_id
            ],
        )?;
    }
    Ok(created)
}

impl Store {
    pub fn schedule_dynamic_batches(&self) -> Result<usize> {
        self.schedule_dynamic_batches_with_capacity(None)
    }

    pub fn schedule_dynamic_batches_with_capacity(
        &self,
        capacity: Option<&PoolCapacitySnapshot>,
    ) -> Result<usize> {
        let c = self.lock()?;
        let tx = c.unchecked_transaction()?;
        let created = schedule_dynamic_batches_tx_with_capacity(&tx, now(), None, capacity)?;
        tx.commit()?;
        Ok(created)
    }

    pub fn enqueue_native_pool_dynamic(
        &self,
        req: SplitEnqueueRequest,
    ) -> Result<Option<SplitEnqueueResult>> {
        self.enqueue_native_pool_dynamic_with_capacity(req, None)
    }

    pub fn enqueue_native_pool_dynamic_with_capacity(
        &self,
        mut req: SplitEnqueueRequest,
        capacity: Option<&PoolCapacitySnapshot>,
    ) -> Result<Option<SplitEnqueueResult>> {
        let c = self.lock()?;
        if let Some(replay) = check_idempotent_split(&c, &req.idempotency_key, &req.fingerprint)? {
            return Ok(replay);
        }

        let expected_fp = req.expected_plan_fingerprint.clone();
        let PoolEvalBundle {
            reference,
            signature,
            printers,
            mut plan,
            copies_u16,
            primary_dims,
            global_order,
            at,
        } = match prepare_pool_eval(&c, &req, None) {
            Ok(bundle) => bundle,
            Err(err) => {
                return if expected_fp.is_some() {
                    Err(crate::native_plan_fingerprint::PlanChangedError::err())
                } else {
                    Err(err)
                };
            }
        };
        let primary_native = req
            .job_template
            .native
            .as_ref()
            .context("打印池不支持该任务类型")?;
        let total = global_order.len();
        let dyn_plan = match plan_dynamic_pool_batch(
            &printers,
            &mut plan,
            &req.primary_pages,
            &primary_dims,
            &primary_native.settings,
            req.primary_profile.feed_dpi,
            &req.variants,
            &global_order,
            copies_u16,
            Some(&req.targets),
            capacity,
        ) {
            Ok(out) => out,
            Err(err) => {
                return if expected_fp.is_some() {
                    Err(crate::native_plan_fingerprint::PlanChangedError::err())
                } else {
                    Err(err)
                };
            }
        };
        let (initial_segments, confirmed_bounds, excluded_printers) = match dyn_plan {
            DynamicPoolPlan::SingleDevice {
                selected_plan,
                excluded_printers,
            } => {
                if !excluded_printers.is_empty() {
                    req.targets
                        .retain(|t| !excluded_printers.contains(&t.printer_id));
                }
                let Some(selected_id) = plan.selected_printer_id.clone() else {
                    return if expected_fp.is_some() {
                        Err(crate::native_plan_fingerprint::PlanChangedError::err())
                    } else {
                        anyhow::bail!("{}", no_available_devices_err(&plan))
                    };
                };
                if let Some(exp) = expected_fp.as_deref() {
                    let sel_printer = printers
                        .iter()
                        .find(|p| p.id == selected_id)
                        .ok_or_else(crate::native_plan_fingerprint::PlanChangedError::err)?;
                    let enc = selected_plan
                        .as_deref()
                        .ok_or_else(crate::native_plan_fingerprint::PlanChangedError::err)?;
                    crate::native_plan_fingerprint::verify_single_segment_fingerprint(
                        Some(exp),
                        &global_order,
                        sel_printer,
                        enc,
                    )?;
                }
                let first = plan
                    .candidates
                    .iter()
                    .find(|c| c.printer_id == selected_id)
                    .context("选中设备不存在")?
                    .clone();
                return enqueue_single_pool_device(
                    &c,
                    req,
                    &reference,
                    &printers,
                    plan,
                    None,
                    &first,
                    copies_u16,
                    at,
                    selected_plan.map(|p| *p),
                )
                .map(Some);
            }
            DynamicPoolPlan::Dynamic {
                initial_segments,
                summary,
                excluded_printers,
            } => {
                if let Some(exp) = expected_fp.as_deref() {
                    let actual_fp =
                        crate::native_plan_fingerprint::compute_dynamic_plan_fingerprint_for_pool(
                            &printers,
                            &plan,
                            &req.primary_pages,
                            &primary_native.settings,
                            &req.variants,
                            &global_order,
                            &summary,
                        )?;
                    crate::native_plan_fingerprint::verify_plan_fingerprint(Some(exp), &actual_fp)?;
                }
                let bounds = ConfirmedDynamicBounds::from_summary(&summary);
                (initial_segments, bounds, excluded_printers)
            }
        };
        if !excluded_printers.is_empty() {
            req.targets
                .retain(|t| !excluded_printers.contains(&t.printer_id));
        }
        let mut variant_dims_map: HashMap<&str, Vec<(u32, u32)>> = HashMap::new();
        for v in &req.variants {
            variant_dims_map.insert(v.variant_id.as_str(), png_dims_list(&v.pages)?);
        }
        let mut initial_sheets = Vec::with_capacity(initial_segments.len());
        for planned in &initial_segments {
            let printer = printers
                .iter()
                .find(|p| p.id == planned.segment.printer_id)
                .context("拆分目标设备不存在")?;
            let (var_pages, var_dims): (&[Vec<u8>], &[(u32, u32)]) =
                if planned.segment.variant_id == scheduling::PRIMARY_VARIANT_ID {
                    (&req.primary_pages, &primary_dims)
                } else {
                    let v = req
                        .variants
                        .iter()
                        .find(|v| v.variant_id == planned.segment.variant_id)
                        .context("拆分设备参数缺失，请重新预览")?;
                    let dims = variant_dims_map
                        .get(v.variant_id.as_str())
                        .context("拆分设备页面尺寸缺失")?;
                    (&v.pages, dims.as_slice())
                };
            initial_sheets.push(encode_segment_sheets(
                printer,
                var_pages,
                var_dims,
                &planned.encoding,
            )?);
        }
        let primary_native = req
            .job_template
            .native
            .as_ref()
            .context("打印池不支持该任务类型")?;
        let batch_id = uuid::Uuid::new_v4().to_string();
        let mut batch_meta = NativeBatchMeta {
            id: batch_id.clone(),
            name: req.job_template.name.clone(),
            strategy: req.strategy,
            reference_printer_id: reference.id.clone(),
            total_pages: total,
            source_pages: req.primary_pages.len(),
            copies: copies_u16,
            output_order: global_order,
            split: false,
            job_ids: Vec::new(),
            source_ref: primary_native.source_ref.clone(),
            created_at: at,
        };
        let mut alloc = DynamicBatchState {
            priority: req.job_template.priority,
            reference_snapshot: reference.clone(),
            media_signature: signature.to_owned(),
            targets: req.targets.clone(),
            unassigned_ranges: vec![PageRange {
                start: 1,
                end: total,
            }],
            next_chunk_index: 0,
            canceled: false,
            canceled_pages: 0,
            failed_printers: BTreeMap::new(),
            job_sheet_records: BTreeMap::new(),
            pending_segments: Vec::new(),
            confirmed_bounds: Some(confirmed_bounds),
        };

        let tx = c.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO native_batches(id,idem,fingerprint,name,created_at,data,mode,state,allocation) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                batch_id, req.idempotency_key, req.fingerprint, req.job_template.name, at,
                serde_json::to_string(&batch_meta)?, MODE_DYNAMIC_COPIES, STATE_ACTIVE, serde_json::to_string(&alloc)?,
            ],
        )?;
        insert_batch_variants(
            &tx,
            &batch_id,
            &reference.id,
            &req.primary_profile,
            &primary_native.settings,
            req.primary_pages.len(),
            &req.primary_payload,
            &req.variants,
        )?;
        audit(
            &tx,
            "batch.dynamic_queued",
            &batch_id,
            &format!("已加入自动分配批次（共 {total} 张）"),
        )?;
        let mut initial_jobs = Vec::with_capacity(initial_segments.len());
        let mut state_dirty = false;
        for (planned, sheets) in initial_segments.iter().zip(initial_sheets) {
            let printer = printers
                .iter()
                .find(|p| p.id == planned.segment.printer_id)
                .context("拆分目标设备不存在")?;
            let var_pages = if planned.segment.variant_id == scheduling::PRIMARY_VARIANT_ID {
                &req.primary_pages
            } else {
                &req.variants
                    .iter()
                    .find(|v| v.variant_id == planned.segment.variant_id)
                    .context("拆分设备参数缺失，请重新预览")?
                    .pages
            };
            let inserted = ops::insert_planned_dynamic_segment(
                &tx,
                &batch_id,
                &req.idempotency_key,
                &req.fingerprint,
                at,
                planned,
                var_pages,
                printer,
                Some(sheets),
                &mut batch_meta,
                &mut alloc,
                &mut state_dirty,
            )?;
            initial_jobs.push(inserted);
        }
        tx.execute(
            "UPDATE native_batches SET data=?1, allocation=?2 WHERE id=?3",
            params![
                serde_json::to_string(&batch_meta)?,
                serde_json::to_string(&alloc)?,
                batch_id
            ],
        )?;
        let summary = batch_summary_conn(&tx, &batch_id)?;
        tx.commit()?;
        Ok(Some(SplitEnqueueResult {
            jobs: initial_jobs,
            batch: summary,
            created: true,
            scheduling: Some(plan),
            split_plan: None,
        }))
    }
}
