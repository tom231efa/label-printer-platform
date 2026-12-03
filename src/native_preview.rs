//! Native multi-page print preview handler and dispatch planning for `native_api`.
use super::{
    DispatchMode, bad, ensure_fixed_ready, one, parse_strategy, plan_for_pool_with_preview,
    plan_with_preview,
};
use crate::{
    AppState,
    editor_api::{UploadPermit, blocking_with_upload},
    error::{ApiResult, AppError},
    model::{Printer, now},
    native_color::decode_pages_for_capability,
    native_pool::{
        build_split_preview, build_variant_previews, dots_to_mm_list, validate_extra_variants,
    },
    print_profiles,
    print_settings::PrintSettings,
};
use anyhow::{Result, ensure};
use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PreviewInput {
    printer_id: String,
    pages_base64: Vec<String>,
    #[serde(default = "one")]
    copies: u16,
    settings: Option<PrintSettings>,
    #[serde(default)]
    candidate_printer_ids: Vec<String>,
    #[serde(default = "crate::model::default_priority")]
    priority: u8,
    #[serde(default)]
    scheduling_strategy: Option<String>,
    #[serde(default)]
    variants: Vec<crate::native_pool::VariantInput>,
    #[serde(default)]
    split: Option<bool>,
    #[serde(default)]
    group_rejections: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    tiled: bool,
}

type PreviewDispatchOutcome = (
    DispatchMode,
    Value,
    Option<(crate::scheduling::PoolPlan, Vec<Printer>)>,
);

#[allow(clippy::too_many_arguments)]
fn preview_dispatch(
    state: &AppState,
    printer: &Printer,
    settings: &PrintSettings,
    candidates: &[String],
    strategy: crate::scheduling::SchedulingStrategy,
    variant_specs: &[crate::scheduling::VariantSpec],
    group_rejections: &std::collections::BTreeMap<String, String>,
    copies: u16,
    split: bool,
) -> Result<PreviewDispatchOutcome> {
    ensure!(candidates.len() <= 16, "打印池最多选择 16 台设备");
    let mut ids: std::collections::BTreeSet<_> = candidates.iter().cloned().collect();
    ids.insert(printer.id.clone());
    ensure!(ids.len() <= 16, "打印池最多选择 16 台设备");
    if ids.len() == 1 {
        ensure_fixed_ready(printer)?;
        return Ok((
            DispatchMode::Fixed,
            json!({"strategy":strategy,"selected_printer_id":printer.id,"reason":"固定目标",
                "candidates":[{"printer_id":printer.id,"name":printer.config.name,"eligible":true,
                    "reasons":[],"queue_pages":null}],"targets":[]}),
            None,
        ));
    }
    ensure!(
        crate::models::supports_print_pool(&printer.config.adapter),
        "该机型暂不支持打印池"
    );
    let signature = print_profiles::media_signature(printer)?
        .ok_or_else(|| anyhow::anyhow!("基准设备耗材信息不完整"))?;
    let printers = state
        .store
        .printers()?
        .into_iter()
        .filter(|p| ids.contains(&p.id))
        .collect::<Vec<_>>();
    ensure!(printers.len() == ids.len(), "部分候选设备不存在，请刷新");
    for p in &printers {
        state.config.printer(&p.config)?;
    }
    let plan = crate::scheduling::evaluate_with_options(
        crate::scheduling::EvaluationInput {
            reference: printer,
            settings,
            confirmed_signature: &signature,
            printers: &printers,
            loads: &state.store.queue_loads()?,
            frozen: None,
            strategy,
            at: now(),
        },
        &crate::scheduling::VariantEvaluation {
            variants: variant_specs,
            group_rejections: (!group_rejections.is_empty()).then_some(group_rejections),
            copies: if split || copies > 1 {
                None
            } else {
                Some(copies)
            },
        },
    )?;
    let value = serde_json::to_value(&plan)?;
    Ok((DispatchMode::Pool, value, Some((plan, printers))))
}

pub(super) async fn preview(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<PreviewInput>,
) -> ApiResult<Json<Value>> {
    let state = s.clone();
    blocking_with_upload(&s, upload, move || build_preview(&state, input)).await
}

