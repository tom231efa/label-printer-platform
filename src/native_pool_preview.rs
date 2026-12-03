//! Preview planning, variant serialization, and split-segment preview helpers for `native_pool`.
use super::{ValidatedVariant, ValidatedVariants};
use crate::{
    AppState,
    model::Printer,
    native_api::Plan,
    native_encoding_plan::plan_static_split_batch,
    native_payload, print_profiles,
    print_settings::{PrintSettings, output_order},
    scheduling,
    scheduling_split::SplitSegment,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Converts per-output-page leading pad dot counts to millimetres using `feed_dpi`.
pub(crate) fn dots_to_mm_list(dots: &[u32], feed_dpi: u32) -> Vec<f64> {
    if feed_dpi == 0 {
        return vec![0.0; dots.len()];
    }
    dots.iter()
        .map(|&d| f64::from(d) * 25.4 / f64::from(feed_dpi))
        .collect()
}

/// Measures per-source-page leading blank columns for Epson continuous cutting jobs (both ON and
/// OFF) so `leading_pad_dots` and `pre_print_cut_before` match the exact send-order wire behavior.
pub(crate) fn epson_leading_blanks_if_needed(
    printer: &Printer,
    pages: &[Vec<u8>],
    settings: &PrintSettings,
) -> Result<Option<Vec<u32>>> {
    if printer.config.adapter != crate::models::ADAPTER_EPSON_LABELWORKS
        || settings.cut_mode == crate::print_settings::CutMode::None
    {
        return Ok(None);
    }
    let width = print_profiles::effective_width(printer)?;
    let device = crate::protocol::epson::profile(&printer.config.model)?;
    let options = print_profiles::epson_options(&printer.config.model, settings)?;
    let status =
        serde_json::from_value::<crate::protocol::epson::EpsonStatus>(printer.capabilities.clone())
            .ok()
            .filter(|s| s.model == printer.config.model);
    let media_type = status
        .as_ref()
        .map(|s| s.media_type)
        .or(options.expected_media_type)
        .unwrap_or(0);
    if crate::protocol::epson::options::precut::is_fixed_length_media(
        device,
        width,
        media_type,
        status.as_ref(),
    ) {
        return Ok(None);
    }
    let blanks = crate::protocol::epson::options::precut::measure_pages_leading_blanks(
        &printer.config.model,
        pages,
        width,
        &options,
        status.as_ref(),
    )?;
    Ok(Some(blanks))
}

/// Plans order, cut actions, leading-blank padding, and encoded byte budget from already-validated
/// page metadata `(width, height, raw_png_bytes)`, with an optional compressed-size fallback
/// closure when a compressed adapter's worst-case bound exceeds 64 MB or `channel_limit`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_resolved_with_budget<F>(
    printer: &Printer,
    page_meta: &[(u32, u32, usize)],
    copies: u16,
    settings: PrintSettings,
    profile: print_profiles::PrintProfile,
    leading_blanks: Option<&[u32]>,
    channel_limit: Option<usize>,
    resolve_table: F,
) -> Result<Plan>
where
    F: FnOnce() -> Result<Option<crate::native_dispatch::CompressedSizeTable>>,
{
    let order = output_order(page_meta.len(), copies, &settings)?;
    let page_dims = page_meta.iter().map(|&(w, h, _)| (w, h)).collect();
    let planned = crate::native_dispatch::plan_adapter_exact_budget(
        printer,
        page_meta,
        &order,
        copies,
        &settings,
        leading_blanks,
        channel_limit,
        resolve_table,
    )?;
    ensure!(
        planned.cut_after.len() == order.len()
            && planned.half_cut_after.len() == order.len()
            && planned.leading_pad_dots.len() == order.len()
            && planned.pre_print_cut_before.len() == order.len(),
        "切割设置异常，无法创建任务"
    );
    Ok(Plan {
        settings,
        profile,
        order,
        cut_after: planned.cut_after,
        half_cut_after: planned.half_cut_after,
        leading_pad_dots: planned.leading_pad_dots,
        pre_print_cut_before: planned.pre_print_cut_before,
        encoded_bytes: planned.encoded_bytes,
        page_lengths_mm: planned.page_lengths_mm,
        page_feed_lengths_mm: planned.page_feed_lengths_mm,
        page_records: Vec::new(),
        warnings: planned.warnings,
        page_dims,
        effective_previews: None,
    })
}

