//! Multi-variant raster validation, batch metadata structures, and snapshot helpers for
//! cross-vendor / cross-resolution native print pools and split batches.
#[path = "native_pool_preview.rs"]
mod preview_helpers;
pub use preview_helpers::{SplitPreviewPlan, SplitPreviewSegment, build_variant_previews};
pub(crate) use preview_helpers::{
    apply_dynamic_variant_summaries, apply_split_variant_segments, build_split_preview,
    dots_to_mm_list, epson_leading_blanks_if_needed, plan_resolved_with_budget,
};

use crate::{
    AppState,
    model::{Printer, digest_hex},
    native_payload, print_profiles,
    print_settings::{JobSourceRef, PrintSettings},
    scheduling::{self, SchedulingStrategy, VariantSpec},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageFormat, Limits, imageops};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, io::Cursor};

/// One extra (non-primary) raster-group variant supplied by the client for cross-vendor or
/// cross-resolution pool dispatch under `width_and_color`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VariantInput {
    pub variant_id: String,
    pub representative_printer_id: String,
    pub settings: PrintSettings,
    pub pages_base64: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Server-validated extra raster variant ready for pool evaluation, preview rendering, or storage.
#[derive(Debug, Clone)]
pub struct ValidatedVariant {
    pub variant_id: String,
    pub representative_printer_id: String,
    pub profile_key: String,
    pub profile: print_profiles::PrintProfile,
    pub settings: PrintSettings,
    pub pages: Vec<Vec<u8>>,
    pub payload: Vec<u8>,
    pub output_order: Vec<usize>,
    pub cut_after: Vec<bool>,
    pub half_cut_after: Vec<Option<bool>>,
    pub leading_pad_dots: Vec<u32>,
    pub pre_print_cut_before: Vec<bool>,
    pub encoded_bytes: usize,
    pub warnings: Vec<String>,
    pub page_dims: Vec<(u32, u32)>,
    pub effective_previews: Option<Vec<crate::protocol::page_record::EffectivePagePreview>>,
}

impl ValidatedVariant {
    pub fn spec(&self) -> VariantSpec {
        VariantSpec {
            variant_id: self.variant_id.clone(),
            profile: self.profile.clone(),
            settings: self.settings.clone(),
        }
    }
}

/// Split segments and later continuations address every rendering in the primary physical order.
pub(crate) fn validate_split_order(variants: &[ValidatedVariant], order: &[usize]) -> Result<()> {
    ensure!(
        variants.iter().all(|v| v.output_order == order),
        "各组打印顺序不一致"
    );
    Ok(())
}

/// Persisted metadata for one deduplicated variant stored in `native_batch_variants`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredVariantMeta {
    pub variant_id: String,
    pub representative_printer_id: String,
    pub profile_key: String,
    pub adapter: String,
    pub settings: PrintSettings,
    pub source_pages: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<print_profiles::PrintProfile>,
}

/// Persisted metadata for a split native batch stored in `native_batches`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeBatchMeta {
    pub id: String,
    pub name: String,
    pub strategy: SchedulingStrategy,
    pub reference_printer_id: String,
    pub total_pages: usize,
    pub source_pages: usize,
    pub copies: u16,
    pub output_order: Vec<usize>,
    pub split: bool,
    pub job_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<JobSourceRef>,
    pub created_at: i64,
}

/// Per-segment view included in batch progress summaries for the Jobs page.
#[derive(Debug, Clone, Serialize)]
pub struct BatchSegmentView {
    pub job_id: String,
    pub printer_id: String,
    pub printer_name: String,
    pub page_start: usize,
    pub page_end: usize,
    pub output_pages: usize,
    pub confirmed_pages: usize,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handled_action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumed_from_job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation_job_id: Option<String>,
    pub created_at: i64,
}

