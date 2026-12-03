//! Printable-area mask validation backed solely by authoritative [`EncodedPageRecord`] output
//! emitted during the target protocol encoder's wire pass.
//!
//! A page is rejected with [`MASKED_CONTENT_ERROR`] if and only if its input contained visible
//! ink (`raw_has_ink == true`) and the device's wire encoder masked 100% of that ink away
//! (`effective_has_ink == false`). Intentionally blank (all-white) pages (`raw_has_ink == false`)
//! remain allowed.
use crate::{
    model::Printer, models::ADAPTER_EPSON_LABELWORKS,
    native_page_records::encode_adapter_records_slices, native_pool_precut::precheck_err,
    print_settings::PrintSettings, protocol::page_record::EncodedPageRecord,
};
use anyhow::{Context, Result};

pub(crate) const MASKED_CONTENT_ERROR: &str = "内容超出可打印区域或输出为空白";

/// Rejects an encoded job when any page had source ink that was 100% masked out by the device.
pub(crate) fn validate_records_printable_area(records: &[EncodedPageRecord]) -> Result<()> {
    if records.iter().any(EncodedPageRecord::is_totally_masked) {
        return Err(precheck_err(MASKED_CONTENT_ERROR));
    }
    Ok(())
}

/// Encodes each unique source page once through `printer`'s real protocol encoder (without
/// group-first leading-blank padding) so pool candidates reuse exact per-source pixel digests,
/// masking flags, and nominal/feed lengths across split-boundary searches.
pub(crate) fn encode_unique_source_records(
    printer: &Printer,
    pages: &[Vec<u8>],
    settings: &PrintSettings,
) -> Result<Vec<EncodedPageRecord>> {
    let mut check_settings = settings.clone();
    check_settings.cut_first_group_n = None;
    if printer.config.adapter == ADAPTER_EPSON_LABELWORKS
        && check_settings.pre_print_cut == Some(false)
    {
        // Avoid adding spurious group-first leading-blank padding when testing non-first pages
        // individually; padding is added later per actual output position.
        check_settings.pre_print_cut = Some(true);
    }
    let mut out = Vec::with_capacity(pages.len());
    for (idx, page) in pages.iter().enumerate() {
        let slice = [page.as_slice()];
        let mut encoded =
            encode_adapter_records_slices(printer, &slice, &[0], 1, &check_settings, false)?;
        let mut rec = encoded.page_records.pop().context("编码器未产出逐张记录")?;
        rec.source_page_index = idx;
        out.push(rec);
    }
    Ok(out)
}

/// Rejects an allocation when any referenced source page would be 100% masked out on the target.
pub(crate) fn validate_slice_printable_area(masked_out: &[bool], indices: &[usize]) -> Result<()> {
    if indices
        .iter()
        .any(|&i| masked_out.get(i).copied().unwrap_or(false))
    {
        return Err(precheck_err(MASKED_CONTENT_ERROR));
    }
    Ok(())
}