/// Builds the preview JSON entries for the primary group plus every validated/rejected variant,
/// reusing the top-level `source_pages` for `"primary"` so PNG bytes are never duplicated.
pub fn build_variant_previews(
    primary_printer: &Printer,
    primary_profile: &print_profiles::PrintProfile,
    primary_settings: &PrintSettings,
    primary_warnings: &[String],
    primary_page_dims: &[(u32, u32)],
    validated: &ValidatedVariants,
    plan: &scheduling::PoolPlan,
) -> Result<Vec<Value>> {
    let mut printers_by_variant: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for cand in &plan.candidates {
        if let Some(vid) = &cand.variant_id {
            printers_by_variant
                .entry(vid.clone())
                .or_default()
                .push(cand.printer_id.clone());
        }
    }
    let primary_key = scheduling::profile_key(primary_profile);
    let mut list = vec![json!({
        "variant_id": scheduling::PRIMARY_VARIANT_ID,
        "representative_printer_id": primary_printer.id,
        "adapter": primary_profile.adapter,
        "model": primary_profile.model,
        "profile_key": primary_key,
        "eligible": true,
        "error": Value::Null,
        "effective_settings": primary_settings,
        "profile": primary_profile,
        "use_primary_pages": true,
        "page_dimensions": primary_page_dims
            .iter()
            .map(|(w, h)| json!({"width": w, "height": h}))
            .collect::<Vec<_>>(),
        "warnings": primary_warnings,
        "printer_ids": printers_by_variant
            .get(scheduling::PRIMARY_VARIANT_ID)
            .cloned()
            .unwrap_or_else(|| vec![primary_printer.id.clone()]),
    })];

    let mut preview_bytes = 0usize;
    for variant in &validated.valid {
        let mut source_pages = Vec::new();
        if let Some(previews) = variant.effective_previews.as_deref() {
            source_pages.reserve(previews.len());
            for preview in previews {
                preview_bytes = preview_bytes
                    .checked_add(preview.png_bytes.len())
                    .filter(|n| *n <= native_payload::MAX_SOURCE_BYTES)
                    .context("预览图像总大小超过 20 MB")?;
                source_pages.push(json!({
                    "png_base64": STANDARD.encode(&preview.png_bytes),
                    "width": preview.width,
                    "height": preview.height,
                }));
            }
        } else {
            source_pages.reserve(variant.pages.len());
            for (png, &(width, height)) in variant.pages.iter().zip(&variant.page_dims) {
                preview_bytes = preview_bytes
                    .checked_add(png.len())
                    .filter(|n| *n <= native_payload::MAX_SOURCE_BYTES)
                    .context("预览图像总大小超过 20 MB")?;
                source_pages.push(json!({
                    "png_base64": STANDARD.encode(png),
                    "width": width,
                    "height": height,
                }));
            }
        }
        list.push(json!({
            "variant_id": variant.variant_id,
            "representative_printer_id": variant.representative_printer_id,
            "adapter": variant.profile.adapter,
            "model": variant.profile.model,
            "profile_key": variant.profile_key,
            "eligible": true,
            "error": Value::Null,
            "effective_settings": variant.settings,
            "profile": variant.profile,
            "source_pages": source_pages,
            "output_order": variant.output_order,
            "cut_after": variant.cut_after,
            "half_cut_after": variant.half_cut_after,
            "leading_pad_dots": variant.leading_pad_dots,
            "leading_pad_mm": dots_to_mm_list(&variant.leading_pad_dots, variant.profile.feed_dpi),
            "pre_print_cut_before": variant.pre_print_cut_before,
            "half_cut_requested": variant.settings.half_cut,
            "encoded_bytes": variant.encoded_bytes,
            "warnings": variant.warnings,
            "printer_ids": printers_by_variant
                .get(&variant.variant_id)
                .cloned()
                .unwrap_or_default(),
        }));
    }
    for rej in &validated.rejected {
        list.push(json!({
            "variant_id": rej.variant_id,
            "representative_printer_id": rej.representative_printer_id,
            "eligible": false,
            "error": rej.reason,
            "printer_ids": [],
        }));
    }
    Ok(list)
}

