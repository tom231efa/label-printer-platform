//! Temporary actual-encoding per-sheet record bridge for dynamic pool planning and runtime
//! reassignment.
//!
//! Invokes each adapter's real protocol encoder to extract per-sheet cut/half-cut/pre-print-cut,
//! leading blank padding, physical feed length, and rendered raster pixel digest without
//! duplicating protocol rules. When the single-device package's canonical per-sheet record lands
//! in `dev`, this module will be replaced by that shared interface.
use super::{DeviceEncodingPlan, channel_payload_limit, physical_page_length_mm};
use crate::{
    model::{Printer, digest_hex},
    models,
    native_pool_precut::{AGENT_PAYLOAD_LIMIT_ERROR, precheck_err},
    print_profiles,
    print_settings::PrintSettings,
    protocol::{
        brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w, epson,
    },
};
use anyhow::{Context, Result, bail, ensure};
use image::ImageDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Cursor;

/// Per-sheet mechanical and pixel summary extracted from actual protocol encoding of one segment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PoolSheetRecord {
    pub pre_print_cut_before: bool,
    pub leading_pad_dots: u32,
    pub leading_pad_mm: f64,
    pub cut_after: bool,
    pub half_cut_after: Option<bool>,
    pub half_cut_active: bool,
    pub feed_length_mm: f64,
    pub pixel_digest: String,
}

/// Normalizes adapter-specific `half_cut_after` (`None` on Epson when requested) to a boolean.
pub(crate) fn effective_half_cut_active(
    raw: Option<bool>,
    settings: &PrintSettings,
    adapter: &str,
) -> bool {
    match raw {
        Some(v) => v,
        None => {
            adapter == models::ADAPTER_EPSON_LABELWORKS
                && (settings.half_cut || settings.half_cut_continuous)
        }
    }
}

