//! Single-source-of-truth encoding plan for native print jobs across preview, enqueue,
//! static/dynamic pool splitting, and manual recovery.
//!
//! Every entry point evaluates the concrete device + media + channel (`LAN` vs `agent://`)
//! through this module so feasibility, encoded byte budgets, per-page physical lengths,
//! leading blank padding, and cut positions cannot drift across stages.
#[path = "native_encoding_plan_dynamic.rs"]
mod dynamic;
#[path = "native_printable_area.rs"]
mod printable_area;
#[path = "native_encoding_plan_recovery.rs"]
mod recovery;
#[path = "native_encoding_plan_split.rs"]
mod split;

pub(crate) use dynamic::{
    DynamicPoolPlan, DynamicPreviewSummary, PoolSheetRecord, encode_segment_sheets,
    plan_dynamic_pool_batch,
};
pub(crate) use printable_area::{
    encode_unique_source_records, validate_records_printable_area, validate_slice_printable_area,
};
pub(crate) use recovery::{RecoveryChunkPlan, plan_recovery_continuation_chunks};
pub(crate) use split::{
    PlannedRangeSegment, PoolDeviceSpec, plan_prefix_chunks, plan_range_distribution,
    plan_static_split_batch,
};
use split::{build_pool_device_specs, exclude_candidates};

use crate::{
    agent::pool_capacity::PoolCapacitySnapshot,
    model::Printer,
    native_api::Plan,
    native_dispatch::{CompressedSizeTable, measure_compressed_size_table},
    native_payload,
    native_pool::{
        ValidatedVariant, dots_to_mm_list, epson_leading_blanks_if_needed,
        plan_resolved_with_budget,
    },
    native_pool_precut::{
        AGENT_PAYLOAD_LIMIT_ERROR, is_agent_channel, png_dims_list, precheck_err,
    },
    print_profiles::{self, PrintProfile},
    print_settings::{PrintSettings, output_order},
    scheduling::{self, PoolPlan, SchedulingStrategy},
    scheduling_split::plan_split_slice_at,
};
use anyhow::{Result, ensure};
use std::{cell::OnceCell, collections::HashMap};

/// Exact encoding plan for one concrete device, media state, channel, and page slice.
#[derive(Debug, Clone)]
pub(crate) struct DeviceEncodingPlan {
    pub plan: Plan,
    /// Per-output-page actual physical tape/label length in mm (including both-ends device
    /// margins and any Epson leading blank padding).
    pub page_lengths_mm: Vec<f64>,
    pub total_length_mm: f64,
    pub leading_pad_mm: Vec<f64>,
    /// Stored source-page indices referencing the caller's variant source slice.
    pub source_indices: Vec<usize>,
    pub copies: u16,
}

/// Pre-decoded per-(device, variant) context reused across split-boundary searches so trial
/// segment planning never re-decodes PNGs or re-scans pixel rows.
pub(crate) struct CandidateContext<'a> {
    pub printer: &'a Printer,
    pub variant_pages: &'a [Vec<u8>],
    pub variant_dims: &'a [(u32, u32)],
    pub base_settings: PrintSettings,
    pub copies_max: u16,
    pub leading_blanks: Option<Vec<u32>>,
    pub source_records: Vec<crate::protocol::page_record::EncodedPageRecord>,
    pub page_masked_out: Vec<bool>,
    pub strategy: SchedulingStrategy,
    compressed_sizes: OnceCell<Option<CompressedSizeTable>>,
}

