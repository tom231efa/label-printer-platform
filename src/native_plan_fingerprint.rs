//! Canonical confirmation-plan fingerprinting shared by `POST /api/print/preview` and all four
//! atomic enqueue paths (`Fixed`, `Pool` single-device, `Pool` static split, and `Pool` dynamic
//! multi-copy).
//!
//! Any drift between confirmation preview and queue insertion that changes ordered source images
//! (effective pixel digests or raw variant page digests), any wire-affecting [`PrintSettings`]
//! field, confirmed output order, per-page definite cut/half-cut/pre-print-cut actions,
//! lengths/pads, target device assignments, media signatures, or printable-area/label shapes
//! produces a different SHA-256 `plan_fingerprint` and rejects enqueue with [`PlanChangedError`]
//! (HTTP 409, `error_category: "plan_changed"`). Positions explicitly marked uncertain ("待定") on
//! the confirmation screen omit the uncommitted value from the fingerprint.
use crate::{
    model::{Printer, digest_hex},
    models::ADAPTER_EPSON_LABELWORKS,
    native_encoding_plan::{DeviceEncodingPlan, DynamicPreviewSummary},
    native_pool::ValidatedVariant,
    print_profiles::{self, PrintProfile},
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::page_record::{EffectivePixelFormat, mm_to_um},
    scheduling::{self, PoolPlan},
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;

pub const PLAN_CHANGED_CATEGORY: &str = "plan_changed";
pub const PLAN_CHANGED_MESSAGE: &str = "设备状态已变，请重新确认";

/// Typed error returned whenever live device/queue/media/request state no longer matches the
/// client's confirmed `plan_fingerprint` at enqueue time. Mapped to HTTP 409 + `plan_changed`.
#[derive(Debug)]
pub struct PlanChangedError(pub String);

impl PlanChangedError {
    pub fn err() -> anyhow::Error {
        anyhow::Error::new(Self(PLAN_CHANGED_MESSAGE.to_owned()))
    }
}

impl std::fmt::Display for PlanChangedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlanChangedError {}

pub(crate) struct ConcreteSegmentRef<'a> {
    pub page_start: usize,
    pub page_end: usize,
    pub printer: &'a Printer,
    pub encoding: &'a DeviceEncodingPlan,
}

/// Canonical projection of ALL wire/output-affecting [`PrintSettings`] fields.
/// Built via exhaustive struct destructuring so adding any field to [`PrintSettings`] requires an
/// explicit audit decision at compile time.
#[derive(Serialize)]
struct CanonicalWireSettings<'a> {
    mode: PrintMode,
    density: Option<i8>,
    cut_mode: CutMode,
    cut_every_n: Option<u16>,
    cut_first_group_n: Option<u16>,
    half_cut: bool,
    half_cut_continuous: bool,
    half_cut_error_detection: bool,
    drop_stop: bool,
    chain_print: bool,
    special_tape_no_cut: bool,
    margin_um: Option<i64>,
    mirror: bool,
    expected_media_type: Option<u8>,
    media_code: Option<&'a str>,
    cut_at_end: Option<bool>,
    label_width_um: Option<i64>,
    label_length_um: Option<i64>,
    media_sense: Option<&'a str>,
    gap_um: Option<i64>,
    gap_offset_um: Option<i64>,
    speed_ips: Option<&'a str>,
    rotate_180: Option<bool>,
    thermal_mode: Option<&'a str>,
    post_print: Option<&'a str>,
    backfeed_after_cut: Option<bool>,
    fbpl_quality: Option<&'a str>,
    rfid_media: Option<bool>,
    peeler: Option<bool>,
    wait_tenths: Option<i64>,
    media_block_base64: Option<&'a str>,
    two_color: Option<bool>,
    brightness: Option<i8>,
    color_balance: Option<[i8; 3]>,
    bicolor_dither: Option<bool>,
    custom_record: Option<&'a str>,
    die_cut_width_offset: Option<i8>,
    die_cut_length_offset: Option<i8>,
    pre_print_cut: Option<bool>,
}

