//! Atomic manual recovery execution (retry, switch printer, abandon) and continuation builders.
use super::{
    Store, audit,
    batch::{
        batch_summary_conn, load_batch_meta, load_batch_variant_payload, load_batch_variants_meta,
    },
    load_job, load_printer,
    page_records::{
        chain_continuation_dependencies, compare_recovery_chunks, enforce_recovery_comparison,
        has_dependents, load_or_backfill_job_page_records, save_job_page_records,
        splice_out_job_dependency,
    },
    queue::{bump, insert_queued_job_with_order, loads_excluding, reserve_queue_slots_after},
    recovery::{
        RecoverOutcome, RecoverRequest, RecoveryPlanContext, already_handled,
        evaluate_original_printer, evaluate_switch_candidate, evaluate_switch_candidates,
        extract_origin, validate_recover_request,
    },
    save_job,
};
use crate::{
    config::Config,
    model::{Job, Printer, digest_hex, now},
    native_encoding_plan::plan_recovery_continuation_chunks,
    native_payload,
    native_pool::{NativeBatchMeta, profile_snapshot, suffixed_job_name},
    print_profiles,
    print_settings::{
        BatchSegment, JobRecovery, PrintSettings, continuation_cut_first_group, output_order,
    },
    protocol::page_record::EncodedPageRecord,
    scheduling::SchedulingStrategy,
    scheduling_split::segment_settings_for_split,
};
use anyhow::{Context, Result, ensure};
use rusqlite::OptionalExtension;
use serde_json::json;

const UNUSABLE_PAYLOAD_ERROR: &str = "任务图像数据不可用，请回编辑重新提交";

pub(super) fn build_same_payload_slice(
    target: &Printer,
    job: &Job,
    orig_payload: &[u8],
    resume_from: usize,
    is_retry: bool,
) -> Result<(Vec<Vec<u8>>, Vec<usize>, PrintSettings)> {
    let native = job.native.as_ref().context("任务数据不完整")?;
    ensure!(!orig_payload.is_empty(), UNUSABLE_PAYLOAD_ERROR);
    let source_pages = if is_retry {
        let cap = crate::imaging::job_color_capability(target, &native.settings);
        native_payload::unpack_for_capability(orig_payload, cap)
            .map_err(|_| anyhow::anyhow!(UNUSABLE_PAYLOAD_ERROR))?
    } else {
        native_payload::unpack(orig_payload).map_err(|_| anyhow::anyhow!(UNUSABLE_PAYLOAD_ERROR))?
    }
    .into_iter()
    .map(|p| p.to_vec())
    .collect::<Vec<_>>();
    let order = output_order(
        source_pages.len(),
        u16::try_from(job.copies)?,
        &native.settings,
    )?;
    ensure!(
        resume_from >= 1 && resume_from <= order.len(),
        "续打起始张超出任务范围"
    );
    let mut cont_settings = native.settings.clone();
    cont_settings.cut_first_group_n =
        continuation_cut_first_group(&native.settings, &cont_settings, resume_from, resume_from);
    Ok((
        source_pages,
        order[resume_from - 1..].to_vec(),
        cont_settings,
    ))
}