/// Aggregated batch progress summary returned with `GET /api/jobs` and `GET /api/batches/{id}`.
#[derive(Debug, Clone, Serialize)]
pub struct BatchProgressSummary {
    pub batch_id: String,
    pub name: String,
    pub strategy: SchedulingStrategy,
    pub total_pages: usize,
    pub completed_pages: usize,
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dynamic: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unassigned_pages: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unassigned_ranges: Vec<crate::scheduling_copies::PageRange>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub canceled: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub canceled_pages: usize,
    pub segments: Vec<BatchSegmentView>,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

/// Preview metadata for one rejected variant group (settings/profile incompatible on preview).
#[derive(Debug, Clone, Serialize)]
pub struct RejectedVariantPreview {
    pub variant_id: String,
    pub representative_printer_id: String,
    pub reason: String,
}

/// Result of validating client-supplied extra variants.
pub struct ValidatedVariants {
    pub valid: Vec<ValidatedVariant>,
    pub rejected: Vec<RejectedVariantPreview>,
}

/// Freezes the target printer's media identity and raster geometry onto the job assignment so
/// manual recovery can still match candidates even if the failed printer later runs out of tape.
pub fn profile_snapshot(
    printer: &Printer,
    profile: &print_profiles::PrintProfile,
    strategy: SchedulingStrategy,
) -> Value {
    json!({
        "adapter": printer.config.adapter,
        "model": printer.config.model,
        "width_mm": crate::supplies::reported_width_mm(printer),
        "media_color": crate::supplies::normalized_colors(printer),
        "profile_key": scheduling::profile_key(profile),
        "feed_dpi": profile.feed_dpi,
        "head_dpi": profile.head_dpi,
        "printable_height_points": profile.printable_height_points,
        "margin_dots": profile.margin_dots,
        "min_length_dots": profile.min_length_dots,
        "max_length_dots": profile.max_length_dots,
        "scheduling_strategy": strategy,
    })
}

/// Formats a bounded job name with a suffix while keeping UTF-8 byte length within 200 bytes.
pub fn suffixed_job_name(base: &str, suffix: &str) -> String {
    let trimmed = base.trim();
    let budget = 200usize.saturating_sub(suffix.len());
    let mut out = String::new();
    for ch in trimmed.chars() {
        if out.len() + ch.len_utf8() > budget {
            break;
        }
        out.push(ch);
    }
    format!("{}{suffix}", out.trim_end())
}

/// Validates and decodes extra client-supplied raster variants under the shared 20 MiB source
/// budget and 4-group cap (`1 primary + <= 3 extra`).
///
/// When `for_preview` is true, representative settings/profile mismatches are collected in
/// `rejected` so only that group's candidates become ineligible; structural/size/pixel-contract
/// violations still fail with an error.
pub fn validate_extra_variants(
    state: &AppState,
    primary_decoded_bytes: usize,
    expected_page_count: usize,
    copies: u16,
    raw_variants: Vec<VariantInput>,
    for_preview: bool,
) -> Result<ValidatedVariants> {
    ensure!(
        raw_variants.len() < scheduling::MAX_VARIANTS,
        "最多支持 {} 组机型配置",
        scheduling::MAX_VARIANTS
    );
    let mut total_bytes = primary_decoded_bytes;
    let mut seen_ids = HashSet::new();
    seen_ids.insert(scheduling::PRIMARY_VARIANT_ID.to_owned());
    let mut valid = Vec::with_capacity(raw_variants.len());
    let mut rejected = Vec::new();

    for raw in raw_variants {
        ensure!(
            !raw.variant_id.is_empty()
                && raw.variant_id.len() <= 64
                && raw
                    .variant_id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "机型分组标识无效"
        );
        ensure!(seen_ids.insert(raw.variant_id.clone()), "机型分组标识重复");
        ensure!(
            raw.pages_base64.len() == expected_page_count,
            "各组标签张数不一致"
        );
        let (pages, bytes) = decode_pages_within_budget(raw.pages_base64, total_bytes)?;
        total_bytes = bytes;

        let Some(rep) = state.store.printer(&raw.representative_printer_id)? else {
            if for_preview {
                rejected.push(RejectedVariantPreview {
                    variant_id: raw.variant_id,
                    representative_printer_id: raw.representative_printer_id,
                    reason: "候选设备已删除".into(),
                });
                continue;
            }
            anyhow::bail!("分组代表设备不存在，请重新预览");
        };
        if let Err(err) = state.config.printer(&rep.config) {
            if for_preview {
                rejected.push(RejectedVariantPreview {
                    variant_id: raw.variant_id,
                    representative_printer_id: raw.representative_printer_id,
                    reason: err.to_string(),
                });
                continue;
            }
            return Err(err);
        }
        // Validate extra pool variant source pages first; per-segment 64 MB / 10 MB / copies_max
        // budgets are enforced by the pool planner on each actual segment (or whole job on
        // single-device fallback).
        let planned = match crate::native_api::plan_for_pool_with_preview(
            &rep,
            &pages,
            copies,
            raw.settings,
            for_preview,
        ) {
            Ok(plan) => plan,
            Err(err) => {
                if for_preview {
                    rejected.push(RejectedVariantPreview {
                        variant_id: raw.variant_id,
                        representative_printer_id: raw.representative_printer_id,
                        reason: err.to_string(),
                    });
                    continue;
                }
                return Err(err);
            }
        };
        let payload = if for_preview {
            Vec::new()
        } else {
            native_payload::pack(&pages)?
        };
        let mut warnings = raw.warnings;
        warnings.extend(planned.warnings);
        let profile_key = scheduling::profile_key(&planned.profile);
        valid.push(ValidatedVariant {
            variant_id: raw.variant_id,
            representative_printer_id: raw.representative_printer_id,
            profile_key,
            profile: planned.profile,
            settings: planned.settings,
            pages,
            payload,
            output_order: planned.order,
            cut_after: planned.cut_after,
            half_cut_after: planned.half_cut_after,
            leading_pad_dots: planned.leading_pad_dots,
            pre_print_cut_before: planned.pre_print_cut_before,
            encoded_bytes: planned.encoded_bytes,
            warnings,
            page_dims: planned.page_dims,
            effective_previews: planned.effective_previews,
        });
    }
    Ok(ValidatedVariants { valid, rejected })
}

pub(crate) fn decode_pages_within_budget(
    values: Vec<String>,
    initial_bytes: usize,
) -> Result<(Vec<Vec<u8>>, usize)> {
    ensure!(
        (1..=native_payload::MAX_SOURCE_PAGES).contains(&values.len()),
        "标签须在 1 到 100 张内"
    );
    let mut total = initial_bytes;
    let mut pages = Vec::with_capacity(values.len());
    for value in values {
        ensure!(
            value.len() <= native_payload::MAX_PAGE_BYTES.div_ceil(3) * 4,
            "单张 PNG 须在 8 MB 以内"
        );
        let png = STANDARD.decode(value)?;
        total = total
            .checked_add(png.len())
            .filter(|n| *n <= native_payload::MAX_SOURCE_BYTES)
            .ok_or_else(|| anyhow::anyhow!("图像总大小超过 20 MB"))?;
        ensure!(
            !png.is_empty() && png.len() <= native_payload::MAX_PAGE_BYTES,
            "单张 PNG 须在 8 MB 以内"
        );
        pages.push(png);
    }
    Ok((pages, total))
}

/// Verifies PNG signature, chunk framing, absence of APNG `acTL`, and trailing-byte-free `IEND`.
pub(crate) fn validate_plain_png(payload: &[u8]) -> Result<()> {
    ensure!(
        payload.starts_with(b"\x89PNG\r\n\x1a\n"),
        "图像必须为 PNG 格式"
    );
    let mut offset = 8usize;
    while offset < payload.len() {
        ensure!(payload.len() - offset >= 12, "PNG 文件不完整");
        let length = u32::from_be_bytes(payload[offset..offset + 4].try_into()?) as usize;
        let end = offset
            .checked_add(12)
            .and_then(|n| n.checked_add(length))
            .context("PNG 文件已损坏")?;
        ensure!(end <= payload.len(), "PNG 文件不完整");
        let kind = &payload[offset + 4..offset + 8];
        ensure!(kind != b"acTL", "不支持动态 PNG");
        if kind == b"IEND" {
            ensure!(length == 0 && end == payload.len(), "PNG 文件结尾无效");
            return Ok(());
        }
        offset = end;
    }
    bail!("PNG 文件不完整")
}

/// Validates a single binary monochrome PNG once and optionally returns a mirrored PNG preview,
/// avoiding redundant PNG decodes and 4x RGBA8 expansion for grayscale (`L8`) inputs.
pub(crate) fn validate_binary_page(
    bytes: &[u8],
    profile: &print_profiles::PrintProfile,
    mirror_preview: bool,
) -> Result<(u32, u32, Option<Vec<u8>>)> {
    validate_plain_png(bytes)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    if profile.upright_bitmap {
        let max_w = profile
            .max_bitmap_width_dots
            .unwrap_or(profile.printable_height_points);
        let max_h = profile
            .max_bitmap_height_dots
            .unwrap_or(profile.max_length_dots);
        limits.max_image_width = Some(max_w);
        limits.max_image_height = Some(max_h);
    } else {
        limits.max_image_width = Some(profile.max_length_dots);
        limits.max_image_height = Some(profile.printable_height_points);
    }
    let decoder = crate::imaging::open_png_decoder(bytes, limits)?;
    ensure!(
        !decoder
            .is_apng()
            .map_err(|err| crate::imaging::map_image_error(err, "PNG 图像无法读取"))?,
        "不支持动态 PNG"
    );
    let (w, h) = decoder.dimensions();
    if profile.upright_bitmap {
        let max_w = profile
            .max_bitmap_width_dots
            .unwrap_or(profile.printable_height_points);
        let max_h = profile
            .max_bitmap_height_dots
            .unwrap_or(profile.max_length_dots);
        ensure!(
            w >= 1 && w <= max_w && h >= 1 && h <= max_h,
            "图像尺寸超出标签范围"
        );
    } else {
        ensure!(
            w >= profile.min_length_dots
                && w <= profile.max_length_dots
                && h == profile.printable_height_points,
            "图像尺寸与设备设置不符"
        );
    }
    ensure!(
        u64::from(w) * u64::from(h) <= crate::imaging::MAX_PIXELS
            && decoder.total_bytes() <= 64 * 1024 * 1024,
        "图像超出大小限制"
    );
    let decoded = crate::imaging::finish_image_decode(decoder)?;
    let gray: Option<GrayImage> = match decoded {
        DynamicImage::ImageLuma8(gray) => {
            ensure!(
                gray.as_raw().iter().all(|&p| p == 0 || p == 255),
                "请先完成黑白预览后再打印"
            );
            mirror_preview.then_some(gray)
        }
        other => {
            let rgba = other.into_rgba8();
            for pixel in rgba.pixels() {
                let v = pixel.0;
                ensure!(
                    v[3] == 255 && v[0] == v[1] && v[1] == v[2] && matches!(v[0], 0 | 255),
                    "请先完成黑白预览后再打印"
                );
            }
            mirror_preview.then(|| DynamicImage::ImageRgba8(rgba).into_luma8())
        }
    };
    let mirrored = match gray {
        Some(gray) => {
            let flipped = imageops::flip_horizontal(&gray);
            let mut out = Cursor::new(Vec::new());
            DynamicImage::ImageLuma8(flipped).write_to(&mut out, ImageFormat::Png)?;
            Some(out.into_inner())
        }
        None => None,
    };
    Ok((w, h, mirrored))
}

pub(crate) fn extra_variants_fingerprint(
    base_fingerprint: &str,
    split: bool,
    variants: &[VariantInput],
) -> Result<String> {
    let variant_digests: Vec<_> = variants
        .iter()
        .map(|v| {
            (
                &v.variant_id,
                &v.representative_printer_id,
                &v.settings,
                v.pages_base64
                    .iter()
                    .map(|p| digest_hex(p.as_bytes()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    Ok(digest_hex(&serde_json::to_vec(&(
        "multi-variant-split-v1",
        base_fingerprint,
        split,
        variant_digests,
    ))?))
}