/// Applies per-variant dynamic feasible-segment summaries onto `variants_json` so every model tab
/// displays the real aggregated per-sheet cut, half-cut, pre-print-cut, and feed-length records
/// of its own feasible segments instead of whole-job single-device assumptions.
pub(crate) fn apply_dynamic_variant_summaries(
    variants_json: &mut [Value],
    summary: &crate::native_encoding_plan::DynamicPreviewSummary,
) {
    for entry in variants_json.iter_mut() {
        let Some(obj) = entry.as_object_mut() else {
            continue;
        };
        if obj.get("eligible").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(vid) = obj
            .get("variant_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            continue;
        };
        let Some(v_sum) = summary.by_variant.get(&vid) else {
            continue;
        };
        obj.insert("cut_after".into(), json!(v_sum.cut_after));
        obj.insert(
            "cut_after_uncertain".into(),
            json!(v_sum.cut_after_uncertain),
        );
        obj.insert("half_cut_after".into(), json!(v_sum.half_cut_after));
        obj.insert(
            "half_cut_after_uncertain".into(),
            json!(v_sum.half_cut_after_uncertain),
        );
        obj.insert("leading_pad_dots".into(), json!(v_sum.leading_pad_dots));
        obj.insert("leading_pad_mm".into(), json!(v_sum.leading_pad_mm));
        obj.insert(
            "pre_print_cut_before".into(),
            json!(v_sum.pre_print_cut_before),
        );
        obj.insert(
            "pre_print_cut_uncertain".into(),
            json!(v_sum.pre_print_cut_uncertain),
        );
        obj.insert(
            "pre_print_cut_estimated".into(),
            json!(v_sum.pre_print_cut_estimated),
        );
        obj.insert("page_lengths_mm".into(), json!(v_sum.page_lengths_mm));
        obj.insert("total_length_mm".into(), json!(v_sum.total_length_mm));
        obj.insert("length_estimated".into(), json!(v_sum.length_estimated));
    }
}

