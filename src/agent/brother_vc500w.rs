//! Platform-side local-agent integration for Brother VC-500W (`brother_vc500w` / `vc-zink`) USB
//! printers: probe decoding (`<config.xml>\0<status.xml>`), roll width alignment, mid/post-print
//! status updates preserving cached `/config.xml`, and native RGB24 print dispatch.

use crate::{
    model::{Printer, PrinterInput},
    print_profiles,
    print_settings::PrintSettings,
    protocol::{
        brother_vc500w,
        device_state::{ObservedUpdate, PrintFailure},
    },
    worker,
};
use anyhow::{Context, Result, ensure};
use image::ImageDecoder;
use lp_agent_proto::{
    BrotherVc500wDispatchPlan, BrotherVc500wUsbPlan, ByteRange, ExpectedBrotherVc500wMedia,
    ExpectedMedia, MAX_PAYLOAD_BYTES, RawStatusFormat, TransportKind, TransportPlan,
};
use serde_json::{Value, json};
use std::io::Cursor;

fn vc500w_source_tag(transport_kind: TransportKind) -> &'static str {
    match transport_kind {
        TransportKind::WifiDirect => "brother_vc500w_agent_wifi_direct",
        _ => "brother_vc500w_agent_usb",
    }
}

/// Decodes a combined `<config.xml>\0<status.xml>` USB or Wi-Fi Direct probe payload into the
/// platform's standard VC-500W observation shape.
pub(crate) fn decode_probe_observation(
    p: &PrinterInput,
    transport_kind: TransportKind,
    raw: &[u8],
    status_format: Option<RawStatusFormat>,
) -> Result<(String, Value)> {
    ensure!(
        matches!(
            transport_kind,
            TransportKind::Usb | TransportKind::WifiDirect
        ),
        "暂不支持该代理连接方式"
    );
    if let Some(fmt) = status_format {
        ensure!(
            fmt == RawStatusFormat::BrotherVc500wXml,
            "设备状态格式不匹配"
        );
    }
    let sep = raw
        .iter()
        .position(|&b| b == 0x00)
        .context("设备状态数据不完整")?;
    let config = brother_vc500w::parse_config_xml(&raw[..sep])?;
    let status = brother_vc500w::parse_status_xml(&raw[sep + 1..])?;
    let summary = brother_vc500w::summarize(&status, Some(&config));
    let snapshot = brother_vc500w::Vc500wProbeSnapshot {
        config,
        status,
        summary,
    };
    let (cat, mut cap) = worker::brother_vc500w_observation(p, snapshot)?;
    cap["source"] = json!(vc500w_source_tag(transport_kind));
    Ok((cat, cap))
}

/// Decodes a pre-start (`<config.xml>\0<status.xml>`) or mid/post-print (`<status.xml>`) USB or
/// Wi-Fi Direct status update while preserving previously observed `/config.xml` metadata when
/// only `/status.xml` is reported.
pub(crate) fn decode_observed_update(
    printer: &Printer,
    transport_kind: TransportKind,
    raw: &[u8],
) -> Result<ObservedUpdate> {
    ensure!(
        matches!(
            transport_kind,
            TransportKind::Usb | TransportKind::WifiDirect
        ),
        "暂不支持该代理连接方式"
    );
    if raw.contains(&0x00) {
        let (status, capabilities) =
            decode_probe_observation(&printer.config, transport_kind, raw, None)?;
        return Ok(ObservedUpdate {
            status,
            capabilities,
        });
    }
    let status = brother_vc500w::parse_status_xml(raw)?;
    let source_tag = vc500w_source_tag(transport_kind);
    if let Some(config) = print_profiles::vc500w_live_config(printer) {
        let summary = brother_vc500w::summarize(&status, Some(&config));
        let snapshot = brother_vc500w::Vc500wProbeSnapshot {
            config,
            status,
            summary,
        };
        let (category, mut cap) = worker::brother_vc500w_observation(&printer.config, snapshot)?;
        cap["source"] = json!(source_tag);
        return Ok(ObservedUpdate {
            status: category,
            capabilities: cap,
        });
    }
    let summary = brother_vc500w::summarize(&status, None);
    let mut cap = serde_json::to_value(&status)?;
    cap["source"] = json!(source_tag);
    cap["remain_inches"] = json!(summary.remain_inches);
    cap["low_media_warning"] = json!(summary.low_media_warning);
    cap["loaded_roll"] = serde_json::to_value(&summary.loaded_roll)?;
    cap["device_state"] = serde_json::to_value(&summary.device_state)?;
    Ok(ObservedUpdate {
        status: summary.device_state.category,
        capabilities: cap,
    })
}