fn canonical_wire_settings(s: &PrintSettings) -> CanonicalWireSettings<'_> {
    let PrintSettings {
        mode,
        density,
        cut_mode,
        cut_every_n,
        cut_first_group_n,
        half_cut,
        half_cut_continuous,
        half_cut_error_detection,
        drop_stop,
        chain_print,
        special_tape_no_cut,
        margin_mm,
        mirror,
        // Output-order selectors only; emit zero wire commands and are already bound by
        // `global_order` and per-page `pixel_digest` (avoids false mismatch on split single-device
        // fallback compaction).
        reverse_order: _,
        collate: _,
        expected_media_type,
        // Validation-only operator acknowledgement gate; emits zero wire bytes.
        acknowledge_media_recommendations: _,
        media_code,
        cut_at_end,
        label_width_mm,
        label_length_mm,
        media_sense,
        gap_mm,
        gap_offset_mm,
        speed_ips,
        rotate_180,
        thermal_mode,
        post_print,
        backfeed_after_cut,
        fbpl_quality,
        rfid_media,
        peeler,
        wait_sec,
        media_block_base64,
        two_color,
        brightness,
        color_balance,
        bicolor_dither,
        custom_record,
        die_cut_width_offset,
        die_cut_length_offset,
        pre_print_cut,
    } = s;
    CanonicalWireSettings {
        mode: *mode,
        density: *density,
        cut_mode: *cut_mode,
        cut_every_n: *cut_every_n,
        cut_first_group_n: *cut_first_group_n,
        half_cut: *half_cut,
        half_cut_continuous: *half_cut_continuous,
        half_cut_error_detection: *half_cut_error_detection,
        drop_stop: *drop_stop,
        chain_print: *chain_print,
        special_tape_no_cut: *special_tape_no_cut,
        margin_um: margin_mm.map(mm_to_um),
        mirror: *mirror,
        expected_media_type: *expected_media_type,
        media_code: media_code.as_deref(),
        cut_at_end: *cut_at_end,
        label_width_um: label_width_mm.map(mm_to_um),
        label_length_um: label_length_mm.map(mm_to_um),
        media_sense: media_sense.as_deref(),
        gap_um: gap_mm.map(mm_to_um),
        gap_offset_um: gap_offset_mm.map(mm_to_um),
        speed_ips: speed_ips.as_deref(),
        rotate_180: *rotate_180,
        thermal_mode: thermal_mode.as_deref(),
        post_print: post_print.as_deref(),
        backfeed_after_cut: *backfeed_after_cut,
        fbpl_quality: fbpl_quality.as_deref(),
        rfid_media: *rfid_media,
        peeler: *peeler,
        wait_tenths: wait_sec.map(|v| {
            if v.is_finite() {
                (v * 10.0).round() as i64
            } else {
                0
            }
        }),
        media_block_base64: media_block_base64.as_deref().map(str::trim),
        two_color: *two_color,
        brightness: *brightness,
        color_balance: *color_balance,
        bicolor_dither: *bicolor_dither,
        custom_record: custom_record.as_deref().filter(|v| !v.is_empty()),
        die_cut_width_offset: *die_cut_width_offset,
        die_cut_length_offset: *die_cut_length_offset,
        pre_print_cut: *pre_print_cut,
    }
}

#[derive(Serialize)]
struct DeviceMediaIdentity<'a> {
    printer_id: &'a str,
    target_fingerprint: String,
    media_signature: Option<String>,
    adapter: &'a str,
    model: &'a str,
    feed_dpi: u32,
    head_dpi: u32,
    printable_height_points: u32,
    margin_dots: u16,
    label_width_um: Option<i64>,
    label_length_um: Option<i64>,
    media_shape: Option<&'a str>,
    printable_area_sig: String,
    label_shape_json: String,
    wire_settings: CanonicalWireSettings<'a>,
}

#[derive(Serialize)]
struct ConcretePageFingerprint<'a> {
    source_index: usize,
    pixel_digest: &'a str,
    pixel_format: EffectivePixelFormat,
    width_dots: u32,
    height_dots: u32,
    raw_has_ink: bool,
    effective_has_ink: bool,
    cut_after: bool,
    half_cut_active: bool,
    pre_print_cut_before: bool,
    leading_pad_dots: u32,
    label_length_um: i64,
    feed_length_um: i64,
}

#[derive(Serialize)]
struct ConcreteSegmentFingerprint<'a> {
    page_start: usize,
    page_end: usize,
    device: DeviceMediaIdentity<'a>,
    pages: Vec<ConcretePageFingerprint<'a>>,
}

#[derive(Serialize)]
struct DynamicDeviceEntry<'a> {
    device: DeviceMediaIdentity<'a>,
    source_page_digests: Vec<String>,
}

#[derive(Serialize)]
struct DynamicPageFingerprint {
    source_index: usize,
    cut_after: Option<bool>,
    half_cut_active: Option<bool>,
    pre_print_cut_before: Option<bool>,
    leading_pad_dots: u32,
    page_length_um: i64,
}

fn effective_half_cut_active(raw: Option<bool>, settings: &PrintSettings, adapter: &str) -> bool {
    match raw {
        Some(v) => v,
        None => {
            adapter == ADAPTER_EPSON_LABELWORKS
                && (settings.half_cut || settings.half_cut_continuous)
        }
    }
}