impl<'a> CandidateContext<'a> {
    pub(crate) fn build(
        printer: &'a Printer,
        variant_pages: &'a [Vec<u8>],
        variant_dims: &'a [(u32, u32)],
        raw_settings: &PrintSettings,
        strategy: SchedulingStrategy,
    ) -> Result<Self> {
        let base_settings = scheduling::candidate_settings(printer, raw_settings, strategy);
        let (resolved, _profile) = print_profiles::resolve(printer, base_settings.clone())
            .map_err(|e| precheck_err(e.to_string()))?;
        let leading_blanks = epson_leading_blanks_if_needed(printer, variant_pages, &resolved)
            .map_err(|e| precheck_err(e.to_string()))?;
        let source_records = encode_unique_source_records(printer, variant_pages, &resolved)
            .map_err(|e| precheck_err(e.to_string()))?;
        let page_masked_out = source_records
            .iter()
            .map(crate::protocol::page_record::EncodedPageRecord::is_totally_masked)
            .collect();
        Ok(Self {
            printer,
            variant_pages,
            variant_dims,
            base_settings,
            copies_max: print_profiles::copies_max(printer),
            leading_blanks,
            source_records,
            page_masked_out,
            strategy,
            compressed_sizes: OnceCell::new(),
        })
    }

    pub(crate) fn compressed_table(&self) -> Result<Option<&CompressedSizeTable>> {
        if let Some(cached) = self.compressed_sizes.get() {
            return Ok(cached.as_ref());
        }
        let measured =
            measure_compressed_size_table(self.printer, self.variant_pages, &self.base_settings)?;
        let _ = self.compressed_sizes.set(measured);
        Ok(self.compressed_sizes.get().and_then(|o| o.as_ref()))
    }
}

/// Wire byte budget imposed by the target device's transport channel.
///
/// Direct LAN channels enforce the 64 MB codec limit inside each adapter planner. Local-agent
/// (`agent://`) channels additionally cap serialized command/raster payloads at
/// `lp_agent_proto::MAX_PAYLOAD_BYTES` (10 MB), including `brother_vc500w` raw RGB + XML blobs.
pub(crate) fn channel_payload_limit(printer: &Printer) -> Option<usize> {
    is_agent_channel(printer).then_some(lp_agent_proto::MAX_PAYLOAD_BYTES)
}

/// Enforces the target channel's serialized payload byte budget.
pub(crate) fn validate_channel_budget(printer: &Printer, encoded_bytes: usize) -> Result<()> {
    if let Some(limit) = channel_payload_limit(printer)
        && encoded_bytes > limit
    {
        return Err(precheck_err(AGENT_PAYLOAD_LIMIT_ERROR));
    }
    Ok(())
}

/// Computes the actual physical tape/label length (in mm) of one output page, including both-ends
/// device feed margins and any Epson leading blank padding.
pub(crate) fn physical_page_length_mm(
    profile: &PrintProfile,
    width_dots: u32,
    height_dots: u32,
    leading_pad_dots: u32,
) -> f64 {
    if let Some(len_mm) = profile
        .label_length_mm
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        return len_mm;
    }
    if profile.feed_dpi == 0 {
        return 0.0;
    }
    let content_dots = if profile.upright_bitmap {
        height_dots
    } else {
        width_dots
    };
    let total_dots = f64::from(content_dots)
        + f64::from(leading_pad_dots)
        + 2.0 * f64::from(profile.margin_dots);
    total_dots * 25.4 / f64::from(profile.feed_dpi)
}

/// Computes per-output-page physical lengths and their sum from a resolved `PrintProfile`.
pub(crate) fn compute_page_lengths_mm(
    profile: &PrintProfile,
    page_dims: &[(u32, u32)],
    order: &[usize],
    leading_pad_dots: &[u32],
) -> (Vec<f64>, f64) {
    let mut lengths = Vec::with_capacity(order.len());
    let mut total = 0.0_f64;
    for (pos, &src_idx) in order.iter().enumerate() {
        let (w, h) = page_dims.get(src_idx).copied().unwrap_or((0, 0));
        let pad = leading_pad_dots.get(pos).copied().unwrap_or(0);
        let len = physical_page_length_mm(profile, w, h, pad);
        lengths.push(len);
        total += len;
    }
    (lengths, total)
}