fn build_preview(state: &AppState, input: PreviewInput) -> ApiResult<Json<Value>> {
    let p = state
        .store
        .printer(&input.printer_id)?
        .ok_or_else(AppError::missing)?;
    state.config.printer(&p.config).map_err(bad)?;
    if input.priority > 100 {
        return Err(AppError::bad("优先级须在 0 到 100 之间"));
    }
    let strategy = match parse_strategy(input.scheduling_strategy.as_deref())? {
        Some(value) => value,
        None => state.store.scheduling_strategy()?,
    };
    let settings = match input.settings {
        Some(value) => value,
        None => print_profiles::defaults(&p).map_err(bad)?,
    };
    let capability = crate::imaging::job_color_capability(&p, &settings);
    let (pages, primary_bytes) =
        decode_pages_for_capability(input.pages_base64, 0, capability).map_err(bad)?;
    let is_pool = {
        let mut ids: std::collections::BTreeSet<&str> = input
            .candidate_printer_ids
            .iter()
            .map(String::as_str)
            .collect();
        ids.insert(p.id.as_str());
        ids.len() > 1
    };
    let mut plan = if is_pool {
        plan_for_pool_with_preview(&p, &pages, input.copies, settings, true)
    } else {
        plan_with_preview(&p, &pages, input.copies, settings, true)
    }
    .map_err(bad)?;
    if input.tiled {
        print_profiles::validate_tiling(&p, &plan.settings).map_err(bad)?;
    }
    let has_extra_variants = !input.variants.is_empty();
    if has_extra_variants && strategy != crate::scheduling::SchedulingStrategy::WidthAndColor {
        return Err(AppError::bad("多机型打印须选宽度与颜色一致"));
    }
    let validated_variants = validate_extra_variants(
        state,
        primary_bytes,
        pages.len(),
        input.copies,
        input.variants,
        true,
    )
    .map_err(bad)?;
    let mut group_rejections = input.group_rejections;
    for rej in &validated_variants.rejected {
        group_rejections
            .entry(rej.representative_printer_id.clone())
            .or_insert_with(|| rej.reason.clone());
    }
    let variant_specs: Vec<_> = validated_variants
        .valid
        .iter()
        .map(crate::native_pool::ValidatedVariant::spec)
        .collect();
    let split_requested = input.split.unwrap_or(false);
    if split_requested {
        crate::native_pool::validate_split_order(&validated_variants.valid, &plan.order)
            .map_err(bad)?;
    }
    let (mode, scheduling, mut pool_state) = preview_dispatch(
        state,
        &p,
        &plan.settings,
        &input.candidate_printer_ids,
        strategy,
        &variant_specs,
        &group_rejections,
        input.copies,
        split_requested,
    )
    .map_err(bad)?;
    if mode == DispatchMode::Fixed {
        crate::native_encoding_plan::validate_records_printable_area(&plan.page_records)
            .map_err(bad)?;
        crate::native_encoding_plan::validate_channel_budget(&p, plan.encoded_bytes)
            .map_err(bad)?;
        plan.warnings
            .extend(print_profiles::validate_media(&p, &plan.settings).map_err(bad)?);
    }
    let max_preview_bytes = plan.profile.color_capability.max_source_bytes();
    let output = serialize_preview_pages(
        plan.effective_previews.as_deref(),
        &pages,
        &plan.page_dims,
        max_preview_bytes,
    )?;
    let dims = &plan.page_dims;
    let signature = print_profiles::media_signature(&p).map_err(bad)?;
    let leading_pad_mm = dots_to_mm_list(&plan.leading_pad_dots, plan.profile.feed_dpi);
    let (page_lengths_mm, fallback_total) = match &plan.page_lengths_mm {
        Some(lengths) if lengths.len() == plan.order.len() => {
            (lengths.clone(), lengths.iter().copied().sum())
        }
        _ => crate::native_encoding_plan::compute_page_lengths_mm(
            &plan.profile,
            dims,
            &plan.order,
            &plan.leading_pad_dots,
        ),
    };
    let total_length_mm = match &plan.page_feed_lengths_mm {
        Some(feeds) if feeds.len() == plan.order.len() => feeds.iter().copied().sum(),
        _ => fallback_total,
    };
    let mut plan_fingerprint: Option<String> = if mode == DispatchMode::Fixed {
        let source_indices: Vec<usize> = (0..pages.len()).collect();
        let dev_plan = crate::native_encoding_plan::assemble_device_plan(
            plan.clone(),
            source_indices,
            input.copies,
        );
        Some(
            crate::native_plan_fingerprint::compute_concrete_plan_fingerprint(
                &dev_plan.plan.order,
                &[crate::native_plan_fingerprint::ConcreteSegmentRef {
                    page_start: 1,
                    page_end: dev_plan.plan.order.len(),
                    printer: &p,
                    encoding: &dev_plan,
                }],
            )
            .map_err(bad)?,
        )
    } else {
        None
    };
    let mut body = json!({
        "effective_settings":plan.settings, "source_pages":output, "output_order":plan.order,
        "cut_after":plan.cut_after, "cut_after_uncertain":vec![false; plan.cut_after.len()],
        "half_cut_after":plan.half_cut_after,
        "half_cut_after_uncertain":vec![false; plan.half_cut_after.len()],
        "leading_pad_dots":plan.leading_pad_dots, "leading_pad_mm":leading_pad_mm,
        "page_lengths_mm":page_lengths_mm, "total_length_mm":total_length_mm,
        "length_estimated":false,
        "pre_print_cut_before":plan.pre_print_cut_before,
        "pre_print_cut_uncertain":vec![false; plan.pre_print_cut_before.len()],
        "half_cut_requested":plan.settings.half_cut, "encoded_bytes":plan.encoded_bytes,
        "warnings":plan.warnings, "profile":plan.profile, "media_signature":signature,
        "target_fingerprint":p.config.target_fingerprint(),
        "dispatch_mode":mode, "scheduling_strategy":strategy,
        "scheduling":scheduling, "priority":input.priority
    });
    if let Some((ref mut eval_plan, ref pool_printers)) = pool_state {
        let cap_snap =
            crate::agent::pool_capacity::PoolCapacitySnapshot::capture(state, pool_printers);
        let mut dynamic_summary_for_variants = None;
        let mut split_plan_for_variants = None;
        if mode == DispatchMode::Pool && input.copies > 1 {
            crate::native_pool::validate_split_order(&validated_variants.valid, &plan.order)
                .map_err(bad)?;
            match crate::native_encoding_plan::plan_dynamic_pool_batch(
                pool_printers,
                eval_plan,
                &pages,
                dims,
                &plan.settings,
                plan.profile.feed_dpi,
                &validated_variants.valid,
                &plan.order,
                input.copies,
                None,
                Some(&cap_snap),
            )
            .map_err(bad)?
            {
                crate::native_encoding_plan::DynamicPoolPlan::Dynamic { summary, .. } => {
                    plan_fingerprint = Some(
                        crate::native_plan_fingerprint::compute_dynamic_plan_fingerprint_for_pool(
                            pool_printers,
                            eval_plan,
                            &pages,
                            &plan.settings,
                            &validated_variants.valid,
                            &plan.order,
                            &summary,
                        )
                        .map_err(bad)?,
                    );
                    body["leading_pad_dots"] = json!(summary.leading_pad_dots);
                    body["leading_pad_mm"] = json!(summary.leading_pad_mm);
                    body["pre_print_cut_before"] = json!(summary.pre_print_cut_before);
                    body["pre_print_cut_uncertain"] = json!(summary.pre_print_cut_uncertain);
                    body["pre_print_cut_estimated"] = json!(summary.pre_print_cut_estimated);
                    body["page_lengths_mm"] = json!(summary.page_lengths_mm);
                    body["total_length_mm"] = json!(summary.total_length_mm);
                    body["length_estimated"] = json!(summary.length_estimated);
                    body["cut_after"] = json!(summary.cut_after);
                    body["cut_after_uncertain"] = json!(summary.cut_after_uncertain);
                    body["half_cut_after"] = json!(summary.half_cut_after);
                    body["half_cut_after_uncertain"] = json!(summary.half_cut_after_uncertain);
                    body["auto_distribute"] = json!(true);
                    dynamic_summary_for_variants = Some(summary);
                }
                crate::native_encoding_plan::DynamicPoolPlan::SingleDevice {
                    selected_plan,
                    ..
                } => {
                    if let Some(sel) = selected_plan.as_deref()
                        && let Some(sel_printer) = eval_plan
                            .selected_printer_id
                            .as_deref()
                            .and_then(|id| pool_printers.iter().find(|pr| pr.id == id))
                    {
                        plan_fingerprint = Some(
                            crate::native_plan_fingerprint::compute_concrete_plan_fingerprint(
                                &plan.order,
                                &[crate::native_plan_fingerprint::ConcreteSegmentRef {
                                    page_start: 1,
                                    page_end: sel.plan.order.len(),
                                    printer: sel_printer,
                                    encoding: sel,
                                }],
                            )
                            .map_err(bad)?,
                        );
                    }
                    apply_selected_plan_to_preview(
                        &mut body,
                        &p,
                        &plan.profile,
                        pool_printers,
                        eval_plan,
                        &pages,
                        &validated_variants.valid,
                        selected_plan.as_deref(),
                    )?;
                    body["auto_distribute"] = json!(false);
                }
            }
        } else if split_requested {
            let (split_plan, single_plan, split_fp) = build_split_preview(
                state,
                pool_printers,
                eval_plan,
                &plan.order,
                &pages,
                dims,
                &plan.settings,
                &validated_variants.valid,
                input.copies,
                true,
            )
            .map_err(bad)?;
            plan_fingerprint = split_fp;
            let split_active = split_plan.split_active;
            body["split_plan"] = serde_json::to_value(&split_plan).map_err(bad)?;
            body["split"] = json!(true);
            split_plan_for_variants = Some(split_plan);
            if !split_active {
                apply_selected_plan_to_preview(
                    &mut body,
                    &p,
                    &plan.profile,
                    pool_printers,
                    eval_plan,
                    &pages,
                    &validated_variants.valid,
                    single_plan.as_ref(),
                )?;
            }
        } else {
            let (_, selected_plan) =
                crate::native_encoding_plan::screen_single_device_pool_candidates(
                    pool_printers,
                    eval_plan,
                    &pages,
                    dims,
                    &plan.settings,
                    &validated_variants.valid,
                    input.copies,
                    Some(&cap_snap),
                )
                .map_err(bad)?;
            if let Some(sel) = selected_plan.as_ref()
                && let Some(sel_printer) = eval_plan
                    .selected_printer_id
                    .as_deref()
                    .and_then(|id| pool_printers.iter().find(|pr| pr.id == id))
            {
                plan_fingerprint = Some(
                    crate::native_plan_fingerprint::compute_concrete_plan_fingerprint(
                        &plan.order,
                        &[crate::native_plan_fingerprint::ConcreteSegmentRef {
                            page_start: 1,
                            page_end: sel.plan.order.len(),
                            printer: sel_printer,
                            encoding: sel,
                        }],
                    )
                    .map_err(bad)?,
                );
            }
            if input.split.is_some() || has_extra_variants {
                let (split_plan, _, _) = build_split_preview(
                    state,
                    pool_printers,
                    eval_plan,
                    &plan.order,
                    &pages,
                    dims,
                    &plan.settings,
                    &validated_variants.valid,
                    input.copies,
                    false,
                )
                .map_err(bad)?;
                body["split_plan"] = serde_json::to_value(split_plan).map_err(bad)?;
                body["split"] = json!(false);
            }
            apply_selected_plan_to_preview(
                &mut body,
                &p,
                &plan.profile,
                pool_printers,
                eval_plan,
                &pages,
                &validated_variants.valid,
                selected_plan.as_ref(),
            )?;
        }
        body["scheduling"] = serde_json::to_value(&*eval_plan).map_err(bad)?;
        if has_extra_variants {
            let mut variants_json = build_variant_previews(
                &p,
                &plan.profile,
                &plan.settings,
                &plan.warnings,
                dims,
                &validated_variants,
                eval_plan,
            )
            .map_err(bad)?;
            if let Some(ref summary) = dynamic_summary_for_variants {
                crate::native_pool::apply_dynamic_variant_summaries(&mut variants_json, summary);
            } else if let Some(ref sp) = split_plan_for_variants {
                crate::native_pool::apply_split_variant_segments(&mut variants_json, sp);
            }
            body["variants"] = json!(variants_json);
        }
    }
    body["plan_fingerprint"] = json!(plan_fingerprint);
    Ok(Json(body))
}