pub(super) fn build_batch_variant_slice(
    c: &rusqlite::Connection,
    job: &Job,
    batch_meta_opt: Option<&NativeBatchMeta>,
    variant_id: &str,
    resume_from: usize,
) -> Result<(Vec<Vec<u8>>, Vec<usize>, PrintSettings)> {
    let native = job.native.as_ref().context("任务数据不完整")?;
    let bid = job
        .batch_id
        .as_deref()
        .context("批次数据缺失，请重新提交")?;
    let batch_meta = batch_meta_opt.context("批次数据缺失，请重新提交")?;
    let (v_meta, v_payload) =
        load_batch_variant_payload(c, bid, variant_id)?.context("批次数据缺失，请重新提交")?;
    ensure!(!v_payload.is_empty(), UNUSABLE_PAYLOAD_ERROR);
    let pages = native_payload::unpack(&v_payload)
        .map_err(|_| anyhow::anyhow!(UNUSABLE_PAYLOAD_ERROR))?
        .into_iter()
        .map(|p| p.to_vec())
        .collect::<Vec<_>>();
    let (seg_start, seg_end) = native
        .batch
        .as_ref()
        .map_or((1, batch_meta.total_pages), |b| (b.page_start, b.page_end));
    let global_start = seg_start + resume_from - 1;
    ensure!(
        global_start >= 1 && global_start <= seg_end && seg_end <= batch_meta.output_order.len(),
        "续打范围超出批次边界"
    );
    let root_seg_start = native
        .batch
        .as_ref()
        .and_then(|b| batch_meta.job_ids.get(b.segment_index))
        .and_then(|root_id| load_job(c, root_id).ok().flatten())
        .and_then(|root_job| root_job.native)
        .and_then(|n| n.batch)
        .map_or(seg_start, |b| b.page_start);
    let segment_pos = global_start.saturating_sub(root_seg_start) + 1;
    let mut settings =
        segment_settings_for_split(&v_meta.settings, seg_end == batch_meta.output_order.len());
    settings.cut_first_group_n =
        continuation_cut_first_group(&native.settings, &settings, resume_from, segment_pos);
    Ok((
        pages,
        batch_meta.output_order[global_start - 1..seg_end].to_vec(),
        settings,
    ))
}