pub(crate) fn assemble_device_plan(
    plan: Plan,
    source_indices: Vec<usize>,
    copies: u16,
) -> DeviceEncodingPlan {
    let leading_pad_mm = dots_to_mm_list(&plan.leading_pad_dots, plan.profile.feed_dpi);
    let (page_lengths_mm, fallback_total) = match &plan.page_lengths_mm {
        Some(lengths) if lengths.len() == plan.order.len() => {
            (lengths.clone(), lengths.iter().copied().sum())
        }
        _ => compute_page_lengths_mm(
            &plan.profile,
            &plan.page_dims,
            &plan.order,
            &plan.leading_pad_dots,
        ),
    };
    let total_length_mm = match &plan.page_feed_lengths_mm {
        Some(feeds) if feeds.len() == plan.order.len() => feeds.iter().copied().sum(),
        _ => fallback_total,
    };
    DeviceEncodingPlan {
        plan,
        page_lengths_mm,
        total_length_mm,
        leading_pad_mm,
        source_indices,
        copies,
    }
}

/// Plans and validates a full single-device job from raw PNG pages (including full pixel-contract
/// validation and optional effective preview PNG generation).
pub(crate) fn plan_device_whole_job(
    printer: &Printer,
    pages: &[Vec<u8>],
    copies: u16,
    settings: PrintSettings,
    with_preview: bool,
    validate_media: bool,
) -> Result<DeviceEncodingPlan> {
    let mut planned =
        crate::native_api::plan_with_preview(printer, pages, copies, settings, with_preview)
            .map_err(|e| precheck_err(e.to_string()))?;
    validate_records_printable_area(&planned.page_records)?;
    if validate_media {
        let warnings = print_profiles::validate_media(printer, &planned.settings)
            .map_err(|e| precheck_err(e.to_string()))?;
        planned.warnings.extend(warnings);
    }
    validate_channel_budget(printer, planned.encoded_bytes)?;
    let source_indices = (0..pages.len()).collect();
    Ok(assemble_device_plan(planned, source_indices, copies))
}

pub(super) fn attach_authoritative_records(
    printer: &Printer,
    source_slices: &[&[u8]],
    copies: u16,
    planned: &mut Plan,
) -> Result<()> {
    let encoded = crate::native_page_records::encode_adapter_records_slices(
        printer,
        source_slices,
        &planned.order,
        copies,
        &planned.settings,
        false,
    )
    .map_err(|e| precheck_err(e.to_string()))?;
    validate_records_printable_area(&encoded.page_records)?;
    validate_channel_budget(printer, encoded.encoded_bytes)?;
    planned.cut_after = encoded.cut_after();
    planned.half_cut_after = encoded.half_cut_after();
    planned.leading_pad_dots = encoded.leading_pad_dots();
    planned.pre_print_cut_before = encoded.pre_print_cut_before();
    planned.encoded_bytes = encoded.encoded_bytes;
    planned.page_lengths_mm = Some(encoded.page_lengths_mm());
    planned.page_feed_lengths_mm = Some(encoded.feed_lengths_mm());
    planned.page_records = encoded.page_records;
    Ok(())
}

fn populate_records_from_source_cache(
    source_records: &[crate::protocol::page_record::EncodedPageRecord],
    indices: &[usize],
    planned: &mut Plan,
) {
    let feed_dpi = planned.profile.feed_dpi;
    let is_fixed_length = planned
        .profile
        .label_length_mm
        .is_some_and(|v| v.is_finite() && v > 0.0);
    let mut records = Vec::with_capacity(planned.order.len());
    let mut label_lengths = Vec::with_capacity(planned.order.len());
    let mut feed_lengths = Vec::with_capacity(planned.order.len());
    for (pos, &seg_src) in planned.order.iter().enumerate() {
        let orig_idx = indices[seg_src];
        let mut rec = source_records[orig_idx].clone();
        let pad = planned.leading_pad_dots.get(pos).copied().unwrap_or(0);
        if pad > 0 && !is_fixed_length && feed_dpi > 0 {
            let pad_mm = f64::from(pad) * 25.4 / f64::from(feed_dpi);
            rec.label_length_mm += pad_mm;
            rec.feed_length_mm += pad_mm;
        }
        rec.source_page_index = seg_src;
        rec.pre_print_cut_before = planned
            .pre_print_cut_before
            .get(pos)
            .copied()
            .unwrap_or(false);
        rec.leading_pad_dots = pad;
        rec.cut_after = planned.cut_after.get(pos).copied().unwrap_or(false);
        rec.half_cut_after = planned.half_cut_after.get(pos).copied().unwrap_or(None);
        label_lengths.push(rec.label_length_mm);
        feed_lengths.push(rec.feed_length_mm);
        records.push(rec);
    }
    planned.page_lengths_mm = Some(label_lengths);
    planned.page_feed_lengths_mm = Some(feed_lengths);
    planned.page_records = records;
}

