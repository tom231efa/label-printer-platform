//! Atomic fixed-target and single-device-pool native job enqueue with live device
//! re-verification and `plan_fingerprint` enforcement inside `Store::lock()?`.
use super::{
    Store, audit, load_printer,
    queue::{PoolEnqueueResult, insert_queued_job, loads},
};
use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::{Job, now},
    native_encoding_plan::plan_device_whole_job,
    native_plan_fingerprint::{PlanChangedError, verify_single_segment_fingerprint},
    print_profiles,
    scheduling::{self, EvaluationInput, SchedulingStrategy, Target},
};
use anyhow::{Context, Result, ensure};
use rusqlite::OptionalExtension;
use serde_json::json;

impl Store {
    /// Atomically verifies the live fixed target printer, re-computes its concrete encoding plan
    /// and `plan_fingerprint` under `self.lock()?`, and enqueues the job only when the live plan
    /// still matches `expected_plan_fingerprint` (when supplied).
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_native_fixed(
        &self,
        job: Job,
        pages: &[Vec<u8>],
        payload: &[u8],
        key: &str,
        fingerprint: &str,
        expected_plan_fingerprint: Option<&str>,
    ) -> Result<Option<(Job, bool)>> {
        let c = self.lock()?;
        let existing: Option<(String, String)> = c
            .query_row(
                "SELECT data,fingerprint FROM jobs WHERE idem=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((data, old)) = existing {
            return if old == fingerprint {
                Ok(Some((serde_json::from_str(&data)?, false)))
            } else {
                Ok(None)
            };
        }

        let live = match load_printer(&c, &job.printer_id)? {
            Some(p) => p,
            None => {
                return if expected_plan_fingerprint.is_some() {
                    Err(PlanChangedError::err())
                } else {
                    anyhow::bail!("目标设备不存在")
                };
            }
        };
        let native = job.native.as_ref().context("任务数据不完整")?;
        let copies_u16 = u16::try_from(job.copies)?;

        let state_check = (|| -> Result<_> {
            ensure!(
                live.config.target_fingerprint() == job.target_fingerprint,
                "设备配置已变化，请重新预览"
            );
            crate::native_api::ensure_fixed_ready(&live)?;
            print_profiles::validate_media_signature(&live, native.media_signature.as_deref())?;
            plan_device_whole_job(
                &live,
                pages,
                copies_u16,
                native.settings.clone(),
                false,
                true,
            )
        })();

        let dev_plan = match state_check {
            Ok(plan) => plan,
            Err(err) => {
                return if expected_plan_fingerprint.is_some() {
                    Err(PlanChangedError::err())
                } else {
                    Err(err)
                };
            }
        };

        verify_single_segment_fingerprint(
            expected_plan_fingerprint,
            &dev_plan.plan.order,
            &live,
            &dev_plan,
        )?;

        let tx = c.unchecked_transaction()?;
        let inserted = insert_queued_job(&tx, job, payload, key, fingerprint)?;
        super::page_records::save_job_page_records(&tx, &inserted.id, &dev_plan.plan.page_records)?;
        audit(&tx, "job.queued", &inserted.id, &inserted.name)?;
        tx.commit()?;
        Ok(Some((inserted, true)))
    }