fn device_identity<'a>(
    printer: &'a Printer,
    profile: &'a PrintProfile,
    settings: &'a PrintSettings,
) -> DeviceMediaIdentity<'a> {
    let media_signature = print_profiles::media_signature(printer).ok().flatten();
    let label_shape_json = serde_json::to_string(&profile.label_shape).unwrap_or_default();
    DeviceMediaIdentity {
        printer_id: &printer.id,
        target_fingerprint: printer.config.target_fingerprint(),
        media_signature,
        adapter: &printer.config.adapter,
        model: &printer.config.model,
        feed_dpi: profile.feed_dpi,
        head_dpi: profile.head_dpi,
        printable_height_points: profile.printable_height_points,
        margin_dots: profile.margin_dots,
        label_width_um: profile.label_width_mm.map(mm_to_um),
        label_length_um: profile.label_length_mm.map(mm_to_um),
        media_shape: profile.media_shape.as_deref(),
        printable_area_sig: scheduling::printable_area_signature(profile),
        label_shape_json,
        wire_settings: canonical_wire_settings(settings),
    }
}

/// Computes the canonical SHA-256 fingerprint for any concrete plan (Fixed single-device, Pool
/// single-device / single-device fallback, or Pool multi-segment static split), binding per-page
/// encoder records (including effective `pixel_digest`) and all wire-affecting settings.
pub(crate) fn compute_concrete_plan_fingerprint(
    global_order: &[usize],
    segments: &[ConcreteSegmentRef<'_>],
) -> Result<String> {
    ensure!(!segments.is_empty(), "计划缺少分段");
    let mut seg_fps = Vec::with_capacity(segments.len());
    for seg in segments {
        let enc = seg.encoding;
        let count = enc.plan.order.len();
        ensure!(enc.plan.page_records.len() == count, "计划缺少逐张编码记录");
        let mut pages = Vec::with_capacity(count);
        for (i, rec) in enc.plan.page_records.iter().enumerate() {
            let local_src = enc.plan.order[i];
            let orig_src = *enc.source_indices.get(local_src).context("源页索引越界")?;
            let half_cut_active = effective_half_cut_active(
                rec.half_cut_after,
                &enc.plan.settings,
                &seg.printer.config.adapter,
            );
            pages.push(ConcretePageFingerprint {
                source_index: orig_src,
                pixel_digest: &rec.pixel_digest,
                pixel_format: rec.pixel_format,
                width_dots: rec.width_dots,
                height_dots: rec.height_dots,
                raw_has_ink: rec.raw_has_ink,
                effective_has_ink: rec.effective_has_ink,
                cut_after: rec.cut_after,
                half_cut_active,
                pre_print_cut_before: rec.pre_print_cut_before,
                leading_pad_dots: rec.leading_pad_dots,
                label_length_um: rec.label_length_um(),
                feed_length_um: rec.feed_length_um(),
            });
        }
        seg_fps.push(ConcreteSegmentFingerprint {
            page_start: seg.page_start,
            page_end: seg.page_end,
            device: device_identity(seg.printer, &enc.plan.profile, &enc.plan.settings),
            pages,
        });
    }
    let bytes = serde_json::to_vec(&("plan-fp-v2", "concrete", global_order, seg_fps))?;
    Ok(digest_hex(&bytes))
}

/// Computes the canonical SHA-256 fingerprint for a dynamic multi-copy pool batch.
/// Binds every eligible device's ordered source image digests, wire-affecting settings, and media
/// identity while omitting uncertain ("待定") cut/half-cut/pre-print-cut positions as `None`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_dynamic_plan_fingerprint_for_pool(
    printers: &[Printer],
    eval_plan: &PoolPlan,
    primary_pages: &[Vec<u8>],
    primary_settings: &PrintSettings,
    variants: &[ValidatedVariant],
    global_order: &[usize],
    summary: &DynamicPreviewSummary,
) -> Result<String> {
    let primary_digests: Vec<String> = primary_pages.iter().map(|p| digest_hex(p)).collect();
    let mut eligible: Vec<(&Printer, PrintProfile, PrintSettings, Vec<String>)> = Vec::new();
    for cand in eval_plan.candidates.iter().filter(|c| c.eligible) {
        let Some(printer) = printers.iter().find(|p| p.id == cand.printer_id) else {
            continue;
        };
        let vid = cand
            .variant_id
            .as_deref()
            .unwrap_or(scheduling::PRIMARY_VARIANT_ID);
        let (raw_settings, src_digests) = if vid == scheduling::PRIMARY_VARIANT_ID {
            (primary_settings, primary_digests.clone())
        } else if let Some(v) = variants.iter().find(|v| v.variant_id == vid) {
            (
                &v.settings,
                v.pages.iter().map(|p| digest_hex(p)).collect::<Vec<_>>(),
            )
        } else {
            (primary_settings, primary_digests.clone())
        };
        let cand_settings =
            scheduling::candidate_settings(printer, raw_settings, eval_plan.strategy);
        let (resolved, profile) = print_profiles::resolve(printer, cand_settings)?;
        eligible.push((printer, profile, resolved, src_digests));
    }
    eligible.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    let devices: Vec<DynamicDeviceEntry<'_>> = eligible
        .iter()
        .map(|(p, prof, res, digests)| DynamicDeviceEntry {
            device: device_identity(p, prof, res),
            source_page_digests: digests.clone(),
        })
        .collect();

    let mut pages = Vec::with_capacity(global_order.len());
    for (pos, &source_index) in global_order.iter().enumerate() {
        let cut_after = if summary
            .cut_after_uncertain
            .get(pos)
            .copied()
            .unwrap_or(false)
        {
            None
        } else {
            Some(summary.cut_after.get(pos).copied().unwrap_or(false))
        };
        let half_cut_active = if summary
            .half_cut_after_uncertain
            .get(pos)
            .copied()
            .unwrap_or(false)
        {
            None
        } else {
            Some(summary.half_cut_after.get(pos).copied().flatten() != Some(false))
        };
        let pre_print_cut_before = if summary
            .pre_print_cut_uncertain
            .get(pos)
            .copied()
            .unwrap_or(false)
        {
            None
        } else {
            Some(
                summary
                    .pre_print_cut_before
                    .get(pos)
                    .copied()
                    .unwrap_or(false),
            )
        };
        pages.push(DynamicPageFingerprint {
            source_index,
            cut_after,
            half_cut_active,
            pre_print_cut_before,
            leading_pad_dots: summary.leading_pad_dots.get(pos).copied().unwrap_or(0),
            page_length_um: mm_to_um(summary.page_lengths_mm.get(pos).copied().unwrap_or(0.0)),
        });
    }
    let bytes = serde_json::to_vec(&(
        "plan-fp-v2",
        "dynamic",
        global_order,
        devices,
        pages,
        mm_to_um(summary.total_length_mm),
        summary.length_estimated,
        summary.pre_print_cut_estimated,
    ))?;
    Ok(digest_hex(&bytes))
}