/// Plans a whole job on an already-validated `CandidateContext` without re-decoding PNGs.
pub(crate) fn plan_candidate_whole_job(
    ctx: &CandidateContext<'_>,
    copies: u16,
) -> Result<DeviceEncodingPlan> {
    let source_indices: Vec<usize> = (0..ctx.variant_pages.len()).collect();
    validate_slice_printable_area(&ctx.page_masked_out, &source_indices)?;
    let (resolved, profile) = print_profiles::resolve(ctx.printer, ctx.base_settings.clone())
        .map_err(|e| precheck_err(e.to_string()))?;
    ensure!(
        copies <= ctx.copies_max,
        "该机型单次最多打印 {} 份",
        ctx.copies_max
    );
    let page_meta: Vec<(u32, u32, usize)> = ctx
        .variant_dims
        .iter()
        .zip(ctx.variant_pages)
        .map(|(&(w, h), p)| (w, h, p.len()))
        .collect();
    let mut planned = plan_resolved_with_budget(
        ctx.printer,
        &page_meta,
        copies,
        resolved,
        profile,
        ctx.leading_blanks.as_deref(),
        channel_payload_limit(ctx.printer),
        || Ok(ctx.compressed_table()?.cloned()),
    )
    .map_err(|e| precheck_err(e.to_string()))?;
    let warnings = print_profiles::validate_media(ctx.printer, &planned.settings)
        .map_err(|e| precheck_err(e.to_string()))?;
    planned.warnings.extend(warnings);
    validate_channel_budget(ctx.printer, planned.encoded_bytes)?;
    populate_records_from_source_cache(&ctx.source_records, &source_indices, &mut planned);
    Ok(assemble_device_plan(planned, source_indices, copies))
}