/// Overlays concrete static-split segment records onto the owning variant's preview entry so
/// model tabs reflect the exact per-segment encoded cuts, pads, and feed lengths.
pub(crate) fn apply_split_variant_segments(
    variants_json: &mut [Value],
    split_plan: &SplitPreviewPlan,
) {
    if !split_plan.split_active {
        return;
    }
    let total = split_plan.total_pages;
    for entry in variants_json.iter_mut() {
        let Some(obj) = entry.as_object_mut() else {
            continue;
        };
        if obj.get("eligible").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(vid) = obj
            .get("variant_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            continue;
        };
        let matching: Vec<&SplitPreviewSegment> = split_plan
            .segments
            .iter()
            .filter(|s| s.segment.variant_id == vid)
            .collect();
        if matching.is_empty() {
            continue;
        }
        let mut cut_after: Vec<bool> = obj
            .get("cut_after")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|v: &Vec<bool>| v.len() == total)
            .unwrap_or_else(|| vec![false; total]);
        let mut half_cut_after: Vec<Option<bool>> = obj
            .get("half_cut_after")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|v: &Vec<Option<bool>>| v.len() == total)
            .unwrap_or_else(|| vec![Some(false); total]);
        let mut leading_pad_dots: Vec<u32> = obj
            .get("leading_pad_dots")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|v: &Vec<u32>| v.len() == total)
            .unwrap_or_else(|| vec![0; total]);
        let mut leading_pad_mm: Vec<f64> = obj
            .get("leading_pad_mm")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|v: &Vec<f64>| v.len() == total)
            .unwrap_or_else(|| vec![0.0; total]);
        let mut pre_print_cut_before: Vec<bool> = obj
            .get("pre_print_cut_before")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|v: &Vec<bool>| v.len() == total)
            .unwrap_or_else(|| vec![false; total]);
        let mut page_lengths_mm: Option<Vec<f64>> = obj
            .get("page_lengths_mm")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .filter(|v: &Vec<f64>| v.len() == total);

        for seg in matching {
            let base = seg.segment.page_start.saturating_sub(1);
            let count = seg.segment.page_count;
            if let Some(cuts) = seg.cut_after.as_ref() {
                for (i, &c) in cuts.iter().take(count).enumerate() {
                    if base + i < total {
                        cut_after[base + i] = c;
                    }
                }
            }
            if let Some(halfs) = seg.half_cut_after.as_ref() {
                for (i, &h) in halfs.iter().take(count).enumerate() {
                    if base + i < total {
                        half_cut_after[base + i] = h;
                    }
                }
            }
            if let Some(pads) = seg.leading_pad_dots.as_ref() {
                for (i, &d) in pads.iter().take(count).enumerate() {
                    if base + i < total {
                        leading_pad_dots[base + i] = d;
                    }
                }
            }
            if let Some(pads_mm) = seg.leading_pad_mm.as_ref() {
                for (i, &m) in pads_mm.iter().take(count).enumerate() {
                    if base + i < total {
                        leading_pad_mm[base + i] = m;
                    }
                }
            }
            if let Some(pre) = seg.pre_print_cut_before.as_ref() {
                for (i, &p) in pre.iter().take(count).enumerate() {
                    if base + i < total {
                        pre_print_cut_before[base + i] = p;
                    }
                }
            }
            if let Some(lens) = seg.page_lengths_mm.as_ref() {
                if let Some(arr) = page_lengths_mm.as_mut() {
                    for (i, &l) in lens.iter().take(count).enumerate() {
                        if base + i < total {
                            arr[base + i] = l;
                        }
                    }
                } else if count == total {
                    page_lengths_mm = Some(lens.clone());
                }
            }
        }
        obj.insert("cut_after".into(), json!(cut_after));
        obj.insert("cut_after_uncertain".into(), json!(vec![false; total]));
        obj.insert("half_cut_after".into(), json!(half_cut_after));
        obj.insert("half_cut_after_uncertain".into(), json!(vec![false; total]));
        obj.insert("leading_pad_dots".into(), json!(leading_pad_dots));
        obj.insert("leading_pad_mm".into(), json!(leading_pad_mm));
        obj.insert("pre_print_cut_before".into(), json!(pre_print_cut_before));
        obj.insert("pre_print_cut_uncertain".into(), json!(vec![false; total]));
        if let Some(lens) = page_lengths_mm {
            let total_mm: f64 = lens.iter().sum();
            obj.insert("page_lengths_mm".into(), json!(lens));
            obj.insert("total_length_mm".into(), json!(total_mm));
            obj.insert("length_estimated".into(), json!(false));
        }
    }
}

/// One segment of a split preview, carrying the exact per-page cut plan, physical lengths, and
/// derived settings that the corresponding segment job will execute.
#[derive(Debug, Clone, Serialize)]
pub struct SplitPreviewSegment {
    #[serde(flatten)]
    pub segment: SplitSegment,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut_after: Option<Vec<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub half_cut_after: Option<Vec<Option<bool>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leading_pad_dots: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leading_pad_mm: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_lengths_mm: Option<Vec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre_print_cut_before: Option<Vec<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_settings: Option<PrintSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<print_profiles::PrintProfile>,
}