fn serialize_preview_pages(
    effective_previews: Option<&[crate::protocol::page_record::EffectivePagePreview]>,
    fallback_pages: &[Vec<u8>],
    fallback_dims: &[(u32, u32)],
    max_preview_bytes: usize,
) -> ApiResult<Vec<Value>> {
    let max_preview_mib = max_preview_bytes / (1024 * 1024);
    let mut total = 0usize;
    if let Some(previews) = effective_previews {
        let mut output = Vec::with_capacity(previews.len());
        for preview in previews {
            total += preview.png_bytes.len();
            if total > max_preview_bytes {
                return Err(AppError::bad(format!(
                    "预览图像总大小超过 {max_preview_mib} MB，请分批"
                )));
            }
            output.push(json!({
                "png_base64": STANDARD.encode(&preview.png_bytes),
                "width": preview.width,
                "height": preview.height,
            }));
        }
        return Ok(output);
    }
    let mut output = Vec::with_capacity(fallback_pages.len());
    for (png, &(width, height)) in fallback_pages.iter().zip(fallback_dims) {
        total += png.len();
        if total > max_preview_bytes {
            return Err(AppError::bad(format!(
                "预览图像总大小超过 {max_preview_mib} MB，请分批"
            )));
        }
        output.push(json!({
            "png_base64": STANDARD.encode(png),
            "width": width,
            "height": height,
        }));
    }
    Ok(output)
}