/// Plans one contiguous segment slice on a `CandidateContext`, simultaneously checking slice
/// storage compaction (`MAX_SOURCE_PAGES`, `MAX_SOURCE_BYTES`, `copies_max`), exact cut-phase
/// derivation from 1-based `page_start`, media rules, Epson leading-pad `max_length_dots`,
/// 64 MB codec limit, and `agent://` 10 MB channel budget.
pub(crate) fn plan_candidate_slice(
    ctx: &CandidateContext<'_>,
    slice: &[usize],
    page_start: usize,
    is_final_segment: bool,
) -> Result<DeviceEncodingPlan> {
    let (indices, seg_copies, seg_settings) = plan_split_slice_at(
        ctx.variant_pages,
        slice,
        &ctx.base_settings,
        ctx.copies_max,
        page_start,
        is_final_segment,
    )
    .map_err(|e| precheck_err(e.to_string()))?;
    validate_slice_printable_area(&ctx.page_masked_out, &indices)?;
    let seg_settings = scheduling::candidate_settings(ctx.printer, &seg_settings, ctx.strategy);
    let (resolved, profile) = print_profiles::resolve(ctx.printer, seg_settings)
        .map_err(|e| precheck_err(e.to_string()))?;
    ensure!(
        seg_copies <= ctx.copies_max,
        "该机型单次最多打印 {} 份",
        ctx.copies_max
    );
    let seg_meta: Vec<(u32, u32, usize)> = indices
        .iter()
        .map(|&i| {
            (
                ctx.variant_dims[i].0,
                ctx.variant_dims[i].1,
                ctx.variant_pages[i].len(),
            )
        })
        .collect();
    let seg_leading: Option<Vec<u32>> = ctx
        .leading_blanks
        .as_ref()
        .map(|blanks| indices.iter().map(|&i| blanks[i]).collect());
    let mut planned = plan_resolved_with_budget(
        ctx.printer,
        &seg_meta,
        seg_copies,
        resolved,
        profile,
        seg_leading.as_deref(),
        channel_payload_limit(ctx.printer),
        || {
            ctx.compressed_table()?
                .map(|table| table.subset(&indices))
                .transpose()
        },
    )
    .map_err(|e| precheck_err(e.to_string()))?;
    let warnings = print_profiles::validate_media(ctx.printer, &planned.settings)
        .map_err(|e| precheck_err(e.to_string()))?;
    planned.warnings.extend(warnings);
    validate_channel_budget(ctx.printer, planned.encoded_bytes)?;
    populate_records_from_source_cache(&ctx.source_records, &indices, &mut planned);
    ensure!(
        planned.order.len() == slice.len()
            && planned.cut_after.len() == slice.len()
            && planned.leading_pad_dots.len() == slice.len(),
        "分段切割计划长度异常"
    );
    Ok(assemble_device_plan(planned, indices, seg_copies))
}

/// Re-ranks eligible candidates in `eval_plan` using canonical queue-load ordering.
pub(crate) fn rerank_pool_plan(plan: &mut PoolPlan) {
    let mut order: Vec<usize> = plan
        .candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| c.eligible)
        .map(|(i, _)| i)
        .collect();
    order.sort_by(|&a, &b| {
        let ca = &plan.candidates[a];
        let cb = &plan.candidates[b];
        scheduling::candidate_rank_key(
            ca.queue_pages,
            ca.queued_jobs,
            ca.oldest_queued_at,
            &ca.printer_id,
        )
        .cmp(&scheduling::candidate_rank_key(
            cb.queue_pages,
            cb.queued_jobs,
            cb.oldest_queued_at,
            &cb.printer_id,
        ))
    });
    for c in &mut plan.candidates {
        c.rank = None;
    }
    for (rank, &index) in order.iter().enumerate() {
        plan.candidates[index].rank = Some(rank + 1);
    }
    plan.selected_printer_id = order
        .first()
        .map(|&i| plan.candidates[i].printer_id.clone());
    plan.reason = if let Some(&index) = order.first() {
        let c = &plan.candidates[index];
        format!("预计由 {} 打印（排队 {} 张）", c.name, c.queue_pages)
    } else {
        "无可用候选设备".into()
    };
}

pub(crate) type VariantRef<'a> = (&'a [Vec<u8>], &'a [(u32, u32)], &'a PrintSettings);

pub(crate) fn variant_ref_for_candidate<'a>(
    variant_id: &str,
    primary_pages: &'a [Vec<u8>],
    primary_dims: &'a [(u32, u32)],
    primary_settings: &'a PrintSettings,
    variants: &'a [ValidatedVariant],
) -> VariantRef<'a> {
    if variant_id == scheduling::PRIMARY_VARIANT_ID {
        (primary_pages, primary_dims, primary_settings)
    } else if let Some(v) = variants.iter().find(|v| v.variant_id == variant_id) {
        (v.pages.as_slice(), v.page_dims.as_slice(), &v.settings)
    } else {
        (primary_pages, primary_dims, primary_settings)
    }
}

