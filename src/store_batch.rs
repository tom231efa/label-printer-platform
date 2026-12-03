//! Atomic split-batch persistence, deduplicated batch variants, and batch progress summaries.
#[path = "store_batch_query.rs"]
mod query;
use query::replay_batch;
pub(super) use query::{
    batch_jobs_conn, batch_summaries_for_jobs, batch_summary_conn, load_batch_meta,
    load_batch_variant_payload, load_batch_variants_meta,
};

use super::{
    Store, audit, load_printer,
    queue::{insert_queued_job, loads},
};
use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::{Job, digest_hex, now},
    native_encoding_plan::{
        DeviceEncodingPlan, plan_device_whole_job, plan_static_split_batch,
        screen_single_device_pool_candidates,
    },
    native_payload,
    native_pool::{
        BatchProgressSummary, NativeBatchMeta, StoredVariantMeta, ValidatedVariant,
        profile_snapshot, suffixed_job_name,
    },
    native_pool_precut::png_dims_list,
    print_profiles,
    print_settings::{BatchSegment, output_order},
    scheduling::{self, EvaluationInput, PoolPlan, SchedulingStrategy, Target, VariantEvaluation},
    scheduling_split::SplitPlan,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

pub struct SplitEnqueueRequest {
    pub job_template: Job,
    pub primary_pages: Vec<Vec<u8>>,
    pub primary_payload: Vec<u8>,
    pub primary_profile: print_profiles::PrintProfile,
    pub variants: Vec<ValidatedVariant>,
    pub idempotency_key: String,
    pub fingerprint: String,
    pub targets: Vec<Target>,
    pub strategy: SchedulingStrategy,
    pub split: bool,
    pub expected_plan_fingerprint: Option<String>,
}

#[derive(Debug)]
pub struct SplitEnqueueResult {
    pub jobs: Vec<Job>,
    pub batch: Option<BatchProgressSummary>,
    pub created: bool,
    pub scheduling: Option<PoolPlan>,
    pub split_plan: Option<SplitPlan>,
}

pub(super) fn initialize(c: &Connection) -> Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS native_batches(
           id TEXT PRIMARY KEY,
           idem TEXT UNIQUE NOT NULL,
           fingerprint TEXT NOT NULL,
           name TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           data TEXT NOT NULL,
           mode TEXT NOT NULL DEFAULT 'static_split',
           state TEXT NOT NULL DEFAULT 'settled',
           allocation TEXT
         );
         CREATE TABLE IF NOT EXISTS native_batch_variants(
           batch_id TEXT NOT NULL,
           variant_id TEXT NOT NULL,
           profile_key TEXT NOT NULL,
           data TEXT NOT NULL,
           payload BLOB NOT NULL,
           PRIMARY KEY(batch_id, variant_id)
         );",
    )?;
    let columns = c
        .prepare("PRAGMA table_info(native_batches)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !columns.iter().any(|n| n == "mode") {
        c.execute(
            "ALTER TABLE native_batches ADD COLUMN mode TEXT NOT NULL DEFAULT 'static_split'",
            [],
        )?;
    }
    if !columns.iter().any(|n| n == "state") {
        c.execute(
            "ALTER TABLE native_batches ADD COLUMN state TEXT NOT NULL DEFAULT 'settled'",
            [],
        )?;
    }
    if !columns.iter().any(|n| n == "allocation") {
        c.execute("ALTER TABLE native_batches ADD COLUMN allocation TEXT", [])?;
    }
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS native_batches_active ON native_batches(mode, state, created_at);",
    )?;
    Ok(())
}

