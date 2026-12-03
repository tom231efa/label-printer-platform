//! Switch-printer candidate evaluation and ranking for manual job recovery.
use super::{
    page_records::compare_recovery_chunks,
    recovery::{JobOriginMeta, RecoveryPlanContext, SwitchCandidate, push_unique},
    recovery_exec::{build_batch_variant_slice, build_same_payload_slice},
};
use crate::{
    config::Config,
    model::{Job, Printer},
    native_encoding_plan::plan_recovery_continuation_chunks,
    native_pool::StoredVariantMeta,
    print_profiles,
    scheduling::{self, MAX_STATUS_AGE_SECONDS, SchedulingStrategy},
    supplies,
};
use anyhow::Result;

#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate_switch_candidate(
    job: &Job,
    origin: &JobOriginMeta,
    cand: &Printer,
    loads: &std::collections::BTreeMap<String, scheduling::QueueLoad>,
    batch_variants: &[StoredVariantMeta],
    config: &Config,
    ctx: &RecoveryPlanContext<'_>,
    at: i64,
) -> SwitchCandidate {
    let load = loads.get(&cand.id).cloned().unwrap_or_default();
    let fp = cand.config.target_fingerprint();
    let sig = print_profiles::media_signature(cand)
        .ok()
        .flatten()
        .filter(|s| !s.is_empty());
    let mut reasons = Vec::new();
    let Some(native) = &job.native else {
        return SwitchCandidate {
            printer_id: cand.id.clone(),
            name: cand.config.name.clone(),
            model: cand.config.model.clone(),
            adapter: cand.config.adapter.clone(),
            status: cand.status.clone(),
            eligible: false,
            reasons: vec!["该任务不支持换机继续".into()],
            queue_pages: load.queue_pages,
            queued_jobs: load.queued_jobs,
            oldest_queued_at: load.oldest_queued_at,
            reuse_mode: "ineligible".into(),
            variant_id: None,
            needs_rerender: false,
            target_fingerprint: fp,
            media_signature: sig,
            requires_cut_confirmation: false,
            cut_comparison: None,
        };
    };

    if !crate::models::supports_print_pool(&origin.adapter)
        || !crate::models::supports_print_pool(&cand.config.adapter)
    {
        push_unique(&mut reasons, "该机型暂不支持换机续打");
    }
    if !cand.config.enabled {
        push_unique(&mut reasons, "设备已停用");
    }
    if config.printer(&cand.config).is_err() {
        push_unique(&mut reasons, "设备配置无效");
    }
    if cand.status != "ready" {
        let label = cand.capabilities["device_state"]["label"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "就绪")
            .unwrap_or_else(|| crate::model::printer_status_zh(&cand.status));
        push_unique(&mut reasons, format!("设备未就绪：{label}"));
    }
    if cand.last_error.is_some() {
        push_unique(&mut reasons, "上次同步失败");
    }
    let age = cand.last_seen.map(|seen| at.saturating_sub(seen));
    if !age.is_some_and(|s| (0..=MAX_STATUS_AGE_SECONDS).contains(&s)) {
        push_unique(&mut reasons, "状态已过期，请重新同步");
    }
    if load.unsettled_jobs > 0 {
        push_unique(&mut reasons, "存在未完成任务");
    }
    if sig.is_none() {
        push_unique(&mut reasons, "耗材状态不完整");
    }

    let mut reuse_mode = "ineligible".to_owned();
    let mut variant_id = None;
    let mut needs_rerender = false;

    match origin.strategy {
        SchedulingStrategy::ModelAndMedia => {
            if cand.config.adapter != origin.adapter || cand.config.model != origin.model {
                push_unique(&mut reasons, "型号不同");
            }
            if origin.media_signature.is_none() || sig != origin.media_signature {
                push_unique(&mut reasons, "耗材与基准不同");
            }
            let mut cand_settings = native.settings.clone();
            print_profiles::adapt_for_model(cand, &mut cand_settings);
            match print_profiles::profile(cand, &cand_settings) {
                Ok(prof) => {
                    if origin
                        .profile_key
                        .as_deref()
                        .is_some_and(|k| k != scheduling::profile_key(&prof))
                    {
                        push_unique(&mut reasons, "设备参数不兼容");
                    } else if let Err(err) = print_profiles::validate_media(cand, &cand_settings) {
                        push_unique(&mut reasons, format!("耗材不满足：{err}"));
                    } else if reasons.is_empty() {
                        reuse_mode = "same_payload".into();
                    }
                }
                Err(err) => push_unique(&mut reasons, format!("设置不兼容：{err}")),
            }
        }
        SchedulingStrategy::WidthAndColor => {
            let cand_width = supplies::reported_width_mm(cand);
            match (origin.width_mm, cand_width) {
                (_, None) => push_unique(&mut reasons, "带宽未知"),
                (Some(bw), Some(cw)) if (bw - cw).abs() >= 0.01 => {
                    push_unique(&mut reasons, "标签带宽不同");
                }
                (None, _) => push_unique(&mut reasons, "原任务带宽未知"),
                _ => {}
            }
            let cand_colors = supplies::normalized_colors(cand);
            match (origin.media_color, cand_colors) {
                (_, None) => push_unique(&mut reasons, "颜色未知"),
                (Some(bc), Some(cc)) if bc != cc => push_unique(&mut reasons, "颜色不同"),
                (None, _) => push_unique(&mut reasons, "原任务颜色未知"),
                _ => {}
            }

            // Try 1: direct payload reuse on same raster profile.
            let mut matched = false;
            if cand.config.adapter == origin.adapter
                && let Some(orig_key) = &origin.profile_key
            {
                let adapted = scheduling::candidate_settings(
                    cand,
                    &native.settings,
                    SchedulingStrategy::WidthAndColor,
                );
                if let Ok(prof) = print_profiles::profile(cand, &adapted)
                    && scheduling::profile_key(&prof) == *orig_key
                {
                    matched = true;
                    if let Err(err) = print_profiles::validate_media(cand, &adapted) {
                        push_unique(&mut reasons, format!("耗材不满足：{err}"));
                    } else if reasons.is_empty() {
                        reuse_mode = "same_payload".into();
                    }
                }
            }
            // Try 2: reuse an uploaded variant from the same split batch.
            if !matched && !batch_variants.is_empty() {
                for v in batch_variants {
                    if v.adapter != cand.config.adapter {
                        continue;
                    }
                    let adapted = scheduling::candidate_settings(
                        cand,
                        &v.settings,
                        SchedulingStrategy::WidthAndColor,
                    );
                    if let Ok(prof) = print_profiles::profile(cand, &adapted)
                        && scheduling::profile_key(&prof) == v.profile_key
                    {
                        matched = true;
                        if let Err(err) = print_profiles::validate_media(cand, &adapted) {
                            push_unique(&mut reasons, format!("耗材不满足：{err}"));
                        } else if reasons.is_empty() {
                            reuse_mode = "batch_variant".into();
                            variant_id = Some(v.variant_id.clone());
                        }
                        break;
                    }
                }
            }
            // Otherwise: compatible width/color, but different raster configuration without stored variant.
            if !matched {
                needs_rerender = reasons.is_empty();
                reuse_mode = if needs_rerender {
                    "needs_rerender".into()
                } else {
                    "ineligible".into()
                };
                push_unique(&mut reasons, "设备参数不同，请回编辑重新生成");
            }
        }
    }

    let mut requires_cut_confirmation = false;
    let mut cut_comparison = None;
    if reasons.is_empty() {
        let plan_check = if reuse_mode == "same_payload" {
            Some(
                build_same_payload_slice(cand, job, ctx.orig_payload, ctx.resume_from, false)
                    .and_then(|(pages, slice, cont_settings)| {
                        plan_recovery_continuation_chunks(
                            cand,
                            &pages,
                            &slice,
                            &cont_settings,
                            origin.strategy,
                            false,
                        )
                    }),
            )
        } else if reuse_mode == "batch_variant"
            && let Some(vid) = variant_id.as_deref()
        {
            Some(
                build_batch_variant_slice(ctx.conn, job, ctx.batch_meta, vid, ctx.resume_from)
                    .and_then(|(pages, slice, cont_settings)| {
                        plan_recovery_continuation_chunks(
                            cand,
                            &pages,
                            &slice,
                            &cont_settings,
                            origin.strategy,
                            false,
                        )
                    }),
            )
        } else {
            None
        };
        match plan_check {
            Some(Ok(chunks)) => {
                if let Some(cmp) = compare_recovery_chunks(
                    ctx.orig_records,
                    &chunks,
                    ctx.resume_from,
                    reuse_mode == "same_payload",
                ) {
                    if cmp.page_count_mismatch || !cmp.pixel_mismatch_pages.is_empty() {
                        reuse_mode = "ineligible".into();
                        variant_id = None;
                        push_unique(&mut reasons, "续打内容与原任务不一致，请回编辑重新提交");
                    } else if cmp.only_cut_differences() {
                        requires_cut_confirmation = true;
                        cut_comparison = Some(cmp);
                    }
                }
            }
            Some(Err(err)) => {
                reuse_mode = "ineligible".into();
                variant_id = None;
                push_unique(&mut reasons, err.to_string());
            }
            None => {}
        }
    }

    SwitchCandidate {
        printer_id: cand.id.clone(),
        name: cand.config.name.clone(),
        model: cand.config.model.clone(),
        adapter: cand.config.adapter.clone(),
        status: cand.status.clone(),
        eligible: reasons.is_empty(),
        reasons,
        queue_pages: load.queue_pages,
        queued_jobs: load.queued_jobs,
        oldest_queued_at: load.oldest_queued_at,
        reuse_mode,
        variant_id,
        needs_rerender,
        target_fingerprint: fp,
        media_signature: sig,
        requires_cut_confirmation,
        cut_comparison,
    }
}