/// Screens EVERY eligible candidate in a non-split, single-device pool (both direct LAN and
/// `agent://`) using `plan_candidate_whole_job`.
///
/// Infeasible candidates are marked `eligible = false` with their exact encoding/media/budget
/// error and pruned from `eval_plan.targets`. If all previously eligible candidates fail
/// screening, returns `PrecheckError` (HTTP 400). Otherwise re-ranks (applying idle-agent
/// preference when `capacity` is provided) and returns the excluded IDs plus the selected
/// device's exact `DeviceEncodingPlan`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn screen_single_device_pool_candidates(
    printers: &[Printer],
    eval_plan: &mut PoolPlan,
    primary_pages: &[Vec<u8>],
    primary_dims: &[(u32, u32)],
    primary_settings: &PrintSettings,
    variants: &[ValidatedVariant],
    copies: u16,
    capacity: Option<&PoolCapacitySnapshot>,
) -> Result<(Vec<String>, Option<DeviceEncodingPlan>)> {
    let mut excluded = Vec::new();
    let mut first_error: Option<String> = None;
    let mut plans: HashMap<String, DeviceEncodingPlan> = HashMap::new();

    for cand in &mut eval_plan.candidates {
        if !cand.eligible {
            continue;
        }
        let Some(printer) = printers.iter().find(|p| p.id == cand.printer_id) else {
            continue;
        };
        let vid = cand
            .variant_id
            .as_deref()
            .unwrap_or(scheduling::PRIMARY_VARIANT_ID);
        let (var_pages, var_dims, var_settings) =
            variant_ref_for_candidate(vid, primary_pages, primary_dims, primary_settings, variants);
        let plan_res = CandidateContext::build(
            printer,
            var_pages,
            var_dims,
            var_settings,
            eval_plan.strategy,
        )
        .and_then(|ctx| plan_candidate_whole_job(&ctx, copies));
        match plan_res {
            Ok(dev_plan) => {
                plans.insert(cand.printer_id.clone(), dev_plan);
            }
            Err(err) => {
                let msg = err.to_string();
                cand.eligible = false;
                cand.rank = None;
                if !cand.reasons.iter().any(|r| r == &msg) {
                    cand.reasons.push(msg.clone());
                }
                if first_error.is_none() {
                    first_error = Some(msg);
                }
                excluded.push(cand.printer_id.clone());
            }
        }
    }

    if !excluded.is_empty() {
        eval_plan
            .targets
            .retain(|t| !excluded.contains(&t.printer_id));
        rerank_pool_plan(eval_plan);
    }
    if let Some(cap) = capacity
        && eval_plan.selected_printer_id.is_some()
    {
        cap.prefer_idle_agent_candidate(eval_plan);
    }
    if !excluded.is_empty() && eval_plan.selected_printer_id.is_none() {
        return Err(precheck_err(
            first_error.unwrap_or_else(|| "当前无可用设备".into()),
        ));
    }
    let selected_plan = eval_plan
        .selected_printer_id
        .as_deref()
        .and_then(|id| plans.remove(id));
    Ok((excluded, selected_plan))
}

/// Convenience wrapper for `store_queue::enqueue_native_pool_with_capacity` where primary pages
/// are packed in `payload`.
pub(crate) fn screen_single_device_pool_packed(
    printers: &[Printer],
    eval_plan: &mut PoolPlan,
    payload: &[u8],
    primary_settings: &PrintSettings,
    copies: u16,
    capacity: Option<&PoolCapacitySnapshot>,
) -> Result<(Vec<String>, Option<DeviceEncodingPlan>)> {
    if !eval_plan.candidates.iter().any(|c| c.eligible) {
        return Ok((Vec::new(), None));
    }
    let pages: Vec<Vec<u8>> = native_payload::unpack(payload)?
        .into_iter()
        .map(|p| p.to_vec())
        .collect();
    let dims = png_dims_list(&pages)?;
    let _ = output_order(pages.len(), copies, primary_settings)?;
    screen_single_device_pool_candidates(
        printers,
        eval_plan,
        &pages,
        &dims,
        primary_settings,
        &[],
        copies,
        capacity,
    )
}