    /// Selection, queue load and insertion are atomic with respect to all other
    /// enqueue/claim/reorder operations in this process. No network occurs here.
    pub fn enqueue_native_pool(
        &self,
        job: Job,
        payload: &[u8],
        key: &str,
        fingerprint: &str,
        targets: &[Target],
        strategy: SchedulingStrategy,
    ) -> Result<Option<PoolEnqueueResult>> {
        self.enqueue_native_pool_verified(
            job,
            payload,
            key,
            fingerprint,
            targets,
            strategy,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_native_pool_with_capacity(
        &self,
        job: Job,
        payload: &[u8],
        key: &str,
        fingerprint: &str,
        targets: &[Target],
        strategy: SchedulingStrategy,
        capacity: Option<&PoolCapacitySnapshot>,
    ) -> Result<Option<PoolEnqueueResult>> {
        self.enqueue_native_pool_verified(
            job,
            payload,
            key,
            fingerprint,
            targets,
            strategy,
            capacity,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_native_pool_verified(
        &self,
        mut job: Job,
        payload: &[u8],
        key: &str,
        fingerprint: &str,
        targets: &[Target],
        strategy: SchedulingStrategy,
        capacity: Option<&PoolCapacitySnapshot>,
        expected_plan_fingerprint: Option<&str>,
    ) -> Result<Option<PoolEnqueueResult>> {
        let c = self.lock()?;
        let existing: Option<(String, String)> = c
            .query_row(
                "SELECT data,fingerprint FROM jobs WHERE idem=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((data, old)) = existing {
            return if old == fingerprint {
                Ok(Some(PoolEnqueueResult {
                    job: serde_json::from_str(&data)?,
                    created: false,
                    scheduling: None,
                }))
            } else {
                Ok(None)
            };
        }
        ensure!(!targets.is_empty(), "缺少候选设备配置");
        let reference = match load_printer(&c, &job.printer_id)? {
            Some(p) => p,
            None => {
                return if expected_plan_fingerprint.is_some() {
                    Err(PlanChangedError::err())
                } else {
                    anyhow::bail!("基准设备不存在，请重新预览")
                };
            }
        };
        if reference.config.target_fingerprint() != job.target_fingerprint {
            return if expected_plan_fingerprint.is_some() {
                Err(PlanChangedError::err())
            } else {
                anyhow::bail!("基准设备配置已变化，请重新预览")
            };
        }
        let native = job.native.as_ref().context("打印池不支持该任务类型")?;
        let signature = native
            .media_signature
            .as_deref()
            .filter(|s| !s.is_empty())
            .context("缺少基准耗材状态，请先同步")?;
        let mut printers = Vec::with_capacity(targets.len());
        for target in targets {
            if let Some(p) = load_printer(&c, &target.printer_id)? {
                printers.push(p);
            }
        }
        let at = now();
        let mut plan = scheduling::evaluate(EvaluationInput {
            reference: &reference,
            settings: &native.settings,
            confirmed_signature: signature,
            printers: &printers,
            loads: &loads(&c)?,
            frozen: Some(targets),
            strategy,
            at,
        })?;
        let copies_u16 = u16::try_from(job.copies)?;
        let selected_plan = match crate::native_encoding_plan::screen_single_device_pool_packed(
            &printers,
            &mut plan,
            payload,
            &native.settings,
            copies_u16,
            capacity,
        ) {
            Ok((_, sel)) => sel,
            Err(err) => {
                return if expected_plan_fingerprint.is_some() {
                    Err(PlanChangedError::err())
                } else {
                    Err(err)
                };
            }
        };
        let Some(selected_id) = plan.selected_printer_id.as_deref() else {
            return if expected_plan_fingerprint.is_some() {
                Err(PlanChangedError::err())
            } else {
                anyhow::bail!(
                    "当前无可用设备：{}",
                    plan.candidates
                        .iter()
                        .map(|c| format!("{}：{}", c.name, c.reasons.join("；")))
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            };
        };
        let selected = printers
            .iter()
            .find(|p| p.id == selected_id)
            .context("选中设备不存在")?;
        let selected_target = targets
            .iter()
            .find(|t| t.printer_id == selected_id)
            .context("选中设备配置缺失，请重新预览")?;
        let selected_load = plan
            .candidates
            .iter()
            .find(|c| c.printer_id == selected_id)
            .context("选中设备状态缺失，请重试")?;
        let dev_plan = selected_plan.context("选中设备编码计划缺失，请重新预览")?;
        let unpacked_pages = crate::native_payload::unpack(payload)?;
        let global_order = crate::print_settings::output_order(
            unpacked_pages.len(),
            copies_u16,
            &native.settings,
        )?;
        verify_single_segment_fingerprint(
            expected_plan_fingerprint,
            &global_order,
            selected,
            &dev_plan,
        )?;
        let is_identity_slice = dev_plan.source_indices.len() == unpacked_pages.len()
            && dev_plan
                .source_indices
                .iter()
                .enumerate()
                .all(|(pos, &idx)| pos == idx);
        let materialized_payload: std::borrow::Cow<'_, [u8]> = if is_identity_slice {
            std::borrow::Cow::Borrowed(payload)
        } else {
            let seg_pages: Vec<Vec<u8>> = dev_plan
                .source_indices
                .iter()
                .map(|&idx| unpacked_pages[idx].to_vec())
                .collect();
            std::borrow::Cow::Owned(crate::native_payload::pack(&seg_pages)?)
        };
        job.printer_id = selected.id.clone();
        job.copies = i32::from(dev_plan.copies);
        job.target_fingerprint = selected.config.target_fingerprint();
        job.payload_sha256 = crate::model::digest_hex(&materialized_payload);
        job.payload_bytes = materialized_payload.len();
        let native_mut = job.native.as_mut().expect("native metadata checked");
        native_mut.source_pages = dev_plan.source_indices.len();
        native_mut.output_pages = dev_plan.plan.order.len();
        native_mut.settings = dev_plan.plan.settings;
        if strategy == SchedulingStrategy::WidthAndColor {
            // Freeze the selected peer's verified media signature and actual
            // media type so pre-print validation checks the real target before sending bytes.
            native_mut.media_signature = Some(selected_target.media_signature.clone());
        }
        let snapshot_profile = Some(dev_plan.plan.profile);
        native_mut.assignment = Some(json!({
            "dispatch_mode": "pool",
            "scheduling_strategy": strategy,
            "reference_printer_id": reference.id,
            "selected_printer_id": selected.id,
            "candidate_printer_ids": targets.iter().map(|t| &t.printer_id).collect::<Vec<_>>(),
            "authorized_targets": targets,
            "reason": plan.reason,
            "allocated_at": at,
            "queue_pages_at_assignment": selected_load.queue_pages,
            "queued_jobs_at_assignment": selected_load.queued_jobs,
            "max_status_age_seconds": scheduling::MAX_STATUS_AGE_SECONDS,
            "snapshot": snapshot_profile
                .as_ref()
                .map(|prof| crate::native_pool::profile_snapshot(selected, prof, strategy)),
        }));
        let tx = c.unchecked_transaction()?;
        let job = insert_queued_job(&tx, job, &materialized_payload, key, fingerprint)?;
        super::page_records::save_job_page_records(&tx, &job.id, &dev_plan.plan.page_records)?;
        audit(&tx, "job.pool_assigned", &job.id, &plan.reason)?;
        audit(&tx, "job.queued", &job.id, &job.name)?;
        tx.commit()?;
        Ok(Some(PoolEnqueueResult {
            job,
            created: true,
            scheduling: Some(plan),
        }))
    }
}
