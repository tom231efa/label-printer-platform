//! Unified native per-page record producer interface.
//!
//! Calls each native protocol family's encoder in the same pass that produces wire bytes and
//! returns authoritative [`EncodedAdapterOutput`] (per-page records, optional effective preview
//! PNGs, channel-accurate encoded byte counts, and protocol warnings).
use crate::{
    model::Printer,
    models,
    native_dispatch::{brother_raster_initializes, is_standard_collated_order, vc500w_page_input},
    native_pool_precut::is_agent_channel,
    print_profiles,
    print_settings::{PrintSettings, output_order},
    protocol::{
        brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w, epson,
        page_record::{EffectivePagePreview, EncodedAdapterOutput, EncodedPageRecord},
    },
};
use anyhow::{Context, Result, bail, ensure};

/// Parameters for one authoritative native encoding pass producing per-page records.
pub struct PageRecordEncodeRequest<'a> {
    pub printer: &'a Printer,
    /// Unique source PNG buffers indexed by `order`.
    pub source_pages: &'a [Vec<u8>],
    /// Physical output order referencing indices into `source_pages` (length = `source_pages.len() * copies`
    /// or a compacted recovery/split slice).
    pub order: &'a [usize],
    /// Repeat count for the job (used by adapters whose wire format repeats a batch, such as FBPL and VC-500W).
    pub copies: u16,
    /// Resolved print settings for `printer`.
    pub settings: &'a PrintSettings,
    /// When `true`, renders confirmation preview PNGs from the encoder's exact effective pixels
    /// for every unique source page.
    pub with_preview_pngs: bool,
}

fn remap_records_and_previews(
    records: &mut [EncodedPageRecord],
    previews: &mut Vec<EffectivePagePreview>,
    index_map: &[usize],
) -> Result<()> {
    for rec in records.iter_mut() {
        rec.source_page_index = *index_map
            .get(rec.source_page_index)
            .context("逐张记录源页号越界")?;
    }
    for preview in previews.iter_mut() {
        preview.source_page_index = *index_map
            .get(preview.source_page_index)
            .context("确认图源页号越界")?;
    }
    previews.sort_by_key(|p| p.source_page_index);
    previews.dedup_by_key(|p| p.source_page_index);
    Ok(())
}

/// Runs the target printer's native protocol encoder and returns authoritative per-page records
/// directly from the wire-encoding pass.
pub fn encode_adapter_records(req: &PageRecordEncodeRequest<'_>) -> Result<EncodedAdapterOutput> {
    let slices: Vec<&[u8]> = req.source_pages.iter().map(Vec::as_slice).collect();
    encode_adapter_records_slices(
        req.printer,
        &slices,
        req.order,
        req.copies,
        req.settings,
        req.with_preview_pngs,
    )
}

