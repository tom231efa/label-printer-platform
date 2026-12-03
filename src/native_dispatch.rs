//! Centralized native protocol dispatch for planning, printing, and legacy single-file checks.
//!
//! Adding a new native printer protocol module (such as Brother TD/RJ) wires its planner and
//! transport entrypoints here alongside its model catalog and `print_profiles` adapter.
use crate::{
    model::Printer,
    models, print_profiles,
    print_settings::PrintSettings,
    protocol::{
        brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w, epson,
    },
};
use anyhow::{Context, Result, bail, ensure};
use image::ImageDecoder;
use std::io::Cursor;

#[path = "native_dispatch_budget.rs"]
mod budget;

pub(crate) use budget::{
    CompressedSizeTable, measure_compressed_size_table, plan_adapter_exact_budget,
};

pub struct PlannedOutput {
    pub cut_after: Vec<bool>,
    pub half_cut_after: Vec<Option<bool>>,
    pub leading_pad_dots: Vec<u32>,
    pub pre_print_cut_before: Vec<bool>,
    pub encoded_bytes: usize,
    pub exact_encoded_bytes: bool,
    pub page_lengths_mm: Option<Vec<f64>>,
    pub page_feed_lengths_mm: Option<Vec<f64>>,
    pub warnings: Vec<String>,
}

pub(super) fn brother_raster_uses_compression(options: &brother::options::PrintOptions) -> bool {
    use crate::models::BrotherFamily;
    match options.series.family {
        BrotherFamily::PtG9800
        | BrotherFamily::PtGE550
        | BrotherFamily::PtGD410
        | BrotherFamily::PtGD450 => true,
        BrotherFamily::PtBtCube => options.series == &models::brother::P300BT,
        _ => false,
    }
}

pub(crate) fn brother_raster_initializes(printer: &Printer) -> bool {
    crate::native_pool_precut::is_agent_channel(printer)
        || printer.capabilities["can_switch_mode_for_print"] != true
}

pub(crate) fn is_standard_collated_order(
    unique_pages: usize,
    copies: u16,
    order: &[usize],
) -> bool {
    if order.len() != unique_pages.saturating_mul(usize::from(copies)) {
        return false;
    }
    order
        .iter()
        .enumerate()
        .all(|(i, &page_idx)| page_idx == i % unique_pages)
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32)> {
    let decoder =
        image::codecs::png::PngDecoder::new(Cursor::new(bytes)).context("无法读取 PNG 图像尺寸")?;
    Ok(decoder.dimensions())
}

pub(crate) fn vc500w_page_input<'a>(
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

/// Plans cut boundaries, encoded size, and warnings for any native printer adapter.
pub fn plan_adapter(
    printer: &Printer,
    page_meta: &[(u32, u32, usize)],
    order: &[usize],
    copies: u16,
    settings: &PrintSettings,
) -> Result<PlannedOutput> {
    plan_adapter_with_leading(printer, page_meta, order, copies, settings, None)
}