/// Evaluates and ranks all other native printers as replacement candidates using the same
/// load-ranking order original pool dispatch uses (`scheduling::candidate_rank_key`), preferring
/// devices whose continuation preserves exact original cut positions before cut-changing ones.
#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate_switch_candidates(
    c: &rusqlite::Connection,
    job: &Job,
    origin: &JobOriginMeta,
    loads: &std::collections::BTreeMap<String, scheduling::QueueLoad>,
    batch_variants: &[StoredVariantMeta],
    config: &Config,
    ctx: &RecoveryPlanContext<'_>,
    at: i64,
) -> Result<Vec<SwitchCandidate>> {
    let mut stmt = c.prepare("SELECT data FROM printers ORDER BY rowid DESC")?;
    let printers: Vec<Printer> = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|r| Ok(serde_json::from_str::<Printer>(&r?)?))
        .collect::<Result<_>>()?;
    let mut candidates: Vec<SwitchCandidate> = printers
        .iter()
        .filter(|p| {
            p.id != job.printer_id
                && matches!(
                    p.config.adapter.as_str(),
                    "brother_raster" | "epson_labelworks"
                )
        })
        .map(|p| evaluate_switch_candidate(job, origin, p, loads, batch_variants, config, ctx, at))
        .collect();
    let tier = |cand: &SwitchCandidate| {
        if cand.eligible && !cand.requires_cut_confirmation {
            0u8
        } else if cand.eligible {
            1
        } else if cand.needs_rerender {
            2
        } else {
            3
        }
    };
    candidates.sort_by(|a, b| {
        tier(a).cmp(&tier(b)).then_with(|| {
            scheduling::candidate_rank_key(
                a.queue_pages,
                a.queued_jobs,
                a.oldest_queued_at,
                &a.printer_id,
            )
            .cmp(&scheduling::candidate_rank_key(
                b.queue_pages,
                b.queued_jobs,
                b.oldest_queued_at,
                &b.printer_id,
            ))
        })
    });
    Ok(candidates)
}
