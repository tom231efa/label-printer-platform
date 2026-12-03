//! Exact compressed byte-size measurement and budget fallback for `native_dispatch`.
//!
//! When a compressed native adapter (`brother_raster` TIFF PackBits sub-families, `brother_ql`
//! TIFF, `brother_ql2` Mode 9 / TIFF, or `brother_tdrj` PackBits) produces a worst-case upper
//! bound exceeding either the 64 MB codec limit or an `agent://` 10 MB channel budget, this
//! module falls back to the protocol's real encoder — encoding each unique source page once —
//! and enforces the same 64 MB and channel limits against actual encoded bytes.
use super::{
    PlannedOutput, brother_raster_initializes, brother_raster_uses_compression,
    plan_adapter_with_leading,
};
use crate::{
    model::Printer,
    models, print_profiles,
    print_settings::PrintSettings,
    protocol::{brother, brother_ql, brother_ql2, brother_tdrj},
};
use anyhow::{Context, Result, bail, ensure};

const MAX_ENCODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_JOB_PAGES: usize = 1000;

/// Exact compressed per-source-page byte lengths measured once via the protocol's real encoder.
#[derive(Debug, Clone)]
pub(crate) struct CompressedSizeTable {
    pub framing_bytes: usize,
    pub page_bytes: Vec<usize>,
    /// True only for `brother_raster`, where `cut_first_group_n < order.len()` emits two
    /// initialization blocks (`framing_bytes * 2`) instead of one.
    pub brother_split_doubles_framing: bool,
}

impl CompressedSizeTable {
    pub(crate) fn subset(&self, indices: &[usize]) -> Result<Self> {
        let mut page_bytes = Vec::with_capacity(indices.len());
        for &idx in indices {
            page_bytes.push(*self.page_bytes.get(idx).context("张号无效")?);
        }
        Ok(Self {
            framing_bytes: self.framing_bytes,
            page_bytes,
            brother_split_doubles_framing: self.brother_split_doubles_framing,
        })
    }

    pub(crate) fn total_bytes(&self, order: &[usize], settings: &PrintSettings) -> Result<usize> {
        let frames = if self.brother_split_doubles_framing
            && settings
                .cut_first_group_n
                .is_some_and(|first| usize::from(first) < order.len())
        {
            2usize
        } else {
            1usize
        };
        let mut total = self
            .framing_bytes
            .checked_mul(frames)
            .context("打印数据超出上限")?;
        for &idx in order {
            let page_len = *self.page_bytes.get(idx).context("张号无效")?;
            total = total.checked_add(page_len).context("打印数据超出上限")?;
        }
        Ok(total)
    }
}

pub(crate) fn is_compressed_adapter(printer: &Printer, settings: &PrintSettings) -> bool {
    match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => print_profiles::brother_options(settings, printer)
            .is_ok_and(|opts| brother_raster_uses_compression(&opts)),
        models::ADAPTER_BROTHER_QL => print_profiles::ql_options(settings, printer)
            .is_ok_and(|(_, opts)| opts.compression != brother_ql::QlCompression::None),
        models::ADAPTER_BROTHER_QL2 => true,
        models::ADAPTER_BROTHER_TDRJ => print_profiles::tdrj_options(settings, printer)
            .is_ok_and(|(_, opts)| opts.compression != brother_tdrj::CompressionMode::Uncompressed),
        _ => false,
    }
}