/// Like [`plan_adapter`], with optional per-source-page leading blank column counts (used by
/// Epson `pre_print_cut == Some(false)` to compute exact dot-level leading padding).
pub fn plan_adapter_with_leading(
    printer: &Printer,
    page_meta: &[(u32, u32, usize)],
    order: &[usize],
    copies: u16,
    settings: &PrintSettings,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedOutput> {
    match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            let options = print_profiles::brother_options(settings, printer)?;
            let planned = brother::plan_job_inner(
                page_meta,
                order,
                print_profiles::effective_width(printer)?,
                &options,
                brother_raster_initializes(printer),
            )?;
            Ok(PlannedOutput {
                cut_after: planned.cut_after,
                half_cut_after: planned.half_cut_after.into_iter().map(Some).collect(),
                leading_pad_dots: vec![0; order.len()],
                pre_print_cut_before: vec![false; order.len()],
                encoded_bytes: planned.encoded_bytes,
                exact_encoded_bytes: !brother_raster_uses_compression(&options),
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: vec![],
            })
        }
        models::ADAPTER_EPSON_LABELWORKS => {
            let width = print_profiles::effective_width(printer)?;
            let options = print_profiles::epson_options(&printer.config.model, settings)?;
            let planned =
                match serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()) {
                    Ok(status) if status.model == printer.config.model => {
                        epson::plan_pages_with_status_and_leading(
                            &printer.config.model,
                            page_meta,
                            order,
                            width,
                            1,
                            &options,
                            &status,
                            leading_blanks,
                        )?
                    }
                    _ => epson::plan_pages_with_leading(
                        &printer.config.model,
                        page_meta,
                        order,
                        width,
                        1,
                        &options,
                        leading_blanks,
                    )?,
                };
            Ok(PlannedOutput {
                cut_after: planned.cut_after,
                half_cut_after: planned.half_cut_after,
                leading_pad_dots: planned.leading_pad_dots,
                pre_print_cut_before: planned.pre_print_cut_before,
                encoded_bytes: planned.encoded_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: planned.warnings,
            })
        }
        models::ADAPTER_BROTHER_QL => {
            let ql = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql_options(settings, printer)?;
            let planned = brother_ql::plan_job(ql, page_meta, order, media, &options)?;
            Ok(PlannedOutput {
                cut_after: planned.cut_after,
                half_cut_after: vec![Some(false); order.len()],
                leading_pad_dots: vec![0; order.len()],
                pre_print_cut_before: vec![false; order.len()],
                encoded_bytes: planned.encoded_bytes,
                exact_encoded_bytes: planned.exact_size,
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: vec![],
            })
        }
        models::ADAPTER_BROTHER_QL2 => {
            let ql2 = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql2)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql2_options(settings, printer)?;
            let planned = brother_ql2::plan_job(ql2, page_meta, order, &media, &options)?;
            Ok(PlannedOutput {
                cut_after: planned.cut_after,
                half_cut_after: vec![Some(false); order.len()],
                leading_pad_dots: vec![0; order.len()],
                pre_print_cut_before: vec![false; order.len()],
                encoded_bytes: planned.encoded_bytes,
                exact_encoded_bytes: false,
                page_lengths_mm: None,
                page_feed_lengths_mm: None,
                warnings: vec![],
            })
        }
        models::ADAPTER_BROTHER_FBPL => {
            let mut options = print_profiles::fbpl_options(settings, printer)?;
            options.copies = copies;
            options.collate = settings.collate;
            let mut source_order: Vec<usize> = (0..page_meta.len()).collect();
            if settings.reverse_order {
                source_order.reverse();
            }
            let planned =
                brother_fbpl::plan_job(&printer.config.model, page_meta, &source_order, &options)?;
            let half_cut_after = if matches!(
                options.post_print,
                brother_fbpl::FbplPostPrint::PartialCutter { .. }
            ) {
                planned.partial_cut_after.into_iter().map(Some).collect()
            } else {
                vec![Some(false); order.len()]
            };
            let label_length_mm = f64::from(options.label_size.length.to_mm_hundredths()) / 100.0;
            let feed_length_mm = match options.media_mode {
                brother_fbpl::FbplMediaMode::Gap { gap, .. } => {
                    label_length_mm + f64::from(gap.to_mm_hundredths()) / 100.0
                }
                _ => label_length_mm,
            };
            Ok(PlannedOutput {
                cut_after: planned.cut_after,
                half_cut_after,
                leading_pad_dots: vec![0; order.len()],
                pre_print_cut_before: vec![false; order.len()],
                encoded_bytes: planned.encoded_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm: Some(vec![label_length_mm; order.len()]),
                page_feed_lengths_mm: Some(vec![feed_length_mm; order.len()]),
                warnings: planned.warnings,
            })
        }
        models::ADAPTER_BROTHER_TDRJ => {
            let model = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_tdrj)
                .context("不支持该机型")?;
            let (resolved, options) = print_profiles::tdrj_options(settings, printer)?;
            let planned = brother_tdrj::plan_job(model, page_meta, order, &options)?;
            let (page_lengths_mm, page_feed_lengths_mm) =
                if resolved.sensor_mode == brother_tdrj::MediaSensorMode::DieCut {
                    let label = resolved
                        .label_length_mm_exact
                        .unwrap_or_else(|| f64::from(resolved.length_mm));
                    let feed = resolved
                        .label_pitch_dots
                        .map(|p| f64::from(p) * 25.4 / f64::from(model.resolution_dpi))
                        .unwrap_or(label);
                    (
                        Some(vec![label; order.len()]),
                        Some(vec![feed; order.len()]),
                    )
                } else {
                    (None, None)
                };
            Ok(PlannedOutput {
                cut_after: planned.cut_after,
                half_cut_after: vec![Some(false); order.len()],
                leading_pad_dots: vec![0; order.len()],
                pre_print_cut_before: vec![false; order.len()],
                encoded_bytes: planned.max_encoded_bytes,
                exact_encoded_bytes: options.compression
                    == brother_tdrj::CompressionMode::Uncompressed,
                page_lengths_mm,
                page_feed_lengths_mm,
                warnings: vec![],
            })
        }
        models::ADAPTER_BROTHER_VC500W => {
            let mut options = print_profiles::vc500w_options(settings)?;
            let config = print_profiles::vc500w_live_config(printer).context("请先同步设备状态")?;
            let roll = config.loaded_roll().context("未装标签卷或不支持该卷规格")?;
            let resolved_mode = config.resolve_mode(options.mode)?;
            let build_spec = |(w, h, _): (u32, u32, usize)| {
                let (orientation, includes_overprint_bleed) =
                    print_profiles::vc500w_infer_page_geometry_hint(
                        w,
                        h,
                        roll,
                        config.crossweb_dpi,
                        resolved_mode.lpi,
                    );
                brother_vc500w::Vc500wPageSpec {
                    width: w,
                    height: h,
                    orientation,
                    design_roll: None,
                    includes_overprint_bleed,
                }
            };
            let specs: Vec<_> = if is_standard_collated_order(page_meta.len(), copies, order) {
                options.copies = u8::try_from(copies).context("份数超出范围")?;
                page_meta.iter().copied().map(build_spec).collect()
            } else {
                options.copies = 1;
                order
                    .iter()
                    .map(|&idx| build_spec(page_meta[idx]))
                    .collect()
            };
            let planned = brother_vc500w::plan_job(&config, &specs, &options)?;
            let cut_after = planned
                .dispatches
                .iter()
                .map(|d| d.cut_mode == brother_vc500w::Vc500wCutMode::Full)
                .collect();
            let half_cut_after = planned
                .dispatches
                .iter()
                .map(|d| Some(d.cut_mode == brother_vc500w::Vc500wCutMode::Half))
                .collect();
            let xml_bytes: usize = planned.dispatches.iter().map(|d| d.xml_command.len()).sum();
            let rgb_bytes = if crate::native_pool_precut::is_agent_channel(printer) {
                planned.unique_rgb_bytes
            } else {
                usize::try_from(planned.total_wire_rgb_bytes).context("打印数据超出上限")?
            };
            let encoded_bytes = rgb_bytes
                .checked_add(xml_bytes)
                .context("打印数据超出上限")?;
            let page_lengths_mm: Vec<f64> = planned
                .dispatches
                .iter()
                .map(|d| {
                    let g = planned.pages[d.source_page_index].geometry;
                    f64::from(g.dst_height) * 25.4 / f64::from(planned.resolved_mode.lpi)
                })
                .collect();
            Ok(PlannedOutput {
                cut_after,
                half_cut_after,
                leading_pad_dots: vec![0; order.len()],
                pre_print_cut_before: vec![false; order.len()],
                encoded_bytes,
                exact_encoded_bytes: true,
                page_lengths_mm: Some(page_lengths_mm.clone()),
                page_feed_lengths_mm: Some(page_lengths_mm),
                warnings: vec![],
            })
        }
        _ => bail!("该设备不支持此打印方式"),
    }
}