/// Extracts the reported CZ roll nominal width (`9`, `12`, `19`, `25`, `50`) for idle width alignment.
pub(crate) fn reported_roll_width(cap: &Value) -> Option<u8> {
    cap["loaded_roll"]["nominal_width_mm"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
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

fn vc500w_page_input<'a>(
    bytes: &'a [u8],
    roll: &'static brother_vc500w::Vc500wRoll,
    crossweb_dpi: u32,
    lpi: u32,
) -> Result<brother_vc500w::Vc500wPageInput<'a>> {
    let decoder =
        image::codecs::png::PngDecoder::new(Cursor::new(bytes)).context("无法读取 PNG 图像尺寸")?;
    let (w, h) = decoder.dimensions();
    let (orientation, includes_overprint_bleed) =
        print_profiles::vc500w_infer_page_geometry_hint(w, h, roll, crossweb_dpi, lpi);
    Ok(brother_vc500w::Vc500wPageInput {
        image: brother_vc500w::Vc500wImageInput::Encoded(bytes),
        orientation,
        design_roll: None,
        includes_overprint_bleed,
    })
}

/// Builds the deduplicated RGB24 + XML payload blob, expected cassette snapshot, and
/// `TransportPlan::BrotherVc500wUsb` / `BrotherVc500wWifiDirect` for a queued native VC-500W job.
pub(crate) fn build_dispatch(
    printer: &Printer,
    transport_kind: TransportKind,
    source: &[&[u8]],
    copies: u16,
    order: &[usize],
    settings: &PrintSettings,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    if !matches!(
        transport_kind,
        TransportKind::Usb | TransportKind::WifiDirect
    ) {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "暂不支持该代理连接方式",
            false,
        )));
    }
    let mut options = print_profiles::vc500w_options(settings)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let config = print_profiles::vc500w_live_config(printer)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    let status = print_profiles::vc500w_live_status(printer)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    if let Err(err) = brother_vc500w::check_ready(&status, Some(&config)) {
        let busy = brother_vc500w::evaluate(&status, Some(&config)).recoverable_busy;
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            err.to_string(),
            busy,
        )));
    }
    let roll = config.loaded_roll().ok_or_else(|| {
        anyhow::Error::new(PrintFailure::pre_start("未装标签卷或不支持该卷规格", false))
    })?;
    let expected_cassette = config
        .media_feature
        .cassette_type
        .as_deref()
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("未装标签卷", false)))?;
    let resolved_mode = config
        .resolve_mode(options.mode)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    let page_inputs: Vec<_> = if is_standard_collated_order(source.len(), copies, order) {
        options.copies = u8::try_from(copies)
            .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("份数超出范围", false)))?;
        source
            .iter()
            .copied()
            .map(|b| vc500w_page_input(b, roll, config.crossweb_dpi, resolved_mode.lpi))
            .collect::<Result<_>>()
            .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?
    } else {
        options.copies = 1;
        order
            .iter()
            .map(|&idx| {
                vc500w_page_input(source[idx], roll, config.crossweb_dpi, resolved_mode.lpi)
            })
            .collect::<Result<_>>()
            .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?
    };

    let encoded = brother_vc500w::encode_job(&config, &page_inputs, &options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let total_pages = encoded.total_dispatches();

    let mut blob =
        Vec::with_capacity(encoded.plan.unique_rgb_bytes + encoded.plan.dispatches.len() * 512);
    let mut rgb_ranges = Vec::with_capacity(encoded.pages.len());
    for page in &encoded.pages {
        let offset = blob.len();
        let len = page.raw_rgb.len();
        blob.extend_from_slice(&page.raw_rgb);
        rgb_ranges.push(ByteRange { offset, len });
    }
    let mut dispatches = Vec::with_capacity(total_pages);
    for d in &encoded.plan.dispatches {
        let xml_bytes = d.xml_command.as_bytes();
        let offset = blob.len();
        let len = xml_bytes.len();
        blob.extend_from_slice(xml_bytes);
        dispatches.push(BrotherVc500wDispatchPlan {
            xml_command: ByteRange { offset, len },
            raw_rgb: rgb_ranges[d.source_page_index],
        });
    }
    if blob.len() > MAX_PAYLOAD_BYTES {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "打印数据超过 10 MB",
            false,
        )));
    }

    let expected_media = Some(ExpectedMedia::BrotherVc500w(ExpectedBrotherVc500wMedia {
        cassette_type: expected_cassette.to_owned(),
    }));
    let inner = BrotherVc500wUsbPlan {
        dispatches,
        chunk_size: brother_vc500w::VC500W_WRITE_CHUNK_BYTES,
        read_ack_timeout_ms: 5_000,
        data_ack_timeout_ms: 30_000,
        write_timeout_ms: 30_000,
        completion_timeout_ms: 300_000,
        busy_send_retries: 10,
    };
    let plan = match transport_kind {
        TransportKind::WifiDirect => TransportPlan::BrotherVc500wWifiDirect(inner),
        _ => TransportPlan::BrotherVc500wUsb(inner),
    };
    Ok((blob, total_pages, expected_media, plan))
}