/// Encodes each unique source page once with the protocol's real encoder to derive exact job
/// framing bytes and per-page compressed byte lengths.
pub(crate) fn measure_compressed_size_table(
    printer: &Printer,
    source_pages: &[Vec<u8>],
    settings: &PrintSettings,
) -> Result<Option<CompressedSizeTable>> {
    if source_pages.is_empty() || !is_compressed_adapter(printer, settings) {
        return Ok(None);
    }
    let measure =
        |encode_slice: &dyn Fn(&[&[u8]]) -> Result<usize>| -> Result<(usize, Vec<usize>)> {
            let p0 = source_pages[0].as_slice();
            let e1 = encode_slice(&[p0])?;
            let e2 = encode_slice(&[p0, p0])?;
            let page0 = e2.saturating_sub(e1);
            let raw_framing = e1.saturating_sub(page0);
            let mut page_bytes = Vec::with_capacity(source_pages.len());
            page_bytes.push(page0);
            for page in &source_pages[1..] {
                let ei = encode_slice(&[page.as_slice()])?;
                page_bytes.push(ei.saturating_sub(raw_framing));
            }
            Ok((raw_framing, page_bytes))
        };

    match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            let width = print_profiles::effective_width(printer)?;
            let mut options = print_profiles::brother_options(settings, printer)?;
            options.copies = 1;
            options.cut_first_group = None;
            let (raw_framing, page_bytes) =
                measure(&|pages| Ok(brother::encode_job(pages, width, &options)?.encoded_bytes))?;
            let framing_bytes = if brother_raster_initializes(printer) {
                raw_framing
            } else {
                0
            };
            Ok(Some(CompressedSizeTable {
                framing_bytes,
                page_bytes,
                brother_split_doubles_framing: true,
            }))
        }
        models::ADAPTER_BROTHER_QL => {
            let ql = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql)
                .context("不支持该机型")?;
            let (media, mut options) = print_profiles::ql_options(settings, printer)?;
            options.copies = 1;
            let (framing_bytes, page_bytes) = measure(&|pages| {
                Ok(brother_ql::encode_job(ql, pages, media, &options)?.encoded_bytes)
            })?;
            Ok(Some(CompressedSizeTable {
                framing_bytes,
                page_bytes,
                brother_split_doubles_framing: false,
            }))
        }
        models::ADAPTER_BROTHER_QL2 => {
            let ql2 = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql2)
                .context("不支持该机型")?;
            let (media, mut options) = print_profiles::ql2_options(settings, printer)?;
            options.copies = 1;
            let (framing_bytes, page_bytes) = measure(&|pages| {
                Ok(brother_ql2::encode_job(ql2, pages, &media, &options)?.encoded_bytes)
            })?;
            Ok(Some(CompressedSizeTable {
                framing_bytes,
                page_bytes,
                brother_split_doubles_framing: false,
            }))
        }
        models::ADAPTER_BROTHER_TDRJ => {
            let model = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_tdrj)
                .context("不支持该机型")?;
            let (_resolved, mut options) = print_profiles::tdrj_options(settings, printer)?;
            options.copies = 1;
            let (framing_bytes, page_bytes) = measure(&|pages| {
                Ok(brother_tdrj::encode_job(model, pages, &options)?.encoded_bytes)
            })?;
            Ok(Some(CompressedSizeTable {
                framing_bytes,
                page_bytes,
                brother_split_doubles_framing: false,
            }))
        }
        _ => Ok(None),
    }
}

fn validate_unique_source_bytes(
    page_meta: &[(u32, u32, usize)],
    order: &[usize],
    max_source_bytes: usize,
) -> Result<()> {
    let mut seen = vec![false; page_meta.len()];
    let mut total = 0usize;
    let max_mib = max_source_bytes / (1024 * 1024);
    for &idx in order {
        let &(_, _, raw_len) = page_meta.get(idx).context("张号无效")?;
        if !seen[idx] {
            seen[idx] = true;
            ensure!(
                raw_len > 0 && raw_len <= max_source_bytes,
                "PNG 文件须在 {max_mib} MB 以内"
            );
            total = total.checked_add(raw_len).context("图像总大小超出上限")?;
            ensure!(total <= max_source_bytes, "图像总大小超过 {max_mib} MB");
        }
    }
    Ok(())
}