/// Transmits a queued native job over the printer's protocol link with pre-start media checks.
pub async fn print_adapter(
    printer: &Printer,
    source: &[&[u8]],
    order: &[usize],
    copies: u16,
    settings: &PrintSettings,
    from_template: bool,
) -> Result<()> {
    match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            let pages: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();
            let width = print_profiles::width(printer)?;
            let options = print_profiles::brother_options(settings, printer)?;
            if from_template {
                if let Ok(expected) =
                    serde_json::from_value::<brother::BrotherStatus>(printer.capabilities.clone())
                {
                    brother::print_job_from_template_with_expected_media(
                        &printer.config.endpoint,
                        &pages,
                        width,
                        &options,
                        &expected,
                    )
                    .await?;
                } else {
                    brother::print_job_from_template(
                        &printer.config.endpoint,
                        &pages,
                        width,
                        &options,
                    )
                    .await?;
                }
            } else {
                let expected =
                    serde_json::from_value::<brother::BrotherStatus>(printer.capabilities.clone())?;
                brother::print_job_with_expected_media(
                    &printer.config.endpoint,
                    &pages,
                    width,
                    &options,
                    &expected,
                )
                .await?;
            }
        }
        models::ADAPTER_EPSON_LABELWORKS => {
            let pages: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();
            let width = print_profiles::width(printer)?;
            let expected =
                serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone())?;
            epson::print_pages_with_expected_media(
                &printer.config.endpoint,
                &printer.config.model,
                &pages,
                width,
                1,
                &print_profiles::epson_options(&printer.config.model, settings)?,
                &expected,
            )
            .await?;
        }
        models::ADAPTER_BROTHER_QL => {
            let ql = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();
            let expected: brother_ql::QlStatus =
                serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
            brother_ql::print_job_with_expected_media(
                &printer.config.endpoint,
                ql,
                &pages,
                media,
                &options,
                &expected,
            )
            .await?;
        }
        models::ADAPTER_BROTHER_QL2 => {
            let ql2 = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql2)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql2_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();
            let expected: brother_ql2::Ql2Status =
                serde_json::from_value(printer.capabilities.clone()).context("请先同步设备状态")?;
            brother_ql2::print_job_auto_with_expected_media(
                &printer.config.endpoint,
                ql2,
                &pages,
                &media,
                &options,
                &expected,
            )
            .await?;
        }
        models::ADAPTER_BROTHER_FBPL => {
            let mut options = print_profiles::fbpl_options(settings, printer)?;
            options.copies = copies;
            options.collate = settings.collate;
            let mut source_order: Vec<usize> = (0..source.len()).collect();
            if settings.reverse_order {
                source_order.reverse();
            }
            let ordered_pages: Vec<&[u8]> = source_order.iter().map(|&i| source[i]).collect();
            brother_fbpl::print_job(
                &printer.config.endpoint,
                &printer.config.model,
                &ordered_pages,
                &options,
            )
            .await?;
        }
        models::ADAPTER_BROTHER_TDRJ => {
            let model = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_tdrj)
                .context("不支持该机型")?;
            let (_resolved, options) = print_profiles::tdrj_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();
            brother_tdrj::print_job(&printer.config.endpoint, model, &pages, &options).await?;
        }
        models::ADAPTER_BROTHER_VC500W => {
            let mut options = print_profiles::vc500w_options(settings)?;
            let config = print_profiles::vc500w_live_config(printer).context("请先同步设备状态")?;
            let roll = config.loaded_roll().context("未装标签卷或不支持该卷规格")?;
            let expected_cassette = config
                .media_feature
                .cassette_type
                .as_deref()
                .context("未装标签卷")?;
            let resolved_mode = config.resolve_mode(options.mode)?;
            let page_inputs: Vec<_> = if is_standard_collated_order(source.len(), copies, order) {
                options.copies = u8::try_from(copies).context("份数超出范围")?;
                source
                    .iter()
                    .copied()
                    .map(|b| vc500w_page_input(b, roll, config.crossweb_dpi, resolved_mode.lpi))
                    .collect::<Result<_>>()?
            } else {
                options.copies = 1;
                order
                    .iter()
                    .map(|&idx| {
                        vc500w_page_input(source[idx], roll, config.crossweb_dpi, resolved_mode.lpi)
                    })
                    .collect::<Result<_>>()?
            };
            brother_vc500w::print_job_with_expected_cassette(
                &printer.config.endpoint,
                &page_inputs,
                &options,
                expected_cassette,
                None,
            )
            .await?;
        }
        _ => bail!("该设备不支持此打印方式"),
    }
    Ok(())
}