/// Checks idempotency across `native_batches` and standalone `jobs`.
/// Returns `Ok(None)` when the key is fresh, `Ok(Some(None))` on fingerprint mismatch, or
/// `Ok(Some(Some(result)))` on exact replay.
pub(super) fn check_idempotent_split(
    c: &Connection,
    key: &str,
    fingerprint: &str,
) -> Result<Option<Option<SplitEnqueueResult>>> {
    let existing_batch: Option<(String, String)> = c
        .query_row(
            "SELECT id, fingerprint FROM native_batches WHERE idem=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((batch_id, old_fp)) = existing_batch {
        return Ok(Some(if old_fp == fingerprint {
            Some(replay_batch(c, &batch_id)?)
        } else {
            None
        }));
    }
    let existing_job: Option<(String, String)> = c
        .query_row(
            "SELECT data, fingerprint FROM jobs WHERE idem=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((data, old_fp)) = existing_job {
        return Ok(Some(if old_fp == fingerprint {
            Some(SplitEnqueueResult {
                jobs: vec![serde_json::from_str(&data)?],
                batch: None,
                created: false,
                scheduling: None,
                split_plan: None,
            })
        } else {
            None
        }));
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn insert_batch_variants(
    tx: &Connection,
    batch_id: &str,
    reference_id: &str,
    primary_profile: &print_profiles::PrintProfile,
    primary_settings: &crate::print_settings::PrintSettings,
    primary_source_pages: usize,
    primary_payload: &[u8],
    variants: &[ValidatedVariant],
) -> Result<()> {
    let primary_meta = StoredVariantMeta {
        variant_id: scheduling::PRIMARY_VARIANT_ID.to_owned(),
        representative_printer_id: reference_id.to_owned(),
        profile_key: scheduling::profile_key(primary_profile),
        adapter: primary_profile.adapter.clone(),
        settings: primary_settings.clone(),
        source_pages: primary_source_pages,
        profile: Some(primary_profile.clone()),
    };
    tx.execute(
        "INSERT INTO native_batch_variants(batch_id,variant_id,profile_key,data,payload)
         VALUES(?1,?2,?3,?4,?5)",
        params![
            batch_id,
            primary_meta.variant_id,
            primary_meta.profile_key,
            serde_json::to_string(&primary_meta)?,
            primary_payload
        ],
    )?;
    for variant in variants {
        let meta = StoredVariantMeta {
            variant_id: variant.variant_id.clone(),
            representative_printer_id: variant.representative_printer_id.clone(),
            profile_key: variant.profile_key.clone(),
            adapter: variant.profile.adapter.clone(),
            settings: variant.settings.clone(),
            source_pages: variant.pages.len(),
            profile: Some(variant.profile.clone()),
        };
        tx.execute(
            "INSERT INTO native_batch_variants(batch_id,variant_id,profile_key,data,payload)
             VALUES(?1,?2,?3,?4,?5)",
            params![
                batch_id,
                meta.variant_id,
                meta.profile_key,
                serde_json::to_string(&meta)?,
                variant.payload
            ],
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn enqueue_single_pool_device(
    c: &Connection,
    req: SplitEnqueueRequest,
    reference: &crate::model::Printer,
    printers: &[crate::model::Printer],
    plan: PoolPlan,
    split_plan: Option<SplitPlan>,
    cand: &scheduling::Candidate,
    copies_u16: u16,
    at: i64,
    verified_plan: Option<DeviceEncodingPlan>,
) -> Result<SplitEnqueueResult> {
    let variant_id = cand
        .variant_id
        .as_deref()
        .unwrap_or(scheduling::PRIMARY_VARIANT_ID);
    let selected = printers
        .iter()
        .find(|p| p.id == cand.printer_id)
        .context("选中设备不存在")?;
    let selected_target = req
        .targets
        .iter()
        .find(|t| t.printer_id == cand.printer_id)
        .context("选中设备配置缺失，请重新预览")?;
    let primary_settings = &req
        .job_template
        .native
        .as_ref()
        .context("打印池不支持该任务类型")?
        .settings;
    let (var_pages, var_payload, var_settings) = if variant_id == scheduling::PRIMARY_VARIANT_ID {
        (&req.primary_pages, &req.primary_payload, primary_settings)
    } else {
        let v = req
            .variants
            .iter()
            .find(|v| v.variant_id == variant_id)
            .context("选中设备参数缺失，请重新预览")?;
        (&v.pages, &v.payload, &v.settings)
    };
    let dev_plan = match verified_plan {
        Some(p) => p,
        None => {
            let adapted = scheduling::candidate_settings(selected, var_settings, req.strategy);
            plan_device_whole_job(selected, var_pages, copies_u16, adapted, false, true)?
        }
    };
    let is_identity_slice = dev_plan.source_indices.len() == var_pages.len()
        && dev_plan
            .source_indices
            .iter()
            .enumerate()
            .all(|(pos, &idx)| pos == idx);
    let materialized_payload: std::borrow::Cow<'_, [u8]> = if is_identity_slice {
        std::borrow::Cow::Borrowed(var_payload.as_slice())
    } else {
        let seg_pages: Vec<Vec<u8>> = dev_plan
            .source_indices
            .iter()
            .map(|&idx| var_pages[idx].clone())
            .collect();
        std::borrow::Cow::Owned(native_payload::pack(&seg_pages)?)
    };
    let mut job = req.job_template;
    job.printer_id = selected.id.clone();
    job.copies = i32::from(dev_plan.copies);
    job.target_fingerprint = selected.config.target_fingerprint();
    job.payload_sha256 = digest_hex(&materialized_payload);
    job.payload_bytes = materialized_payload.len();
    let native_mut = job.native.as_mut().expect("native metadata checked");
    native_mut.source_pages = dev_plan.source_indices.len();
    native_mut.output_pages = dev_plan.plan.order.len();
    native_mut.settings = dev_plan.plan.settings;
    if req.strategy == SchedulingStrategy::WidthAndColor {
        native_mut.media_signature = Some(selected_target.media_signature.clone());
    }
    native_mut.assignment = Some(json!({
        "dispatch_mode": "pool",
        "scheduling_strategy": req.strategy,
        "reference_printer_id": reference.id,
        "selected_printer_id": selected.id,
        "variant_id": variant_id,
        "candidate_printer_ids": req.targets.iter().map(|t| &t.printer_id).collect::<Vec<_>>(),
        "authorized_targets": req.targets,
        "reason": plan.reason,
        "allocated_at": at,
        "queue_pages_at_assignment": cand.queue_pages,
        "queued_jobs_at_assignment": cand.queued_jobs,
        "max_status_age_seconds": scheduling::MAX_STATUS_AGE_SECONDS,
        "snapshot": profile_snapshot(selected, &dev_plan.plan.profile, req.strategy),
    }));
    let tx = c.unchecked_transaction()?;
    let inserted = insert_queued_job(
        &tx,
        job,
        &materialized_payload,
        &req.idempotency_key,
        &req.fingerprint,
    )?;
    super::page_records::save_job_page_records(&tx, &inserted.id, &dev_plan.plan.page_records)?;
    audit(&tx, "job.pool_assigned", &inserted.id, &plan.reason)?;
    audit(&tx, "job.queued", &inserted.id, &inserted.name)?;
    tx.commit()?;
    Ok(SplitEnqueueResult {
        jobs: vec![inserted],
        batch: None,
        created: true,
        scheduling: Some(plan),
        split_plan,
    })
}

pub(super) fn no_available_devices_err(plan: &PoolPlan) -> String {
    format!(
        "当前无可用设备：{}",
        plan.candidates
            .iter()
            .map(|c| format!("{}：{}", c.name, c.reasons.join("；")))
            .collect::<Vec<_>>()
            .join(" | ")
    )
}

pub(super) struct PoolEvalBundle {
    pub reference: crate::model::Printer,
    pub signature: String,
    pub printers: Vec<crate::model::Printer>,
    pub plan: PoolPlan,
    pub copies_u16: u16,
    pub primary_dims: Vec<(u32, u32)>,
    pub global_order: Vec<usize>,
    pub at: i64,
}

pub(super) fn prepare_pool_eval(
    c: &Connection,
    req: &SplitEnqueueRequest,
    eval_copies: Option<u16>,
) -> Result<PoolEvalBundle> {
    ensure!(!req.targets.is_empty(), "缺少候选设备配置");
    let reference =
        load_printer(c, &req.job_template.printer_id)?.context("基准设备不存在，请重新预览")?;
    ensure!(
        reference.config.target_fingerprint() == req.job_template.target_fingerprint,
        "基准设备配置已变化，请重新预览"
    );
    let primary_native = req
        .job_template
        .native
        .as_ref()
        .context("打印池不支持该任务类型")?;
    let signature = primary_native
        .media_signature
        .as_deref()
        .filter(|s| !s.is_empty())
        .context("缺少基准耗材状态，请先同步")?
        .to_owned();
    let mut printers = Vec::with_capacity(req.targets.len());
    for target in &req.targets {
        if let Some(p) = load_printer(c, &target.printer_id)? {
            printers.push(p);
        }
    }
    let variant_specs: Vec<_> = req.variants.iter().map(ValidatedVariant::spec).collect();
    let at = now();
    let current_loads = loads(c)?;
    let copies_u16 = u16::try_from(req.job_template.copies)?;
    let plan = scheduling::evaluate_with_options(
        EvaluationInput {
            reference: &reference,
            settings: &primary_native.settings,
            confirmed_signature: &signature,
            printers: &printers,
            loads: &current_loads,
            frozen: Some(&req.targets),
            strategy: req.strategy,
            at,
        },
        &VariantEvaluation {
            variants: &variant_specs,
            group_rejections: None,
            copies: eval_copies,
        },
    )?;
    let primary_dims = png_dims_list(&req.primary_pages)?;
    let global_order = output_order(
        req.primary_pages.len(),
        copies_u16,
        &primary_native.settings,
    )?;
    Ok(PoolEvalBundle {
        reference,
        signature,
        printers,
        plan,
        copies_u16,
        primary_dims,
        global_order,
        at,
    })
}

impl Store {
    pub fn idempotent_split(
        &self,
        key: &str,
        fingerprint: &str,
    ) -> Result<Option<SplitEnqueueResult>> {
        let c = self.lock()?;
        match check_idempotent_split(&c, key, fingerprint)? {
            None => Ok(None),
            Some(Some(res)) => Ok(Some(res)),
            Some(None) => anyhow::bail!("重复请求与原内容不同"),
        }
    }

    pub fn batch_detail(&self, batch_id: &str) -> Result<Option<(BatchProgressSummary, Vec<Job>)>> {
        let c = self.lock()?;
        let Some(summary) = batch_summary_conn(&c, batch_id)? else {
            return Ok(None);
        };
        let jobs = batch_jobs_conn(&c, batch_id)?;
        Ok(Some((summary, jobs)))
    }

    pub fn enqueue_native_pool_split(
        &self,
        req: SplitEnqueueRequest,
    ) -> Result<Option<SplitEnqueueResult>> {
        self.enqueue_native_pool_split_with_capacity(req, None)
    }

    pub fn enqueue_native_pool_split_with_capacity(
        &self,
        req: SplitEnqueueRequest,
        capacity: Option<&PoolCapacitySnapshot>,
    ) -> Result<Option<SplitEnqueueResult>> {
        let c = self.lock()?;
        if let Some(replay) = check_idempotent_split(&c, &req.idempotency_key, &req.fingerprint)? {
            return Ok(replay);
        }
        let copies_u16 = u16::try_from(req.job_template.copies)?;
        let expected_fp = req.expected_plan_fingerprint.as_deref();
        let PoolEvalBundle {
            reference,
            printers,
            mut plan,
            primary_dims,
            global_order,
            at,
            ..
        } = match prepare_pool_eval(&c, &req, if req.split { None } else { Some(copies_u16) }) {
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
        if !req.split {
            let selected_plan = match screen_single_device_pool_candidates(
                &printers,
                &mut plan,
                &req.primary_pages,
                &primary_dims,
                &primary_native.settings,
                &req.variants,
                copies_u16,
                capacity,
            ) {
                Ok((_, sel)) => sel,
                Err(err) => {
                    return if expected_fp.is_some() {
                        Err(crate::native_plan_fingerprint::PlanChangedError::err())
                    } else {
                        Err(err)
                    };
                }
            };
            let Some(selected_id) = plan.selected_printer_id.clone() else {
                return if expected_fp.is_some() {
                    Err(crate::native_plan_fingerprint::PlanChangedError::err())
                } else {
                    anyhow::bail!("{}", no_available_devices_err(&plan))
                };
            };
            let cand = plan
                .candidates
                .iter()
                .find(|c| c.printer_id == selected_id)
                .context("选中设备不存在")?
                .clone();
            if let Some(exp) = expected_fp {
                let sel_printer = printers
                    .iter()
                    .find(|p| p.id == selected_id)
                    .context("选中设备不存在")?;
                let enc = selected_plan
                    .as_ref()
                    .ok_or_else(crate::native_plan_fingerprint::PlanChangedError::err)?;
                crate::native_plan_fingerprint::verify_single_segment_fingerprint(
                    Some(exp),
                    &global_order,
                    sel_printer,
                    enc,
                )?;
            }
            let single_seg = SplitPlan {
                total_pages: global_order.len(),
                split_active: false,
                segments: vec![crate::scheduling_split::SplitSegment {
                    segment_index: 0,
                    printer_id: cand.printer_id.clone(),
                    name: cand.name.clone(),
                    variant_id: cand
                        .variant_id
                        .clone()
                        .unwrap_or_else(|| scheduling::PRIMARY_VARIANT_ID.to_owned()),
                    page_start: 1,
                    page_end: global_order.len(),
                    page_count: global_order.len(),
                    queue_pages_before: cand.queue_pages,
                    queue_pages_after: cand.queue_pages.saturating_add(global_order.len() as u64),
                }],
            };
            return enqueue_single_pool_device(
                &c,
                req,
                &reference,
                &printers,
                plan,
                Some(single_seg),
                &cand,
                copies_u16,
                at,
                selected_plan,
            )
            .map(Some);
        }

        let (dist, _) = match plan_static_split_batch(
            &printers,
            &mut plan,
            &req.primary_pages,
            &primary_dims,
            &primary_native.settings,
            &req.variants,
            &global_order,
            copies_u16,
            true,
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
        if dist.segments.is_empty() {
            return if expected_fp.is_some() {
                Err(crate::native_plan_fingerprint::PlanChangedError::err())
            } else {
                anyhow::bail!("{}", no_available_devices_err(&plan))
            };
        }
        crate::native_plan_fingerprint::verify_planned_segments_fingerprint(
            expected_fp,
            &global_order,
            &printers,
            &dist.segments,
        )?;
        let split_plan = SplitPlan {
            total_pages: global_order.len(),
            split_active: dist.split_active,
            segments: dist.segments.iter().map(|s| s.segment.clone()).collect(),
        };

        // Single-device path: persist ONLY the selected printer's variant payload & frozen settings.
        if !dist.split_active && dist.segments.len() == 1 {
            let mut single = dist.segments;
            let only = single.remove(0);
            let cand = plan
                .candidates
                .iter()
                .find(|c| c.printer_id == only.segment.printer_id)
                .context("选中设备不存在")?
                .clone();
            return enqueue_single_pool_device(
                &c,
                req,
                &reference,
                &printers,
                plan,
                Some(split_plan),
                &cand,
                copies_u16,
                at,
                Some(only.encoding),
            )
            .map(Some);
        }

        // Multi-device atomic split batch path using pre-verified encoding plans.
        let batch_id = uuid::Uuid::new_v4().to_string();
        let tx = c.unchecked_transaction()?;
        let mut created_jobs = Vec::with_capacity(dist.segments.len());

        for planned in dist.segments {
            let seg = planned.segment;
            let enc = planned.encoding;
            let seg_idem = format!("{}#seg-{}", req.idempotency_key, seg.segment_index);
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE idem=?1)",
                [&seg_idem],
                |r| r.get(0),
            )?;
            ensure!(!exists, "重复请求冲突，请重试");
            let selected = printers
                .iter()
                .find(|p| p.id == seg.printer_id)
                .context("拆分目标设备不存在")?;
            let selected_target = req
                .targets
                .iter()
                .find(|t| t.printer_id == seg.printer_id)
                .context("拆分设备配置缺失，请重新预览")?;
            let var_pages = if seg.variant_id == scheduling::PRIMARY_VARIANT_ID {
                &req.primary_pages
            } else {
                &req.variants
                    .iter()
                    .find(|v| v.variant_id == seg.variant_id)
                    .context("拆分设备参数缺失，请重新预览")?
                    .pages
            };
            let seg_pages: Vec<Vec<u8>> = enc
                .source_indices
                .iter()
                .map(|&i| var_pages[i].clone())
                .collect();
            let seg_payload = native_payload::pack(&seg_pages)?;
            let mut seg_job = req.job_template.clone();
            seg_job.id = uuid::Uuid::new_v4().to_string();
            seg_job.printer_id = selected.id.clone();
            seg_job.batch_id = Some(batch_id.clone());
            seg_job.name = suffixed_job_name(
                &req.job_template.name,
                &format!("（{}-{}）", seg.page_start, seg.page_end),
            );
            seg_job.copies = i32::from(enc.copies);
            seg_job.created_at = at;
            seg_job.updated_at = at;
            seg_job.payload_sha256 = digest_hex(&seg_payload);
            seg_job.payload_bytes = seg_payload.len();
            seg_job.target_fingerprint = selected.config.target_fingerprint();
            let native_mut = seg_job.native.as_mut().expect("native metadata checked");
            native_mut.settings = enc.plan.settings;
            native_mut.source_pages = seg_pages.len();
            native_mut.output_pages = enc.plan.order.len();
            if req.strategy == SchedulingStrategy::WidthAndColor {
                native_mut.media_signature = Some(selected_target.media_signature.clone());
            }
            native_mut.batch = Some(BatchSegment {
                batch_id: batch_id.clone(),
                segment_index: seg.segment_index,
                total_segments: split_plan.segments.len(),
                page_start: seg.page_start,
                page_end: seg.page_end,
                batch_total_pages: split_plan.total_pages,
            });
            let reason = format!(
                "拆分至{}（第 {}-{} 张，共 {} 张）",
                selected.config.name, seg.page_start, seg.page_end, seg.page_count
            );
            native_mut.assignment = Some(json!({
                "dispatch_mode": "pool",
                "split": true,
                "scheduling_strategy": req.strategy,
                "reference_printer_id": reference.id,
                "selected_printer_id": selected.id,
                "variant_id": seg.variant_id,
                "candidate_printer_ids": req.targets.iter().map(|t| &t.printer_id).collect::<Vec<_>>(),
                "authorized_targets": req.targets,
                "reason": reason,
                "allocated_at": at,
                "queue_pages_at_assignment": seg.queue_pages_before,
                "max_status_age_seconds": scheduling::MAX_STATUS_AGE_SECONDS,
                "snapshot": profile_snapshot(selected, &enc.plan.profile, req.strategy),
            }));
            let inserted =
                insert_queued_job(&tx, seg_job, &seg_payload, &seg_idem, &req.fingerprint)?;
            super::page_records::save_job_page_records(&tx, &inserted.id, &enc.plan.page_records)?;
            audit(&tx, "job.pool_assigned", &inserted.id, &reason)?;
            audit(&tx, "job.queued", &inserted.id, &inserted.name)?;
            created_jobs.push(inserted);
        }

        let batch_meta = NativeBatchMeta {
            id: batch_id.clone(),
            name: req.job_template.name.clone(),
            strategy: req.strategy,
            reference_printer_id: reference.id.clone(),
            total_pages: split_plan.total_pages,
            source_pages: req.primary_pages.len(),
            copies: copies_u16,
            output_order: global_order,
            split: true,
            job_ids: created_jobs.iter().map(|j| j.id.clone()).collect(),
            source_ref: primary_native.source_ref.clone(),
            created_at: at,
        };
        tx.execute(
            "INSERT INTO native_batches(id,idem,fingerprint,name,created_at,data) VALUES(?1,?2,?3,?4,?5,?6)",
            params![batch_id, req.idempotency_key, req.fingerprint, req.job_template.name, at, serde_json::to_string(&batch_meta)?],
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
        let summary_text = split_plan
            .segments
            .iter()
            .map(|s| format!("{}({}-{})", s.name, s.page_start, s.page_end))
            .collect::<Vec<_>>()
            .join("、");
        audit(
            &tx,
            "batch.split_queued",
            &batch_id,
            &format!("已拆分为 {} 个任务：{}", created_jobs.len(), summary_text),
        )?;
        let summary = batch_summary_conn(&tx, &batch_id)?;
        tx.commit()?;
        Ok(Some(SplitEnqueueResult {
            jobs: created_jobs,
            batch: summary,
            created: true,
            scheduling: Some(plan),
            split_plan: Some(split_plan),
        }))
    }
}