fn plan_compressed_cuts_and_budget(
    printer: &Printer,
    page_meta: &[(u32, u32, usize)],
    order: &[usize],
    settings: &PrintSettings,
    table: &CompressedSizeTable,
) -> Result<PlannedOutput> {
    let count = order.len();
    ensure!(
        (1..=MAX_JOB_PAGES).contains(&count),
        "单次打印须在 1 到 1000 张内"
    );
    let actual_bytes = table.total_bytes(order, settings)?;
    ensure!(actual_bytes <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
    match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            validate_unique_source_bytes(
                page_meta,
                order,
                crate::native_payload::MAX_SOURCE_BYTES,
            )?;
            let mut options = print_profiles::brother_options(settings, printer)?;
            options.copies = 1;
            options.validate()?;
            let (cut_after, half_cut) = options.cut_plan(count);
            Ok(PlannedOutput {
                cut_after,
                half_cut_after: half_cut.into_iter().map(Some).collect(),
                leading_pad_dots: vec![0; count],
                pre_print_cut_before: vec![false; count],
                encoded_bytes: actual_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: vec![],
            })
        }
        models::ADAPTER_BROTHER_QL => {
            let ql = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql)
                .context("不支持该机型")?;
            let (media, mut options) = print_profiles::ql_options(settings, printer)?;
            options.copies = 1;
            options.validate(ql, media)?;
            let max_src = if options.two_color {
                40 * 1024 * 1024
            } else {
                20 * 1024 * 1024
            };
            validate_unique_source_bytes(page_meta, order, max_src)?;
            Ok(PlannedOutput {
                cut_after: options.cut_plan(count),
                half_cut_after: vec![Some(false); count],
                leading_pad_dots: vec![0; count],
                pre_print_cut_before: vec![false; count],
                encoded_bytes: actual_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: vec![],
            })
        }
        models::ADAPTER_BROTHER_QL2 => {
            let ql2 = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql2)
                .context("不支持该机型")?;
            let (media, mut options) = print_profiles::ql2_options(settings, printer)?;
            options.copies = 1;
            options.validate(ql2, &media)?;
            let max_src = if options.two_color {
                40 * 1024 * 1024
            } else {
                20 * 1024 * 1024
            };
            validate_unique_source_bytes(page_meta, order, max_src)?;
            Ok(PlannedOutput {
                cut_after: options.cut_plan(count),
                half_cut_after: vec![Some(false); count],
                leading_pad_dots: vec![0; count],
                pre_print_cut_before: vec![false; count],
                encoded_bytes: actual_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: vec![],
            })
        }
        models::ADAPTER_BROTHER_TDRJ => {
            let model = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_tdrj)
                .context("不支持该机型")?;
            let (resolved, mut options) = print_profiles::tdrj_options(settings, printer)?;
            options.copies = 1;
            validate_unique_source_bytes(page_meta, order, brother_tdrj::MAX_SOURCE_BYTES)?;
            let (page_lengths_mm, page_feed_lengths_mm) =
                if resolved.sensor_mode == brother_tdrj::MediaSensorMode::DieCut {
                    let label = resolved
                        .label_length_mm_exact
                        .unwrap_or_else(|| f64::from(resolved.length_mm));
                    let feed = resolved
                        .label_pitch_dots
                        .map(|p| f64::from(p) * 25.4 / f64::from(model.resolution_dpi))
                        .unwrap_or(label);
                    (Some(vec![label; count]), Some(vec![feed; count]))
                } else {
                    (None, None)
                };
            Ok(PlannedOutput {
                cut_after: brother_tdrj::cut_plan(
                    count,
                    options.auto_cut,
                    options.cut_every,
                    options.cut_at_end,
                ),
                half_cut_after: vec![Some(false); count],
                leading_pad_dots: vec![0; count],
                pre_print_cut_before: vec![false; count],
                encoded_bytes: actual_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm,
                page_feed_lengths_mm,
                warnings: vec![],
            })
        }
        _ => bail!("该设备不支持此打印方式"),
    }
}

/// Plans an adapter job and falls back to exact compressed encoding size whenever a compressed
/// codec's worst-case upper bound exceeds either the 64 MB codec limit or `channel_limit`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_adapter_exact_budget<F>(
    printer: &Printer,
    page_meta: &[(u32, u32, usize)],
    order: &[usize],
    copies: u16,
    settings: &PrintSettings,
    leading_blanks: Option<&[u32]>,
    channel_limit: Option<usize>,
    resolve_table: F,
) -> Result<PlannedOutput>
where
    F: FnOnce() -> Result<Option<CompressedSizeTable>>,
{
    match plan_adapter_with_leading(printer, page_meta, order, copies, settings, leading_blanks) {
        Ok(mut out) => {
            if !out.exact_encoded_bytes
                && channel_limit.is_some_and(|limit| out.encoded_bytes > limit)
                && let Some(table) = resolve_table()?
            {
                let actual = table.total_bytes(order, settings)?;
                ensure!(actual <= MAX_ENCODED_BYTES, "打印数据超过 64 MB");
                out.encoded_bytes = actual;
                out.exact_encoded_bytes = true;
            }
            Ok(out)
        }
        Err(err) => {
            let msg = err.to_string();
            let is_size_overflow =
                msg.contains("打印数据超过 64 MB") || msg.contains("打印数据超出上限");
            if is_size_overflow
                && is_compressed_adapter(printer, settings)
                && let Some(table) = resolve_table()?
            {
                return plan_compressed_cuts_and_budget(
                    printer, page_meta, order, settings, &table,
                );
            }
            Err(err)
        }
    }
}