#[allow(clippy::too_many_arguments)]
fn apply_selected_plan_to_preview(
    body: &mut Value,
    reference_printer: &Printer,
    reference_profile: &print_profiles::PrintProfile,
    pool_printers: &[Printer],
    eval_plan: &crate::scheduling::PoolPlan,
    primary_pages: &[Vec<u8>],
    variants: &[crate::native_pool::ValidatedVariant],
    selected: Option<&crate::native_encoding_plan::DeviceEncodingPlan>,
) -> ApiResult<()> {
    let Some(sel) = selected else {
        return Ok(());
    };
    body["cut_after"] = json!(sel.plan.cut_after);
    body["cut_after_uncertain"] = json!(vec![false; sel.plan.cut_after.len()]);
    body["half_cut_after"] = json!(sel.plan.half_cut_after);
    body["half_cut_after_uncertain"] = json!(vec![false; sel.plan.half_cut_after.len()]);
    body["leading_pad_dots"] = json!(sel.plan.leading_pad_dots);
    body["leading_pad_mm"] = json!(sel.leading_pad_mm);
    body["page_lengths_mm"] = json!(sel.page_lengths_mm);
    body["total_length_mm"] = json!(sel.total_length_mm);
    body["length_estimated"] = json!(false);
    body["pre_print_cut_before"] = json!(sel.plan.pre_print_cut_before);
    body["pre_print_cut_uncertain"] = json!(vec![false; sel.plan.pre_print_cut_before.len()]);
    body["half_cut_requested"] = json!(sel.plan.settings.half_cut);
    body["encoded_bytes"] = json!(sel.plan.encoded_bytes);
    body["selected_profile"] = json!(sel.plan.profile);
    body["selected_settings"] = json!(sel.plan.settings);
    if sel.plan.profile.feed_dpi == reference_profile.feed_dpi
        && sel.plan.profile.head_dpi == reference_profile.head_dpi
        && sel.plan.profile.printable_height_points == reference_profile.printable_height_points
    {
        body["profile"] = json!(sel.plan.profile);
    }
    if let Some(sel_id) = eval_plan.selected_printer_id.as_deref()
        && sel_id != reference_printer.id
        && let Some(sel_printer) = pool_printers.iter().find(|pr| pr.id == sel_id)
    {
        let vid = eval_plan
            .candidates
            .iter()
            .find(|c| c.printer_id == sel_id)
            .and_then(|c| c.variant_id.as_deref())
            .unwrap_or(crate::scheduling::PRIMARY_VARIANT_ID);
        let sel_pages: &[Vec<u8>] = if vid == crate::scheduling::PRIMARY_VARIANT_ID {
            primary_pages
        } else {
            variants
                .iter()
                .find(|v| v.variant_id == vid)
                .map_or(primary_pages, |v| v.pages.as_slice())
        };
        let encoded = crate::native_page_records::encode_adapter_records(
            &crate::native_page_records::PageRecordEncodeRequest {
                printer: sel_printer,
                source_pages: sel_pages,
                order: &sel.plan.order,
                copies: sel.copies,
                settings: &sel.plan.settings,
                with_preview_pngs: true,
            },
        )
        .map_err(bad)?;
        if let Some(previews) = encoded.effective_previews.as_deref() {
            let max_bytes = sel.plan.profile.color_capability.max_source_bytes();
            let rendered =
                serialize_preview_pages(Some(previews), sel_pages, &sel.plan.page_dims, max_bytes)?;
            body["source_pages"] = json!(rendered);
        }
    }
    Ok(())
}