fn finish_hex(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn dots_to_mm(dots: u32, feed_dpi: u32) -> f64 {
    if feed_dpi == 0 {
        0.0
    } else {
        f64::from(dots) * 25.4 / f64::from(feed_dpi)
    }
}

/// Extracts per-page raster-only digests from Epson native groups, ignoring job-level framing
/// commands (`C`, `Y`, `v`, `D`, `G`) so identical rendered pixels + leading pad hash identically
/// across segment splits.
fn epson_page_pixel_digests(groups: &[epson::EncodedGroup], expected: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(expected);
    for group in groups {
        let data = &group.data;
        let mut i = 0usize;
        let mut hasher = Sha256::new();
        let mut in_page = false;
        while i < data.len() {
            if i + 3 <= data.len() && data[i] == 0x1b && data[i + 1] == b'{' {
                let frame_len = usize::from(data[i + 2]);
                let end = (i + 3 + frame_len).min(data.len());
                if i + 3 < end {
                    let cmd = data[i + 3];
                    if cmd == b'L' {
                        in_page = true;
                        hasher = Sha256::new();
                        hasher.update(&data[i..end]);
                    } else if in_page && cmd == b'T' {
                        hasher.update(&data[i..end]);
                    }
                }
                i = end;
            } else if i + 8 <= data.len() && data[i] == 0x1b && data[i + 1] == b'.' {
                let h_dots = u16::from_le_bytes([data[i + 6], data[i + 7]]) as usize;
                let stride = h_dots.div_ceil(8);
                let end = (i + 8 + stride).min(data.len());
                if in_page {
                    hasher.update(&data[i..end]);
                }
                i = end;
            } else if data[i] == 0x0c {
                if in_page {
                    out.push(finish_hex(hasher));
                    hasher = Sha256::new();
                    in_page = false;
                }
                i += 1;
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Computes a pixel-only digest from one Brother raster page stream (`brother_raster`,
/// `brother_ql`, `brother_ql2`, `brother_tdrj`), skipping job-init headers (`0x00*200`, `ESC @`,
/// `ESC i ...`) and page terminators (`0x0C` / `0x1A`) so identical rendered pixels hash
/// identically whether first/interior/last in a job.
fn brother_page_raster_digest(page: &[u8], mirror: bool, compression_hint: u8) -> String {
    let mut hasher = Sha256::new();
    hasher.update([u8::from(mirror), compression_hint]);
    let mut i = 0usize;
    while i < page.len() {
        if i + 2 <= page.len() && page[i] == 0x1b && page[i + 1] == 0x40 {
            i += 2;
        } else if i + 4 <= page.len()
            && page[i] == 0x1b
            && page[i + 1] == 0x69
            && matches!(page[i + 2], 0x61 | 0x21 | 0x4d | 0x4b | 0x41)
        {
            i += 4;
        } else if i + 5 <= page.len() && page[i..i + 3] == [0x1b, 0x69, 0x64] {
            i += 5;
        } else if i + 13 <= page.len() && page[i..i + 3] == [0x1b, 0x69, 0x7a] {
            i += 13;
        } else if i + 8 <= page.len() && page[i..i + 3] == [0x1b, 0x69, 0x63] {
            i += 8;
        } else if i + 2 <= page.len() && page[i] == 0x4d && matches!(page[i + 1], 0x00 | 0x02) {
            hasher.update([0x4d, u8::from(page[i + 1] == 0x02)]);
            i += 2;
        } else if i + 3 <= page.len() && matches!(page[i], 0x47 | 0x62) {
            let len = u16::from_le_bytes([page[i + 1], page[i + 2]]) as usize;
            let end = (i + 3 + len).min(page.len());
            hasher.update(&page[i..end]);
            i = end;
        } else if i + 3 <= page.len() && matches!(page[i], 0x67 | 0x77) {
            let len = usize::from(page[i + 2]);
            let end = (i + 3 + len).min(page.len());
            hasher.update(&page[i..end]);
            i = end;
        } else if page[i] == 0x5a {
            hasher.update([0x5a]);
            i += 1;
        } else {
            i += 1;
        }
    }
    finish_hex(hasher)
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32)> {
    let decoder =
        image::codecs::png::PngDecoder::new(Cursor::new(bytes)).context("无法读取 PNG 图像尺寸")?;
    Ok(decoder.dimensions())
}

fn is_standard_collated_order(unique_pages: usize, copies: u16, order: &[usize]) -> bool {
    if order.len() != unique_pages.saturating_mul(usize::from(copies)) {
        return false;
    }
    order
        .iter()
        .enumerate()
        .all(|(i, &page_idx)| page_idx == i % unique_pages)
}

fn build_vc500w_input<'a>(
    bytes: &'a [u8],
    roll: &'static brother_vc500w::Vc500wRoll,
    crossweb_dpi: u32,
    lpi: u32,
) -> Result<brother_vc500w::Vc500wPageInput<'a>> {
    let (w, h) = png_dimensions(bytes)?;
    let (orientation, includes_overprint_bleed) =
        print_profiles::vc500w_infer_page_geometry_hint(w, h, roll, crossweb_dpi, lpi);
    Ok(brother_vc500w::Vc500wPageInput {
        image: brother_vc500w::Vc500wImageInput::Encoded(bytes),
        orientation,
        design_roll: None,
        includes_overprint_bleed,
    })
}

fn check_encoded_channel_budget(printer: &Printer, encoded_bytes: usize) -> Result<()> {
    if let Some(limit) = channel_payload_limit(printer)
        && encoded_bytes > limit
    {
        return Err(precheck_err(AGENT_PAYLOAD_LIMIT_ERROR));
    }
    Ok(())
}

/// Actually encodes a planned segment through its target protocol encoder and returns the
/// per-sheet `PoolSheetRecord`s directly from the encoded output.
pub(crate) fn encode_segment_sheets(
    printer: &Printer,
    variant_pages: &[Vec<u8>],
    variant_dims: &[(u32, u32)],
    enc: &DeviceEncodingPlan,
) -> Result<Vec<PoolSheetRecord>> {
    let settings = &enc.plan.settings;
    let profile = &enc.plan.profile;
    let count = enc.plan.order.len();
    let ordered_orig_indices: Vec<usize> = enc
        .plan
        .order
        .iter()
        .map(|&local| {
            enc.source_indices
                .get(local)
                .copied()
                .context("源页索引越界")
        })
        .collect::<Result<_>>()?;
    let ordered_bytes: Vec<&[u8]> = ordered_orig_indices
        .iter()
        .map(|&idx| variant_pages[idx].as_slice())
        .collect();
    let adapter = printer.config.adapter.as_str();

    match adapter {
        models::ADAPTER_EPSON_LABELWORKS => {
            let width = print_profiles::effective_width(printer)?;
            let options = print_profiles::epson_options(&printer.config.model, settings)?;
            let encoded =
                match serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()) {
                    Ok(status) if status.model == printer.config.model => {
                        epson::encode_pages_with_status(
                            &printer.config.model,
                            &ordered_bytes,
                            width,
                            1,
                            &options,
                            &status,
                        )?
                    }
                    _ => epson::encode_pages(
                        &printer.config.model,
                        &ordered_bytes,
                        width,
                        1,
                        &options,
                    )?,
                };
            check_encoded_channel_budget(printer, encoded.encoded_bytes)?;
            let digests = epson_page_pixel_digests(&encoded.groups, count);
            ensure!(
                encoded.cut_after.len() == count
                    && encoded.half_cut_after.len() == count
                    && encoded.leading_pad_dots.len() == count
                    && encoded.pre_print_cut_before.len() == count
                    && digests.len() == count,
                "Epson 编码逐张记录数量异常"
            );
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let (w, h) = variant_dims[ordered_orig_indices[i]];
                let pad_dots = encoded.leading_pad_dots[i];
                let half_raw = encoded.half_cut_after[i];
                out.push(PoolSheetRecord {
                    pre_print_cut_before: encoded.pre_print_cut_before[i],
                    leading_pad_dots: pad_dots,
                    leading_pad_mm: dots_to_mm(pad_dots, profile.feed_dpi),
                    cut_after: encoded.cut_after[i],
                    half_cut_after: half_raw,
                    half_cut_active: effective_half_cut_active(half_raw, settings, adapter),
                    feed_length_mm: physical_page_length_mm(profile, w, h, pad_dots),
                    pixel_digest: digests[i].clone(),
                });
            }
            Ok(out)
        }
        models::ADAPTER_BROTHER_RASTER => {
            let width = print_profiles::effective_width(printer)?;
            let options = print_profiles::brother_options(settings, printer)?;
            let encoded = brother::encode_job(&ordered_bytes, width, &options)?;
            check_encoded_channel_budget(printer, encoded.encoded_bytes)?;
            ensure!(
                encoded.pages.len() == count
                    && encoded.cut_after.len() == count
                    && encoded.half_cut_after.len() == count,
                "Brother 编码逐张记录数量异常"
            );
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let (w, h) = variant_dims[ordered_orig_indices[i]];
                let half = encoded.half_cut_after[i];
                out.push(PoolSheetRecord {
                    pre_print_cut_before: false,
                    leading_pad_dots: 0,
                    leading_pad_mm: 0.0,
                    cut_after: encoded.cut_after[i],
                    half_cut_after: Some(half),
                    half_cut_active: half,
                    feed_length_mm: physical_page_length_mm(profile, w, h, 0),
                    pixel_digest: brother_page_raster_digest(&encoded.pages[i], options.mirror, 1),
                });
            }
            Ok(out)
        }
        models::ADAPTER_BROTHER_QL => {
            let ql = models::find(adapter, &printer.config.model)
                .and_then(models::Model::brother_ql)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql_options(settings, printer)?;
            let encoded = brother_ql::encode_job(ql, &ordered_bytes, media, &options)?;
            check_encoded_channel_budget(printer, encoded.encoded_bytes)?;
            ensure!(
                encoded.pages.len() == count && encoded.cut_after.len() == count,
                "QL 编码逐张记录数量异常"
            );
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let (w, h) = variant_dims[ordered_orig_indices[i]];
                out.push(PoolSheetRecord {
                    pre_print_cut_before: false,
                    leading_pad_dots: 0,
                    leading_pad_mm: 0.0,
                    cut_after: encoded.cut_after[i],
                    half_cut_after: None,
                    half_cut_active: false,
                    feed_length_mm: physical_page_length_mm(profile, w, h, 0),
                    pixel_digest: brother_page_raster_digest(&encoded.pages[i], settings.mirror, 2),
                });
            }
            Ok(out)
        }
        models::ADAPTER_BROTHER_QL2 => {
            let ql2 = models::find(adapter, &printer.config.model)
                .and_then(models::Model::brother_ql2)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql2_options(settings, printer)?;
            let encoded = brother_ql2::encode_job(ql2, &ordered_bytes, &media, &options)?;
            check_encoded_channel_budget(printer, encoded.encoded_bytes)?;
            ensure!(
                encoded.pages.len() == count && encoded.cut_after.len() == count,
                "QL2 编码逐张记录数量异常"
            );
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let (w, h) = variant_dims[ordered_orig_indices[i]];
                out.push(PoolSheetRecord {
                    pre_print_cut_before: false,
                    leading_pad_dots: 0,
                    leading_pad_mm: 0.0,
                    cut_after: encoded.cut_after[i],
                    half_cut_after: Some(false),
                    half_cut_active: false,
                    feed_length_mm: physical_page_length_mm(profile, w, h, 0),
                    pixel_digest: brother_page_raster_digest(&encoded.pages[i], settings.mirror, 3),
                });
            }
            Ok(out)
        }
        models::ADAPTER_BROTHER_TDRJ => {
            let model = models::find(adapter, &printer.config.model)
                .and_then(models::Model::brother_tdrj)
                .context("不支持该机型")?;
            let (_resolved, options) = print_profiles::tdrj_options(settings, printer)?;
            let encoded = brother_tdrj::encode_job(model, &ordered_bytes, &options)?;
            check_encoded_channel_budget(printer, encoded.encoded_bytes)?;
            ensure!(
                encoded.pages.len() == count && encoded.cut_after.len() == count,
                "TD/RJ 编码逐张记录数量异常"
            );
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let (w, h) = variant_dims[ordered_orig_indices[i]];
                out.push(PoolSheetRecord {
                    pre_print_cut_before: false,
                    leading_pad_dots: 0,
                    leading_pad_mm: 0.0,
                    cut_after: encoded.cut_after[i],
                    half_cut_after: None,
                    half_cut_active: false,
                    feed_length_mm: physical_page_length_mm(profile, w, h, 0),
                    pixel_digest: brother_page_raster_digest(&encoded.pages[i], settings.mirror, 4),
                });
            }
            Ok(out)
        }
        models::ADAPTER_BROTHER_FBPL => {
            let mut options = print_profiles::fbpl_options(settings, printer)?;
            options.copies = enc.copies;
            options.collate = settings.collate;
            let mut source_order: Vec<usize> = (0..enc.source_indices.len()).collect();
            if settings.reverse_order {
                source_order.reverse();
            }
            let src_bytes: Vec<&[u8]> = source_order
                .iter()
                .map(|&local| variant_pages[enc.source_indices[local]].as_slice())
                .collect();
            let encoded = brother_fbpl::encode_job(&printer.config.model, &src_bytes, &options)?;
            check_encoded_channel_budget(printer, encoded.encoded_bytes)?;
            let has_partial = matches!(
                options.post_print,
                brother_fbpl::FbplPostPrint::PartialCutter { .. }
            );
            let label_len_mm = f64::from(options.label_size.length.to_mm_hundredths()) / 100.0;
            ensure!(
                encoded.cut_after.len() == count && encoded.partial_cut_after.len() == count,
                "FBPL 编码逐张记录数量异常"
            );
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let half_raw = has_partial.then_some(encoded.partial_cut_after[i]);
                let mut h = Sha256::new();
                h.update(b"fbpl-sheet:");
                h.update([
                    u8::from(settings.mirror),
                    u8::from(settings.rotate_180.unwrap_or(false)),
                ]);
                h.update(&variant_pages[ordered_orig_indices[i]]);
                out.push(PoolSheetRecord {
                    pre_print_cut_before: false,
                    leading_pad_dots: 0,
                    leading_pad_mm: 0.0,
                    cut_after: encoded.cut_after[i],
                    half_cut_after: half_raw,
                    half_cut_active: half_raw == Some(true),
                    feed_length_mm: label_len_mm,
                    pixel_digest: finish_hex(h),
                });
            }
            Ok(out)
        }
        models::ADAPTER_BROTHER_VC500W => {
            let mut options = print_profiles::vc500w_options(settings)?;
            let config = print_profiles::vc500w_live_config(printer).context("请先同步设备状态")?;
            let roll = config.loaded_roll().context("未装标签卷或不支持该卷规格")?;
            let resolved_mode = config.resolve_mode(options.mode)?;
            let page_inputs: Vec<_> = if is_standard_collated_order(
                enc.source_indices.len(),
                enc.copies,
                &enc.plan.order,
            ) {
                options.copies = u8::try_from(enc.copies).context("份数超出范围")?;
                enc.source_indices
                    .iter()
                    .map(|&idx| {
                        build_vc500w_input(
                            &variant_pages[idx],
                            roll,
                            config.crossweb_dpi,
                            resolved_mode.lpi,
                        )
                    })
                    .collect::<Result<_>>()?
            } else {
                options.copies = 1;
                ordered_bytes
                    .iter()
                    .map(|&bytes| {
                        build_vc500w_input(bytes, roll, config.crossweb_dpi, resolved_mode.lpi)
                    })
                    .collect::<Result<_>>()?
            };
            let encoded = brother_vc500w::encode_job(&config, &page_inputs, &options)?;
            let xml_bytes: usize = encoded
                .plan
                .dispatches
                .iter()
                .map(|d| d.xml_command.len())
                .sum();
            let agent_bytes = encoded
                .plan
                .unique_rgb_bytes
                .checked_add(xml_bytes)
                .context("打印数据超出上限")?;
            check_encoded_channel_budget(printer, agent_bytes)?;
            let page_digests: Vec<String> = encoded
                .pages
                .iter()
                .map(|p| {
                    let mut h = Sha256::new();
                    h.update(p.geometry.dst_width.to_le_bytes());
                    h.update(p.geometry.dst_height.to_le_bytes());
                    h.update(&p.raw_rgb);
                    finish_hex(h)
                })
                .collect();
            let mut out = Vec::with_capacity(encoded.plan.dispatches.len());
            for dispatch in &encoded.plan.dispatches {
                let page = &encoded.pages[dispatch.source_page_index];
                let feed_length_mm = f64::from(page.geometry.dst_height) * 25.4
                    / f64::from(encoded.plan.resolved_mode.lpi);
                let cut_after = dispatch.cut_mode == brother_vc500w::Vc500wCutMode::Full;
                let half_cut = dispatch.cut_mode == brother_vc500w::Vc500wCutMode::Half;
                out.push(PoolSheetRecord {
                    pre_print_cut_before: false,
                    leading_pad_dots: 0,
                    leading_pad_mm: 0.0,
                    cut_after,
                    half_cut_after: Some(half_cut),
                    half_cut_active: half_cut,
                    feed_length_mm,
                    pixel_digest: page_digests[dispatch.source_page_index].clone(),
                });
            }
            Ok(out)
        }
        _ => bail!("该设备不支持此打印方式"),
    }
}