/// Preview-only wrapper around `SplitPlan` attaching per-segment cut plans without altering
/// the core `SplitPlan` / `SplitSegment` shapes.
#[derive(Debug, Clone, Serialize)]
pub struct SplitPreviewPlan {
    pub total_pages: usize,
    pub split_active: bool,
    pub segments: Vec<SplitPreviewSegment>,
}

fn empty_preview_segment(segment: SplitSegment) -> SplitPreviewSegment {
    SplitPreviewSegment {
        segment,
        cut_after: None,
        half_cut_after: None,
        leading_pad_dots: None,
        leading_pad_mm: None,
        page_lengths_mm: None,
        pre_print_cut_before: None,
        effective_settings: None,
        profile: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_split_preview(
    state: &AppState,
    pool_printers: &[Printer],
    eval_plan: &mut scheduling::PoolPlan,
    order: &[usize],
    primary_pages: &[Vec<u8>],
    primary_dims: &[(u32, u32)],
    primary_settings: &PrintSettings,
    variants: &[ValidatedVariant],
    copies: u16,
    split_requested: bool,
) -> Result<(
    SplitPreviewPlan,
    Option<crate::native_encoding_plan::DeviceEncodingPlan>,
    Option<String>,
)> {
    let cap_snap = crate::agent::pool_capacity::PoolCapacitySnapshot::capture(state, pool_printers);
    let (dist, _) = plan_static_split_batch(
        pool_printers,
        eval_plan,
        primary_pages,
        primary_dims,
        primary_settings,
        variants,
        order,
        copies,
        split_requested,
        Some(&cap_snap),
    )?;
    let plan_fingerprint = if !dist.segments.is_empty() {
        let mut refs = Vec::with_capacity(dist.segments.len());
        for planned in &dist.segments {
            if let Some(printer) = pool_printers
                .iter()
                .find(|p| p.id == planned.segment.printer_id)
            {
                refs.push(crate::native_plan_fingerprint::ConcreteSegmentRef {
                    page_start: planned.segment.page_start,
                    page_end: planned.segment.page_end,
                    printer,
                    encoding: &planned.encoding,
                });
            }
        }
        if refs.len() == dist.segments.len() {
            Some(crate::native_plan_fingerprint::compute_concrete_plan_fingerprint(order, &refs)?)
        } else {
            None
        }
    } else {
        None
    };
    let mut single_plan = None;
    let mut segments = Vec::with_capacity(dist.segments.len());
    let is_single = !dist.split_active && dist.segments.len() == 1;
    for planned in dist.segments {
        if !split_requested || !dist.split_active {
            if is_single {
                eval_plan.selected_printer_id = Some(planned.segment.printer_id.clone());
                single_plan = Some(planned.encoding);
            }
            segments.push(empty_preview_segment(planned.segment));
            continue;
        }
        segments.push(SplitPreviewSegment {
            segment: planned.segment,
            cut_after: Some(planned.encoding.plan.cut_after),
            half_cut_after: Some(planned.encoding.plan.half_cut_after),
            leading_pad_dots: Some(planned.encoding.plan.leading_pad_dots),
            leading_pad_mm: Some(planned.encoding.leading_pad_mm),
            page_lengths_mm: Some(planned.encoding.page_lengths_mm),
            pre_print_cut_before: Some(planned.encoding.plan.pre_print_cut_before),
            effective_settings: Some(planned.encoding.plan.settings),
            profile: Some(planned.encoding.plan.profile),
        });
    }
    Ok((
        SplitPreviewPlan {
            total_pages: order.len(),
            split_active: dist.split_active,
            segments,
        },
        single_plan,
        plan_fingerprint,
    ))
}