/// Validates legacy single-file `POST /api/jobs` uploads for native adapters.
pub fn validate_legacy_native(
    printer: &Printer,
    document_format: &str,
    copies: i32,
    bytes: &[u8],
) -> Result<()> {
    match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            ensure!(
                document_format == "image/png" && copies == 1,
                "仅支持单份 PNG 图像"
            );
            let options = brother::options::PrintOptions::for_model(&printer.config.model)?;
            let encoded = brother::encode_job(
                &[bytes],
                printer.config.media_width_mm.unwrap_or(0),
                &options,
            )?;
            crate::native_encoding_plan::validate_records_printable_area(&encoded.page_records)?;
            Ok(())
        }
        models::ADAPTER_EPSON_LABELWORKS => {
            ensure!(
                document_format == "image/png" && copies == 1,
                "仅支持单份 PNG 图像"
            );
            let status = serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone())
                .ok()
                .filter(|s| s.model == printer.config.model);
            if let Some(ref st) = status
                && epson::options::MediaConstraints::from_status(st)
                    .is_ok_and(|c| c.manual_cut_only)
            {
                bail!("该耗材须用剪刀裁切，请选不切割");
            }
            let width = printer.config.media_width_mm.unwrap_or(0);
            let options = epson::options::EpsonOptions::default();
            let encoded = if let Some(ref st) = status {
                epson::options::encode_pages_with_status_options(
                    &printer.config.model,
                    &[bytes],
                    width,
                    1,
                    &options,
                    st,
                    false,
                )?
            } else {
                epson::options::encode_pages_options(
                    &printer.config.model,
                    &[bytes],
                    width,
                    1,
                    &options,
                    false,
                )?
            };
            crate::native_encoding_plan::validate_records_printable_area(&encoded.page_records)?;
            Ok(())
        }
        models::ADAPTER_BROTHER_QL
        | models::ADAPTER_BROTHER_QL2
        | models::ADAPTER_BROTHER_FBPL
        | models::ADAPTER_BROTHER_TDRJ => {
            bail!("请通过编辑或快速打印提交")
        }
        models::ADAPTER_BROTHER_VC500W => {
            bail!("请通过编辑提交")
        }
        _ => bail!("不支持该接入方式"),
    }
}