/// Checks an optional client-supplied `expected_plan_fingerprint` against the freshly calculated
/// `actual_plan_fingerprint`, returning `PlanChangedError` on mismatch.
pub(crate) fn verify_plan_fingerprint(expected: Option<&str>, actual: &str) -> Result<()> {
    if let Some(exp) = expected
        && exp != actual
    {
        return Err(PlanChangedError::err());
    }
    Ok(())
}

/// Verifies an optional `expected` fingerprint against a single concrete `DeviceEncodingPlan`.
pub(crate) fn verify_single_segment_fingerprint(
    expected: Option<&str>,
    global_order: &[usize],
    printer: &Printer,
    encoding: &DeviceEncodingPlan,
) -> Result<()> {
    let Some(exp) = expected else {
        return Ok(());
    };
    let actual = compute_concrete_plan_fingerprint(
        global_order,
        &[ConcreteSegmentRef {
            page_start: 1,
            page_end: encoding.plan.order.len(),
            printer,
            encoding,
        }],
    )?;
    verify_plan_fingerprint(Some(exp), &actual)
}

/// Verifies an optional `expected` fingerprint against multi-segment `PlannedRangeSegment`s.
pub(crate) fn verify_planned_segments_fingerprint(
    expected: Option<&str>,
    global_order: &[usize],
    printers: &[Printer],
    segments: &[crate::native_encoding_plan::PlannedRangeSegment],
) -> Result<()> {
    let Some(exp) = expected else {
        return Ok(());
    };
    let mut refs = Vec::with_capacity(segments.len());
    for planned in segments {
        let printer = printers
            .iter()
            .find(|p| p.id == planned.segment.printer_id)
            .ok_or_else(PlanChangedError::err)?;
        refs.push(ConcreteSegmentRef {
            page_start: planned.segment.page_start,
            page_end: planned.segment.page_end,
            printer,
            encoding: &planned.encoding,
        });
    }
    let actual = compute_concrete_plan_fingerprint(global_order, &refs)?;
    verify_plan_fingerprint(Some(exp), &actual)
}
