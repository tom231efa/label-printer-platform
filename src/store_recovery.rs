//! Manual recovery candidate evaluation for failed or uncertain jobs and batch segments.
pub(super) use super::recovery_switch::{evaluate_switch_candidate, evaluate_switch_candidates};
use super::{
    Store,
    batch::{batch_summary_conn, load_batch_meta, load_batch_variants_meta},
    load_job, load_printer,
    page_records::{compare_recovery_chunks, load_or_backfill_job_page_records},
    queue::loads_excluding,
    recovery_exec::build_same_payload_slice,
};
use crate::{
    config::Config,
    model::{Job, Printer, now},
    native_encoding_plan::plan_recovery_continuation_chunks,
    native_pool::{BatchProgressSummary, NativeBatchMeta},
    print_profiles,
    print_settings::JobSourceRef,
    protocol::page_record::{EncodedPageRecord, RecoveryRecordComparison},
    scheduling::{self, SchedulingStrategy},
    supplies::{self, NormalizedMediaColors},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoverRequest {
    /// "retry" | "switch_printer" | "abandon"
    pub action: String,
    #[serde(default)]
    pub auto_assign: bool,
    #[serde(default)]
    pub resume_from_page: Option<usize>,
    #[serde(default)]
    pub confirmed_pages: Option<usize>,
    #[serde(default)]
    pub target_printer_id: Option<String>,
    #[serde(default)]
    pub target_fingerprint: Option<String>,
    #[serde(default)]
    pub media_signature: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// Operator explicit acknowledgement when the target device cannot express the original
    /// job's exact cut positions (e.g. mandatory chunk-end cut or switch-device cut change).
    #[serde(default)]
    pub confirm_cut_changes: bool,
    pub idempotency_key: String,
}

/// Validates request-level invariants for manual recovery before any database work runs.
pub fn validate_recover_request(req: &RecoverRequest) -> Result<()> {
    ensure!(
        matches!(req.action.as_str(), "retry" | "switch_printer" | "abandon"),
        "不支持该操作"
    );
    ensure!(
        (8..=128).contains(&req.idempotency_key.len())
            && req
                .idempotency_key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "请求编号无效"
    );
    if let Some(note) = &req.note {
        ensure!(
            note.len() <= 500 && !note.chars().any(char::is_control),
            "备注无效"
        );
    }
    if req.auto_assign {
        ensure!(req.action == "switch_printer", "仅换机继续支持自动分配");
        ensure!(
            req.target_printer_id.is_none()
                && req.target_fingerprint.is_none()
                && req.media_signature.is_none(),
            "自动分配不能同时指定设备"
        );
    } else if req.action == "switch_printer" {
        ensure!(
            req.target_printer_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty()),
            "请选择要切换的目标设备"
        );
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct OriginalPrinterRecovery {
    pub printer_id: String,
    pub name: String,
    pub status: String,
    pub can_retry: bool,
    pub reasons: Vec<String>,
    pub target_fingerprint: Option<String>,
    pub media_signature: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_cut_confirmation: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut_comparison: Option<RecoveryRecordComparison>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwitchCandidate {
    pub printer_id: String,
    pub name: String,
    pub model: String,
    pub adapter: String,
    pub status: String,
    pub eligible: bool,
    pub reasons: Vec<String>,
    pub queue_pages: u64,
    pub queued_jobs: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oldest_queued_at: Option<i64>,
    /// "same_payload" | "batch_variant" | "needs_rerender" | "ineligible"
    pub reuse_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variant_id: Option<String>,
    pub needs_rerender: bool,
    pub target_fingerprint: String,
    pub media_signature: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_cut_confirmation: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut_comparison: Option<RecoveryRecordComparison>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoveryOptions {
    pub job: Job,
    pub can_recover: bool,
    pub already_handled: bool,
    pub is_native: bool,
    pub total_pages: usize,
    pub confirmed_pages: usize,
    pub confirmed_known: bool,
    /// True only when the backend confirmed zero pages were transmitted (pre-start/preflight failure).
    pub confirmed_unsent: bool,
    pub default_resume_page: usize,
    pub evaluated_resume_page: usize,
    pub page_start_global: usize,
    pub page_end_global: usize,
    pub strategy: SchedulingStrategy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<BatchProgressSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<JobSourceRef>,
    pub original_printer: OriginalPrinterRecovery,
    pub candidates: Vec<SwitchCandidate>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoverOutcome {
    pub original_job: Job,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation_job: Option<Job>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub continuation_jobs: Vec<Job>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_printer_name: Option<String>,
    pub created: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<BatchProgressSummary>,
}

pub(super) struct JobOriginMeta {
    pub(super) strategy: SchedulingStrategy,
    pub(super) adapter: String,
    pub(super) model: String,
    pub(super) width_mm: Option<f64>,
    pub(super) media_color: Option<NormalizedMediaColors>,
    pub(super) profile_key: Option<String>,
    pub(super) media_signature: Option<String>,
}

pub(super) fn push_unique(reasons: &mut Vec<String>, reason: impl Into<String>) {
    let text = reason.into();
    if !reasons.contains(&text) {
        reasons.push(text);
    }
}

pub(super) fn already_handled(c: &rusqlite::Connection, job: &Job) -> Result<bool> {
    if job.recovery().is_some_and(|r| r.handled_action.is_some()) {
        return Ok(true);
    }
    // Older generic jobs recorded recovery only in the durable audit trail.
    if job.native.is_none() && job.status == "failed" {
        return Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM audit WHERE subject=?1
             AND action IN ('job.recovery_retry','job.recovery_abandoned'))",
            [&job.id],
            |row| row.get(0),
        )?);
    }
    Ok(false)
}

fn confirmed_unsent(
    c: &rusqlite::Connection,
    job: &Job,
    confirmed_known: bool,
    confirmed_pages: usize,
) -> Result<bool> {
    if job.status != "failed" || !confirmed_known || confirmed_pages != 0 {
        return Ok(false);
    }
    let has_preflight_fail: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM audit WHERE subject=?1 AND action='job.preflight_failed')",
        [&job.id],
        |row| row.get(0),
    )?;
    if !has_preflight_fail {
        return Ok(false);
    }
    let has_send_or_uncertain: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM audit WHERE subject=?1
         AND action IN ('job.submission','job.uncertain','job.interrupted','job.worker_panic','job.device_status'))",
        [&job.id],
        |row| row.get(0),
    )?;
    Ok(!has_send_or_uncertain)
}