/// Lightweight fallback converting a per-segment `DeviceEncodingPlan` (produced by the adapter's
/// own per-segment planner for that exact `(start, end, is_final)`) into `PoolSheetRecord`s for
/// very large preview DP graphs (> 256 unique-page decodes) without re-decoding PNGs per edge.
pub(crate) fn sheets_from_device_plan(
    printer: &Printer,
    variant_pages: &[Vec<u8>],
    enc: &DeviceEncodingPlan,
) -> Vec<PoolSheetRecord> {
    let adapter = printer.config.adapter.as_str();
    let settings = &enc.plan.settings;
    let count = enc.plan.order.len();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let local_src = enc.plan.order[i];
        let orig_src = enc.source_indices.get(local_src).copied().unwrap_or(0);
        let pad_dots = enc.plan.leading_pad_dots.get(i).copied().unwrap_or(0);
        let pad_mm = enc.leading_pad_mm.get(i).copied().unwrap_or(0.0);
        let half_raw = enc.plan.half_cut_after.get(i).copied().flatten();
        let pixel_digest = digest_hex(&variant_pages[orig_src]);
        out.push(PoolSheetRecord {
            pre_print_cut_before: enc
                .plan
                .pre_print_cut_before
                .get(i)
                .copied()
                .unwrap_or(false),
            leading_pad_dots: pad_dots,
            leading_pad_mm: pad_mm,
            cut_after: enc.plan.cut_after.get(i).copied().unwrap_or(false),
            half_cut_after: half_raw,
            half_cut_active: effective_half_cut_active(half_raw, settings, adapter),
            feed_length_mm: enc.page_lengths_mm.get(i).copied().unwrap_or(0.0),
            pixel_digest,
        });
    }
    out
}