/// Zero-copy variant of [`encode_adapter_records`] accepting already-borrowed PNG byte slices.
pub(crate) fn encode_adapter_records_slices(
    printer: &Printer,
    source_pages: &[&[u8]],
    order: &[usize],
    copies: u16,
    settings: &PrintSettings,
    with_preview_pngs: bool,
) -> Result<EncodedAdapterOutput> {
    ensure!(!order.is_empty(), "缺少打印页顺序");
    for &idx in order {
        ensure!(idx < source_pages.len(), "打印页索引越界");
    }

    match printer.config.adapter.as_str() {
        models::ADAPTER_EPSON_LABELWORKS => {
            let width = print_profiles::effective_width(printer)?;
            let options = print_profiles::epson_options(&printer.config.model, settings)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source_pages[i]).collect();
            let mut encoded =
                match serde_json::from_value::<epson::EpsonStatus>(printer.capabilities.clone()) {
                    Ok(status) if status.model == printer.config.model => {
                        epson::options::encode_pages_with_status_options(
                            &printer.config.model,
                            &pages,
                            width,
                            1,
                            &options,
                            &status,
                            with_preview_pngs,
                        )?
                    }
                    _ => epson::options::encode_pages_options(
                        &printer.config.model,
                        &pages,
                        width,
                        1,
                        &options,
                        with_preview_pngs,
                    )?,
                };
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                order,
            )?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes: encoded.encoded_bytes,
                exact_encoded_bytes: true,
                warnings: encoded.warnings,
            })
        }
        models::ADAPTER_BROTHER_RASTER => {
            let width = print_profiles::effective_width(printer)?;
            let options = print_profiles::brother_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source_pages[i]).collect();
            let mut encoded = brother::encode_job_with_options(
                &pages,
                width,
                &options,
                brother_raster_initializes(printer),
                with_preview_pngs,
            )?;
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                order,
            )?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes: encoded.encoded_bytes,
                exact_encoded_bytes: true,
                warnings: Vec::new(),
            })
        }
        models::ADAPTER_BROTHER_QL => {
            let ql = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source_pages[i]).collect();
            let mut encoded = brother_ql::encoding::encode_job_with_options(
                ql,
                &pages,
                media,
                &options,
                with_preview_pngs,
            )?;
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                order,
            )?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes: encoded.encoded_bytes,
                exact_encoded_bytes: true,
                warnings: Vec::new(),
            })
        }
        models::ADAPTER_BROTHER_QL2 => {
            let ql2 = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_ql2)
                .context("不支持该机型")?;
            let (media, options) = print_profiles::ql2_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source_pages[i]).collect();
            let mut encoded = brother_ql2::encoding::encode_job_with_options(
                ql2,
                &pages,
                &media,
                &options,
                with_preview_pngs,
            )?;
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                order,
            )?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes: encoded.encoded_bytes,
                exact_encoded_bytes: true,
                warnings: Vec::new(),
            })
        }
        models::ADAPTER_BROTHER_TDRJ => {
            let model = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(models::Model::brother_tdrj)
                .context("不支持该机型")?;
            let (_resolved, options) = print_profiles::tdrj_options(settings, printer)?;
            let pages: Vec<&[u8]> = order.iter().map(|&i| source_pages[i]).collect();
            let mut encoded =
                brother_tdrj::encode_job_with_options(model, &pages, &options, with_preview_pngs)?;
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                order,
            )?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes: encoded.encoded_bytes,
                exact_encoded_bytes: true,
                warnings: Vec::new(),
            })
        }
        models::ADAPTER_BROTHER_FBPL => {
            let mut options = print_profiles::fbpl_options(settings, printer)?;
            let standard_order = output_order(source_pages.len(), copies, settings).ok();
            let index_map: Vec<usize> = if standard_order.as_deref() == Some(order) {
                options.copies = copies;
                options.collate = settings.collate;
                let mut source_order: Vec<usize> = (0..source_pages.len()).collect();
                if settings.reverse_order {
                    source_order.reverse();
                }
                source_order
            } else {
                options.copies = 1;
                options.collate = true;
                order.to_vec()
            };
            let ordered_pages: Vec<&[u8]> = index_map.iter().map(|&i| source_pages[i]).collect();
            let mut encoded = brother_fbpl::encoding::encode_job_with_options(
                &printer.config.model,
                &ordered_pages,
                &options,
                with_preview_pngs,
            )?;
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                &index_map,
            )?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes: encoded.encoded_bytes,
                exact_encoded_bytes: true,
                warnings: encoded.warnings,
            })
        }
        models::ADAPTER_BROTHER_VC500W => {
            let mut options = print_profiles::vc500w_options(settings)?;
            let config = print_profiles::vc500w_live_config(printer).context("请先同步设备状态")?;
            let roll = config.loaded_roll().context("未装标签卷或不支持该卷规格")?;
            let resolved_mode = config.resolve_mode(options.mode)?;
            let index_map: Vec<usize> =
                if is_standard_collated_order(source_pages.len(), copies, order) {
                    options.copies = u8::try_from(copies).context("份数超出范围")?;
                    (0..source_pages.len()).collect()
                } else {
                    options.copies = 1;
                    order.to_vec()
                };
            let page_inputs: Vec<_> = index_map
                .iter()
                .map(|&idx| {
                    vc500w_page_input(
                        source_pages[idx],
                        roll,
                        config.crossweb_dpi,
                        resolved_mode.lpi,
                    )
                })
                .collect::<Result<_>>()?;
            let mut encoded = brother_vc500w::encoding::encode_job_with_options(
                &config,
                &page_inputs,
                &options,
                with_preview_pngs,
            )?;
            remap_records_and_previews(
                &mut encoded.page_records,
                &mut encoded.source_previews,
                &index_map,
            )?;
            let xml_bytes: usize = encoded
                .plan
                .dispatches
                .iter()
                .map(|d| d.xml_command.len())
                .sum();
            let rgb_bytes = if is_agent_channel(printer) {
                encoded.plan.unique_rgb_bytes
            } else {
                usize::try_from(encoded.plan.total_wire_rgb_bytes).context("打印数据超出上限")?
            };
            let encoded_bytes = rgb_bytes
                .checked_add(xml_bytes)
                .context("打印数据超出上限")?;
            Ok(EncodedAdapterOutput {
                page_records: encoded.page_records,
                effective_previews: with_preview_pngs.then_some(encoded.source_previews),
                encoded_bytes,
                exact_encoded_bytes: true,
                warnings: Vec::new(),
            })
        }
        _ => bail!("该设备不支持此打印方式"),
    }
}