pub(super) fn extract_origin(
    job: &Job,
    original_printer: Option<&Printer>,
    batch_strategy: Option<SchedulingStrategy>,
    default_strategy: SchedulingStrategy,
) -> JobOriginMeta {
    let native = job.native.as_ref();
    let assignment = native.and_then(|n| n.assignment.as_ref());
    let snap = assignment.and_then(|a| a.get("snapshot"));
    let strategy = assignment
        .and_then(|a| a.get("scheduling_strategy"))
        .and_then(Value::as_str)
        .and_then(SchedulingStrategy::parse)
        .or_else(|| {
            snap.and_then(|s| s.get("scheduling_strategy"))
                .and_then(Value::as_str)
                .and_then(SchedulingStrategy::parse)
        })
        .or(batch_strategy)
        .unwrap_or(default_strategy);
    let adapter = snap
        .and_then(|s| s.get("adapter"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| original_printer.map(|p| p.config.adapter.clone()))
        .unwrap_or_default();
    let model = snap
        .and_then(|s| s.get("model"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| original_printer.map(|p| p.config.model.clone()))
        .unwrap_or_default();
    let width_mm = snap
        .and_then(|s| s.get("width_mm"))
        .and_then(Value::as_f64)
        .or_else(|| original_printer.and_then(supplies::reported_width_mm))
        .or_else(|| {
            original_printer.and_then(|p| {
                p.config
                    .media_width_mm
                    .map(|w| crate::models::width_mm(&p.config.adapter, w))
            })
        });
    let media_color = snap
        .and_then(|s| s.get("media_color"))
        .and_then(|v| serde_json::from_value::<NormalizedMediaColors>(v.clone()).ok())
        .or_else(|| original_printer.and_then(supplies::normalized_colors));
    let profile_key = snap
        .and_then(|s| s.get("profile_key"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            let p = original_printer?;
            let n = native?;
            let mut settings = n.settings.clone();
            print_profiles::adapt_for_model(p, &mut settings);
            print_profiles::profile(p, &settings)
                .ok()
                .map(|prof| scheduling::profile_key(&prof))
        });
    JobOriginMeta {
        strategy,
        adapter,
        model,
        width_mm,
        media_color,
        profile_key,
        media_signature: native.and_then(|n| n.media_signature.clone()),
    }
}

pub(super) struct RecoveryPlanContext<'a> {
    pub(super) conn: &'a rusqlite::Connection,
    pub(super) orig_payload: &'a [u8],
    pub(super) orig_records: Option<&'a [EncodedPageRecord]>,
    pub(super) batch_meta: Option<&'a NativeBatchMeta>,
    pub(super) resume_from: usize,
}

pub(super) fn evaluate_original_printer(
    job: &Job,
    origin: &JobOriginMeta,
    printer: Option<&Printer>,
    loads: &std::collections::BTreeMap<String, scheduling::QueueLoad>,
    config: &Config,
    ctx: &RecoveryPlanContext<'_>,
) -> OriginalPrinterRecovery {
    let Some(p) = printer else {
        return OriginalPrinterRecovery {
            printer_id: job.printer_id.clone(),
            name: "已删除设备".into(),
            status: "missing".into(),
            can_retry: false,
            reasons: vec!["原设备已删除".into()],
            target_fingerprint: None,
            media_signature: None,
            requires_cut_confirmation: false,
            cut_comparison: None,
        };
    };
    let mut reasons = Vec::new();
    if !p.config.enabled {
        push_unique(&mut reasons, "设备已停用");
    }
    if config.printer(&p.config).is_err() {
        push_unique(&mut reasons, "设备配置无效");
    }
    let raw_ready = p.config.adapter == "raw_tcp" && p.status == "port_ready";
    if p.status != "ready" && !raw_ready {
        let label = p.capabilities["device_state"]["label"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "就绪")
            .unwrap_or_else(|| crate::model::printer_status_zh(&p.status));
        push_unique(&mut reasons, format!("设备未就绪：{label}"));
    }
    if p.last_error.is_some() {
        push_unique(&mut reasons, "上次同步失败");
    }
    let fp = p.config.target_fingerprint();
    if fp != job.target_fingerprint {
        push_unique(&mut reasons, "设备配置已变化");
    }
    if loads.get(&p.id).is_some_and(|l| l.unsettled_jobs > 0) {
        push_unique(&mut reasons, "设备有其他未完成任务");
    }
    let sig = print_profiles::media_signature(p).ok().flatten();
    let mut cut_comparison = None;
    let mut requires_cut_confirmation = false;
    if let Some(native) = &job.native {
        if let Err(err) =
            print_profiles::validate_media_signature(p, native.media_signature.as_deref())
        {
            push_unique(&mut reasons, err.to_string());
        }
        let mut orig_settings = native.settings.clone();
        print_profiles::adapt_for_model(p, &mut orig_settings);
        if let Err(err) = print_profiles::validate_media(p, &orig_settings) {
            push_unique(&mut reasons, format!("耗材不满足：{err}"));
        }
        match build_same_payload_slice(p, job, ctx.orig_payload, ctx.resume_from, true).and_then(
            |(pages, slice, cont_settings)| {
                plan_recovery_continuation_chunks(
                    p,
                    &pages,
                    &slice,
                    &cont_settings,
                    origin.strategy,
                    true,
                )
            },
        ) {
            Ok(chunks) => {
                if let Some(cmp) =
                    compare_recovery_chunks(ctx.orig_records, &chunks, ctx.resume_from, true)
                {
                    if cmp.page_count_mismatch || !cmp.pixel_mismatch_pages.is_empty() {
                        push_unique(&mut reasons, "续打内容与原任务不一致，请回编辑重新提交");
                    } else if cmp.only_cut_differences() {
                        requires_cut_confirmation = true;
                        cut_comparison = Some(cmp);
                    }
                }
            }
            Err(err) => push_unique(&mut reasons, err.to_string()),
        }
    } else if ctx.orig_payload.is_empty() {
        push_unique(&mut reasons, "任务数据不可用");
    }
    OriginalPrinterRecovery {
        printer_id: p.id.clone(),
        name: p.config.name.clone(),
        status: p.status.clone(),
        can_retry: reasons.is_empty(),
        reasons,
        target_fingerprint: Some(fp),
        media_signature: sig,
        requires_cut_confirmation,
        cut_comparison,
    }
}

impl Store {
    pub fn recovery_options(
        &self,
        job_id: &str,
        resume_from_page: Option<usize>,
        config: &Config,
    ) -> Result<Option<RecoveryOptions>> {
        let c = self.lock()?;
        let Some(job) = load_job(&c, job_id)? else {
            return Ok(None);
        };
        let default_strategy = self.scheduling_strategy_conn(&c)?;
        let already_handled = already_handled(&c, &job)?;
        let can_recover = !already_handled
            && matches!(
                job.status.as_str(),
                "needs_review" | "failed" | "submitted_unconfirmed"
            );
        let is_native = job.native.is_some();
        let total_pages = job
            .native
            .as_ref()
            .map_or(job.copies.max(1) as usize, |n| n.output_pages.max(1));
        let confirmed = job.confirmed_pages();
        let confirmed_known = confirmed.is_some();
        let confirmed_pages = confirmed.unwrap_or(0).min(total_pages);
        let confirmed_unsent = confirmed_unsent(&c, &job, confirmed_known, confirmed_pages)?;
        let default_resume_page = if confirmed_pages < total_pages {
            confirmed_pages + 1
        } else {
            total_pages
        };
        let evaluated_resume_page = match resume_from_page {
            Some(page) => {
                ensure!(
                    (1..=total_pages).contains(&page),
                    "续打起始张须在 1–{total_pages} 之间"
                );
                page
            }
            None => default_resume_page,
        };
        let (page_start_global, page_end_global) = job
            .native
            .as_ref()
            .and_then(|n| n.batch.as_ref())
            .map_or((1, total_pages), |b| (b.page_start, b.page_end));

        let batch_meta = match &job.batch_id {
            Some(bid) => load_batch_meta(&c, bid)?,
            None => None,
        };
        let original = load_printer(&c, &job.printer_id)?;
        let origin = extract_origin(
            &job,
            original.as_ref(),
            batch_meta.as_ref().map(|m| m.strategy),
            default_strategy,
        );
        let loads = loads_excluding(&c, Some(&job.id))?;
        let orig_payload: Vec<u8> =
            c.query_row("SELECT payload FROM jobs WHERE id=?1", [&job.id], |r| {
                r.get(0)
            })?;
        let orig_records =
            load_or_backfill_job_page_records(&c, &job, original.as_ref(), &orig_payload)?;
        let plan_ctx = RecoveryPlanContext {
            conn: &c,
            orig_payload: &orig_payload,
            orig_records: orig_records.as_deref(),
            batch_meta: batch_meta.as_ref(),
            resume_from: evaluated_resume_page,
        };
        let original_printer =
            evaluate_original_printer(&job, &origin, original.as_ref(), &loads, config, &plan_ctx);

        let batch = match &job.batch_id {
            Some(bid) => batch_summary_conn(&c, bid)?,
            None => None,
        };
        let batch_variants = match &job.batch_id {
            Some(bid) => load_batch_variants_meta(&c, bid)?,
            None => Vec::new(),
        };

        let at = now();
        let candidates = evaluate_switch_candidates(
            &c,
            &job,
            &origin,
            &loads,
            &batch_variants,
            config,
            &plan_ctx,
            at,
        )?;

        Ok(Some(RecoveryOptions {
            source_ref: job.native.as_ref().and_then(|n| n.source_ref.clone()),
            job,
            can_recover,
            already_handled,
            is_native,
            total_pages,
            confirmed_pages,
            confirmed_known,
            confirmed_unsent,
            default_resume_page,
            evaluated_resume_page,
            page_start_global,
            page_end_global,
            strategy: origin.strategy,
            batch,
            original_printer,
            candidates,
        }))
    }
}