impl Store {
    pub fn recover_job(
        &self,
        job_id: &str,
        req: RecoverRequest,
        config: &Config,
    ) -> Result<Option<RecoverOutcome>> {
        validate_recover_request(&req)?;
        let fingerprint = if req.auto_assign {
            digest_hex(&serde_json::to_vec(&(
                "recover-auto-v1",
                job_id,
                &req.action,
                req.resume_from_page,
                req.confirmed_pages,
                req.confirm_cut_changes,
                &req.note,
            ))?)
        } else {
            digest_hex(&serde_json::to_vec(&(
                "recover-v1",
                job_id,
                &req.action,
                req.resume_from_page,
                req.confirmed_pages,
                req.confirm_cut_changes,
                &req.target_printer_id,
                &req.note,
            ))?)
        };

        let c = self.lock()?;
        // Idempotent replay check for continuation creation (never picks a new target).
        if let Some((data, old_fp)) = c
            .query_row(
                "SELECT data, fingerprint FROM jobs WHERE idem=?1",
                [&req.idempotency_key],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        {
            ensure!(old_fp == fingerprint, "重复请求与原操作不同");
            let cont: Job = serde_json::from_str(&data)?;
            let orig = load_job(&c, job_id)?.context("原任务不存在")?;
            let continuation_jobs = if let Some(ids) = orig
                .recovery()
                .map(|r| &r.continuation_job_ids)
                .filter(|ids| !ids.is_empty())
            {
                ids.iter()
                    .map(|id| load_job(&c, id)?.context("续打任务缺失"))
                    .collect::<Result<Vec<_>>>()?
            } else {
                vec![cont.clone()]
            };
            let batch = match &orig.batch_id {
                Some(bid) => batch_summary_conn(&c, bid)?,
                None => None,
            };
            let target_printer_name = load_printer(&c, &cont.printer_id)?.map(|p| p.config.name);
            return Ok(Some(RecoverOutcome {
                original_job: orig,
                continuation_job: Some(cont),
                continuation_jobs,
                target_printer_name,
                created: false,
                batch,
            }));
        }

        // Single atomic transaction covering live candidate re-evaluation, target selection,
        // continuation creation, original job update, and audit logging.
        let tx = c.unchecked_transaction()?;
        let Some(mut orig) = load_job(&tx, job_id)? else {
            return Ok(None);
        };
        let replay_abandon = req.action == "abandon"
            && orig.recovery().is_some_and(|rec| {
                rec.handled_action.as_deref() == Some("abandon")
                    && rec.handled_idempotency_key.as_deref() == Some(req.idempotency_key.as_str())
            });
        ensure!(
            matches!(
                orig.status.as_str(),
                "needs_review" | "failed" | "submitted_unconfirmed"
            ),
            "仅待核对或失败任务可处理"
        );
        ensure!(
            replay_abandon || !already_handled(&tx, &orig)?,
            "该任务已处理，不能重复执行"
        );

        let at = now();
        let total_pages = orig
            .native
            .as_ref()
            .map_or(orig.copies.max(1) as usize, |n| n.output_pages.max(1));

        if req.action == "abandon" {
            let confirmed = req
                .confirmed_pages
                .or_else(|| orig.confirmed_pages())
                .unwrap_or(0);
            ensure!(confirmed <= total_pages, "已确认张数超出任务总张数");
            let note = req
                .note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("人工放弃剩余打印");
            let detail = format!("已人工放弃（已确认 {confirmed}/{total_pages} 张）：{note}");
            if replay_abandon {
                // Earlier records store the operator's note in this detail and the count in recovery.
                ensure!(
                    orig.detail.as_ref() == Some(&detail),
                    "重复请求与原操作不同"
                );
            } else {
                let old_status = orig.status.clone();
                orig.status = "failed".into();
                orig.updated_at = at;
                orig.detail = Some(detail);
                let rec = orig.recovery_mut();
                rec.handled_action = Some("abandon".into());
                rec.handled_at = Some(at);
                rec.confirmed_completed_pages = Some(confirmed);
                rec.handled_idempotency_key = Some(req.idempotency_key.clone());
                save_job(&tx, &orig)?;
                if old_status != orig.status {
                    bump(&tx)?;
                }
                audit(
                    &tx,
                    "job.recovery_abandoned",
                    &orig.id,
                    &format!("人工放弃剩余任务（已确认 {confirmed}/{total_pages} 张）：{note}"),
                )?;
                splice_out_job_dependency(&tx, &orig.id)?;
                if let Some(bid) = orig.batch_id.as_deref() {
                    super::dynamic::maybe_drop_remainder_on_abandon_tx(&tx, bid, &orig.id)?;
                }
                super::dynamic::schedule_dynamic_batches_tx(&tx, at, None)?;
            }
            let batch = match &orig.batch_id {
                Some(bid) => batch_summary_conn(&tx, bid)?,
                None => None,
            };
            tx.commit()?;
            return Ok(Some(RecoverOutcome {
                original_job: orig,
                continuation_job: None,
                continuation_jobs: Vec::new(),
                target_printer_name: None,
                created: false,
                batch,
            }));
        }

        let resume_from = req.resume_from_page.context("缺少续打起始张")?;
        ensure!(
            (1..=total_pages).contains(&resume_from),
            "续打起始张须在 1–{total_pages} 之间"
        );
        let confirmed = req.confirmed_pages.unwrap_or(resume_from - 1);
        ensure!(confirmed <= total_pages, "已确认张数超出任务总张数");

        let default_strategy = self.scheduling_strategy_conn(&tx)?;
        let batch_meta_opt = match &orig.batch_id {
            Some(bid) => load_batch_meta(&tx, bid)?,
            None => None,
        };
        let original_printer = load_printer(&tx, &orig.printer_id)?;
        let origin = extract_origin(
            &orig,
            original_printer.as_ref(),
            batch_meta_opt.as_ref().map(|m| m.strategy),
            default_strategy,
        );
        let loads = loads_excluding(&tx, Some(&orig.id))?;
        let orig_payload: Vec<u8> =
            tx.query_row("SELECT payload FROM jobs WHERE id=?1", [&orig.id], |r| {
                r.get(0)
            })?;
        let orig_records = load_or_backfill_job_page_records(
            &tx,
            &orig,
            original_printer.as_ref(),
            &orig_payload,
        )?;
        let plan_ctx = RecoveryPlanContext {
            conn: &tx,
            orig_payload: &orig_payload,
            orig_records: orig_records.as_deref(),
            batch_meta: batch_meta_opt.as_ref(),
            resume_from,
        };

        let (target_printer, new_jobs, audit_action, audit_detail) = if req.action == "retry" {
            let eval = evaluate_original_printer(
                &orig,
                &origin,
                original_printer.as_ref(),
                &loads,
                config,
                &plan_ctx,
            );
            ensure!(
                eval.can_retry,
                "原设备当前不可重试：{}",
                eval.reasons.join("；")
            );
            let target = original_printer.expect("can_retry guarantees printer exists");
            if let Some(expected_fp) = &req.target_fingerprint {
                ensure!(
                    target.config.target_fingerprint() == *expected_fp,
                    "原设备配置已变化，请刷新后重试"
                );
            }
            let mut chunks = if let Some(native) = &orig.native {
                let (source_pages, slice, cont_settings) =
                    build_same_payload_slice(&target, &orig, &orig_payload, resume_from, true)?;
                build_continuation_native_chunks(
                    &orig,
                    &target,
                    &source_pages,
                    &slice,
                    &cont_settings,
                    origin.strategy,
                    native.media_signature.clone(),
                    resume_from,
                    "retry",
                    orig_records.as_deref(),
                    true,
                    req.confirm_cut_changes,
                    at,
                )?
            } else {
                vec![build_continuation_legacy(
                    &orig,
                    &target,
                    &orig_payload,
                    resume_from,
                    at,
                )?]
            };
            for (job, _, _) in &mut chunks {
                job.priority = orig.priority;
            }
            let detail = format!(
                "从第 {resume_from}/{total_pages} 张起在 {} 续打",
                target.config.name
            );
            (target, chunks, "job.recovery_retry", detail)
        } else {
            // switch_printer (either atomic automatic allocation or explicit manual target).
            ensure!(orig.native.is_some(), "该任务不支持换机继续");
            let batch_variants = match &orig.batch_id {
                Some(bid) => load_batch_variants_meta(&tx, bid)?,
                None => Vec::new(),
            };
            let (target, eval) = if req.auto_assign {
                let candidates = evaluate_switch_candidates(
                    &tx,
                    &orig,
                    &origin,
                    &loads,
                    &batch_variants,
                    config,
                    &plan_ctx,
                    at,
                )?;
                let best = candidates
                    .into_iter()
                    .find(|cand| cand.eligible)
                    .context("当前无可用替换设备")?;
                let target = load_printer(&tx, &best.printer_id)?.context("目标设备不存在")?;
                (target, best)
            } else {
                let target_id = req
                    .target_printer_id
                    .as_deref()
                    .context("请选择要切换的目标设备")?;
                ensure!(target_id != orig.printer_id, "换机继续须选择另一台设备");
                let target = load_printer(&tx, target_id)?.context("目标设备不存在")?;
                let eval = evaluate_switch_candidate(
                    &orig,
                    &origin,
                    &target,
                    &loads,
                    &batch_variants,
                    config,
                    &plan_ctx,
                    at,
                );
                ensure!(eval.eligible, "目标设备不可用：{}", eval.reasons.join("；"));
                if let Some(expected_fp) = &req.target_fingerprint {
                    ensure!(
                        target.config.target_fingerprint() == *expected_fp,
                        "目标设备配置已变化，请刷新"
                    );
                }
                if let Some(expected_sig) = &req.media_signature {
                    ensure!(
                        eval.media_signature.as_deref() == Some(expected_sig.as_str()),
                        "目标设备耗材已变化，请刷新"
                    );
                }
                (target, eval)
            };
            let target_sig = eval
                .media_signature
                .clone()
                .context("目标设备耗材状态不完整")?;

            let (source_pages, slice, base_settings): (Vec<Vec<u8>>, Vec<usize>, PrintSettings) =
                if eval.reuse_mode == "same_payload" {
                    build_same_payload_slice(&target, &orig, &orig_payload, resume_from, false)?
                } else if eval.reuse_mode == "batch_variant" {
                    let vid = eval
                        .variant_id
                        .as_deref()
                        .context("批次数据缺失，请重新提交")?;
                    build_batch_variant_slice(
                        &tx,
                        &orig,
                        batch_meta_opt.as_ref(),
                        vid,
                        resume_from,
                    )?
                } else {
                    anyhow::bail!("设备参数不同，请回编辑重提");
                };

            let mut chunks = build_continuation_native_chunks(
                &orig,
                &target,
                &source_pages,
                &slice,
                &base_settings,
                origin.strategy,
                Some(target_sig),
                resume_from,
                "switch_printer",
                orig_records.as_deref(),
                eval.reuse_mode == "same_payload",
                req.confirm_cut_changes,
                at,
            )?;
            for (job, _, _) in &mut chunks {
                job.priority = orig.priority;
            }
            let from_name = original_printer
                .as_ref()
                .map_or("原设备", |p| p.config.name.as_str());
            let detail = format!(
                "{}换机：从第 {resume_from}/{total_pages} 张由 {} 转至 {}",
                if req.auto_assign { "自动" } else { "人工" },
                from_name,
                target.config.name
            );
            (target, chunks, "job.recovery_switch", detail)
        };

        ensure!(!new_jobs.is_empty(), "续打任务生成失败");
        let chunk_ids: Vec<String> = new_jobs.iter().map(|(j, _, _)| j.id.clone()).collect();
        let old_status = orig.status.clone();
        orig.status = "failed".into();
        orig.updated_at = at;
        orig.detail = Some(if req.action == "retry" {
            format!("已重试（从第 {resume_from}/{total_pages} 张继续）")
        } else {
            format!(
                "已换机续打（从第 {resume_from}/{total_pages} 张转至 {}）",
                target_printer.config.name
            )
        });
        let rec = orig.recovery_mut();
        rec.handled_action = Some(req.action.clone());
        rec.handled_at = Some(at);
        rec.continuation_job_id = chunk_ids.first().cloned();
        if chunk_ids.len() > 1 {
            rec.continuation_job_ids = chunk_ids;
        }
        rec.confirmed_completed_pages = Some(confirmed);

        save_job(&tx, &orig)?;
        if old_status != orig.status {
            bump(&tx)?;
        }
        let use_orig_slot =
            orig.queue_order > 0 && (has_dependents(&tx, &orig.id)? || req.action == "retry");
        let base_slot = if use_orig_slot {
            Some(reserve_queue_slots_after(
                &tx,
                orig.queue_order,
                new_jobs.len(),
            )?)
        } else {
            None
        };
        let mut inserted_jobs = Vec::with_capacity(new_jobs.len());
        let mut inserted_ids = Vec::with_capacity(new_jobs.len());
        for (idx, (cont_job, cont_payload, chunk_records)) in new_jobs.into_iter().enumerate() {
            let chunk_idem = if idx == 0 {
                req.idempotency_key.clone()
            } else {
                format!("{}#part-{idx}", req.idempotency_key)
            };
            let explicit_order = base_slot.map(|base| base + idx as i64);
            let inserted = insert_queued_job_with_order(
                &tx,
                cont_job,
                &cont_payload,
                &chunk_idem,
                &fingerprint,
                explicit_order,
            )?;
            save_job_page_records(&tx, &inserted.id, &chunk_records)?;
            audit(&tx, "job.queued", &inserted.id, &inserted.name)?;
            inserted_ids.push(inserted.id.clone());
            inserted_jobs.push(inserted);
        }
        chain_continuation_dependencies(&tx, &orig.id, &inserted_ids)?;
        audit(&tx, audit_action, &orig.id, &audit_detail)?;
        super::dynamic::schedule_dynamic_batches_tx(&tx, at, None)?;
        let batch = match &orig.batch_id {
            Some(bid) => batch_summary_conn(&tx, bid)?,
            None => None,
        };
        tx.commit()?;
        let primary_continuation = inserted_jobs.first().cloned();
        Ok(Some(RecoverOutcome {
            original_job: orig,
            continuation_job: primary_continuation,
            continuation_jobs: inserted_jobs,
            target_printer_name: Some(target_printer.config.name),
            created: true,
            batch,
        }))
    }
}

type BuiltContinuationChunk = (Job, Vec<u8>, Vec<EncodedPageRecord>);

#[allow(clippy::too_many_arguments)]
fn build_continuation_native_chunks(
    orig: &Job,
    target: &Printer,
    source_pages: &[Vec<u8>],
    slice: &[usize],
    base_settings: &PrintSettings,
    strategy: SchedulingStrategy,
    media_signature: Option<String>,
    resume_from: usize,
    mode: &str,
    orig_records: Option<&[EncodedPageRecord]>,
    verify_pixels: bool,
    confirm_cut_changes: bool,
    at: i64,
) -> Result<Vec<BuiltContinuationChunk>> {
    let orig_native = orig.native.as_ref().context("任务数据不完整")?;
    let planned_chunks = plan_recovery_continuation_chunks(
        target,
        source_pages,
        slice,
        base_settings,
        strategy,
        mode == "retry",
    )?;
    let cmp = compare_recovery_chunks(orig_records, &planned_chunks, resume_from, verify_pixels);
    enforce_recovery_comparison(cmp.as_ref(), confirm_cut_changes)?;
    print_profiles::validate_media_signature(target, media_signature.as_deref())?;
    let base_name = orig.name.trim_end_matches("（续打）");
    let mut built = Vec::with_capacity(planned_chunks.len());
    for chunk in planned_chunks {
        let dev_plan = chunk.encoding;
        let mat_pages: Vec<Vec<u8>> = dev_plan
            .source_indices
            .iter()
            .map(|&i| source_pages[i].clone())
            .collect();
        let mat_copies = dev_plan.copies;
        let planned = dev_plan.plan;
        let chunk_records = planned.page_records;
        let cap = crate::imaging::job_color_capability(target, &planned.settings);
        let payload = native_payload::pack_for_capability(&mat_pages, cap)?;
        let chunk_resume_from = resume_from + chunk.offset;
        let chunk_end_local = chunk_resume_from + chunk.page_count - 1;
        let new_batch = orig_native.batch.as_ref().map(|b| BatchSegment {
            batch_id: b.batch_id.clone(),
            segment_index: b.segment_index,
            total_segments: b.total_segments,
            page_start: b.page_start + chunk_resume_from - 1,
            page_end: b.page_start + chunk_end_local - 1,
            batch_total_pages: b.batch_total_pages,
        });
        let suffix = match &new_batch {
            Some(b) => format!("（续打 {}-{}）", b.page_start, b.page_end),
            None => format!("（续打 第{chunk_resume_from}-{chunk_end_local}张）"),
        };
        let mut new_native = orig_native.clone();
        new_native.settings = planned.settings;
        new_native.source_pages = mat_pages.len();
        new_native.output_pages = planned.order.len();
        new_native.media_signature = media_signature.clone();
        new_native.batch = new_batch;
        new_native.confirmed_pages = None;
        new_native.recovery = Some(JobRecovery {
            resumed_from_job_id: Some(orig.id.clone()),
            resumed_from_page: Some(chunk_resume_from),
            mode: Some(mode.into()),
            ..Default::default()
        });
        new_native.assignment = Some(json!({
            "dispatch_mode": if mode == "switch_printer" { "pool" } else { "fixed" },
            "scheduling_strategy": strategy,
            "selected_printer_id": target.id,
            "reason": if mode == "switch_printer" {
                format!("人工换机续打（自第 {chunk_resume_from} 张）")
            } else {
                format!("人工重试续打（自第 {chunk_resume_from} 张）")
            },
            "allocated_at": at,
            "snapshot": profile_snapshot(target, &planned.profile, strategy),
        }));
        let cont = Job {
            id: uuid::Uuid::new_v4().to_string(),
            printer_id: target.id.clone(),
            name: suffixed_job_name(base_name, &suffix),
            document_format: native_payload::MIME.into(),
            copies: i32::from(mat_copies),
            status: "queued".into(),
            created_at: at,
            updated_at: at,
            remote_job_id: None,
            detail: None,
            payload_sha256: digest_hex(&payload),
            payload_bytes: payload.len(),
            target_fingerprint: target.config.target_fingerprint(),
            recovery: None,
            native: Some(new_native),
            priority: orig.priority,
            queue_order: 0,
            batch_id: orig.batch_id.clone(),
        };
        built.push((cont, payload, chunk_records));
    }
    Ok(built)
}

fn build_continuation_legacy(
    orig: &Job,
    target: &Printer,
    payload: &[u8],
    resume_from: usize,
    at: i64,
) -> Result<BuiltContinuationChunk> {
    let total = orig.copies.max(1) as usize;
    let remaining = (total - (resume_from - 1)) as i32;
    ensure!(remaining >= 1, "剩余份数无效");
    let copies = if target.config.adapter == "ipp" {
        remaining
    } else {
        1
    };
    let cont = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: target.id.clone(),
        name: suffixed_job_name(&orig.name, "（续打）"),
        document_format: orig.document_format.clone(),
        copies,
        status: "queued".into(),
        created_at: at,
        updated_at: at,
        remote_job_id: None,
        detail: None,
        payload_sha256: orig.payload_sha256.clone(),
        payload_bytes: payload.len(),
        target_fingerprint: target.config.target_fingerprint(),
        recovery: None,
        native: None,
        priority: orig.priority,
        queue_order: 0,
        batch_id: orig.batch_id.clone(),
    };
    Ok((cont, payload.to_vec(), Vec::new()))
}
