//! Platform-side local-agent integration for Brother next-generation QL2 (`brother_ql2` /
//! `ql2-bson`) USB printers: probe decoding (32-byte status + optional 159-byte DC1 media chip),
//! continuous width alignment, native print dispatch with automatic Mode 9 / TIFF selection, and
//! device cancel RPC.

use crate::{
    AppState,
    agent::{channels, transport},
    model::{Printer, PrinterInput},
    models, print_profiles,
    print_settings::PrintSettings,
    protocol::{
        brother_ql2::{self, Ql2Compression, Ql2Status},
        device_state::{ObservedUpdate, PrintFailure},
    },
    worker,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherQl2UsbPlan, ByteRange, DeviceCancelRequest, ExpectedBrotherQl2Media,
    ExpectedMedia, MAX_PAYLOAD_BYTES, MessageBody, TransportKind, TransportPlan,
};
use serde_json::{Value, json};
use std::time::Duration;

const CANCEL_RPC_TIMEOUT: Duration = Duration::from_secs(15);

/// Decodes a 32-byte Brother QL2 status frame plus optional raw DC1 media-chip frame into the
/// platform's standard QL2 observation (`brother_ql2_status` on USB, `brother_ql2_agent_bt` on
/// Bluetooth Classic so channel unlink can distinguish Bluetooth observations).
pub(crate) fn decode_probe_observation(
    p: &PrinterInput,
    transport_kind: TransportKind,
    raw_status: &[u8],
    raw_media_chip_b64: Option<&str>,
) -> Result<(String, Value)> {
    ensure!(
        matches!(
            transport_kind,
            TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
        ),
        "暂不支持该代理连接方式"
    );
    let ql2 = models::find(&p.adapter, &p.model)
        .and_then(models::Model::brother_ql2)
        .context("不支持该机型")?;
    let status = brother_ql2::parse_status_slice(raw_status)?;
    let chip = raw_media_chip_b64
        .and_then(|b64| STANDARD.decode(b64).ok())
        .and_then(|bytes| brother_ql2::decode_dc1_response(&bytes).ok())
        .map(|raw_chip| raw_chip.summarize(Some(ql2)));
    let (cat, mut cap) = worker::brother_ql2_observation(p, status, chip)?;
    if transport_kind == TransportKind::BtClassic {
        cap["source"] = json!("brother_ql2_agent_bt");
    }
    Ok((cat, cap))
}

/// Decodes a post-job or mid-print 32-byte Brother QL2 status frame while preserving the
/// previously read DC1 `media_chip` summary whenever the loaded roll geometry and color mode
/// remain unchanged.
pub(crate) fn decode_observed_update(
    printer: &Printer,
    transport_kind: TransportKind,
    raw_status: &[u8],
) -> Result<ObservedUpdate> {
    ensure!(
        matches!(
            transport_kind,
            TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
        ),
        "暂不支持该代理连接方式"
    );
    let status = brother_ql2::parse_status_slice(raw_status)?;
    let preserved_chip = preserved_chip_for_status(printer, &status);
    let (category, mut capabilities) =
        worker::brother_ql2_observation(&printer.config, status, preserved_chip)?;
    if transport_kind == TransportKind::BtClassic {
        capabilities["source"] = json!("brother_ql2_agent_bt");
    }
    if capabilities.get("media_chip").is_none() {
        // Explicit `null` clears any stale `media_chip` when merged over pre-print capabilities.
        capabilities["media_chip"] = Value::Null;
    }
    Ok(ObservedUpdate {
        status: category,
        capabilities,
    })
}

fn preserved_chip_for_status(
    printer: &Printer,
    next: &Ql2Status,
) -> Option<brother_ql2::Ql2LoadedChipMedia> {
    let prev: Ql2Status = serde_json::from_value(printer.capabilities.clone()).ok()?;
    let prev_kind = brother_ql2::Ql2MediaKind::from_status_code(prev.media_type)?;
    let next_kind = brother_ql2::Ql2MediaKind::from_status_code(next.media_type)?;
    if prev.series_code != next.series_code
        || prev.model_code != next.model_code
        || prev_kind != next_kind
        || prev.media_width_code != next.media_width_code
        || prev.media_length_code != next.media_length_code
        || prev.color_mode_code != next.color_mode_code
    {
        return None;
    }
    serde_json::from_value(printer.capabilities.get("media_chip")?.clone()).ok()
}

/// Extracts the reported continuous-roll width code (`12..=104`) for idle printer width alignment.
/// Die-cut labels return `None` so configured width is not overwritten with a non-continuous roll.
pub(crate) fn reported_continuous_width(cap: &Value) -> Option<u8> {
    if cap["loaded_media"]["kind"] != "continuous" {
        return None;
    }
    cap["media_width_code"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())
}

/// Builds the encoded payload blob, `ExpectedMedia::BrotherQl2`, and `TransportPlan::BrotherQl2Usb`
/// / `BrotherQl2BtClassic` / `BrotherQl2WifiDirect` for a queued native Brother QL2 print job.
pub(crate) fn build_dispatch(
    printer: &Printer,
    transport_kind: TransportKind,
    pages: &[&[u8]],
    settings: &PrintSettings,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    if !matches!(
        transport_kind,
        TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
    ) {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "暂不支持该代理连接方式",
            false,
        )));
    }
    let ql2 = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(models::Model::brother_ql2)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("不支持该机型", false)))?;
    let expected: Ql2Status = serde_json::from_value(printer.capabilities.clone())
        .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    let (media, mut options) = print_profiles::ql2_options(settings, printer)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    if let Err(err) = brother_ql2::check_ready_for(&expected, ql2, &media) {
        let busy = brother_ql2::evaluate_for_media(&expected, &media).recoverable_busy;
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            err.to_string(),
            busy,
        )));
    }
    if options.two_color && expected.color_mode_code != 0x00 && !expected.is_two_color_roll() {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "未装黑红卷",
            false,
        )));
    }

    // Automatic compression selection from live status byte 15 bit 0 (Mode 9 for monochrome when
    // supported, TIFF PackBits otherwise and always for two-color).
    options.compression = if !options.two_color && expected.supports_mode9() {
        Ql2Compression::Mode9
    } else {
        Ql2Compression::Tiff
    };
    // Bidirectional USB transport requires automatic status notifications (`ESC i ! 00`).
    options.auto_status_notify = true;

    let encoded = brother_ql2::encode_job(ql2, pages, &media, &options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let total_pages = encoded.pages.len();
    let mut blob = Vec::with_capacity(encoded.encoded_bytes);
    let mut ranges = Vec::with_capacity(total_pages);
    for page in encoded.pages {
        let offset = blob.len();
        let len = page.len();
        blob.extend_from_slice(&page);
        ranges.push(ByteRange { offset, len });
    }
    if blob.len() > MAX_PAYLOAD_BYTES {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "打印数据超过 10 MB",
            false,
        )));
    }

    let expected_media = Some(ExpectedMedia::BrotherQl2(ExpectedBrotherQl2Media {
        series_code: expected.series_code,
        model_code: expected.model_code,
        media_type: expected.media_type,
        media_width_code: expected.media_width_code,
        media_length_code: expected.media_length_code,
        require_two_color: options.two_color,
        require_mode9: options.compression == Ql2Compression::Mode9,
        expected_color_mode_code: Some(expected.color_mode_code),
    }));
    let plan = match transport_kind {
        TransportKind::WifiDirect => transport::wifi::brother_ql2_wifi_direct_plan(ql2, ranges),
        TransportKind::BtClassic => TransportPlan::BrotherQl2BtClassic(BrotherQl2UsbPlan {
            pages: ranges,
            chunk_size: 1_000,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 10_000,
            write_timeout_ms: 60_000,
            print_timeout_ms: 150_000,
        }),
        _ => TransportPlan::BrotherQl2Usb(BrotherQl2UsbPlan {
            pages: ranges,
            chunk_size: 10_240,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 10_000,
            write_timeout_ms: 60_000,
            print_timeout_ms: 150_000,
        }),
    };
    Ok((blob, total_pages, expected_media, plan))
}

/// Sends a `device.cancel` RPC to the local agent for a USB, Bluetooth Classic, or Wi-Fi Direct
/// Brother QL2 printer.
pub async fn cancel_printer_job(state: &AppState, printer: &Printer) -> Result<()> {
    let channel = channels::resolve_channel(state, printer)?;
    ensure!(
        matches!(
            channel.transport,
            TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
        ),
        "该连接方式暂不支持取消指令"
    );
    let _slot_guard = state
        .agents
        .acquire_manual_op_slot(
            &channel.agent_id,
            Some(&printer.id),
            &channel.device_key,
            channel.transport,
            channel.adapter_id.as_deref(),
        )
        .await
        .map_err(anyhow::Error::new)?;
    let is_wifi_direct = channel.transport == TransportKind::WifiDirect;
    let req = DeviceCancelRequest {
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        adapter: Some(printer.config.adapter.clone()),
        model: Some(printer.config.model.clone()),
        timeout_ms: Some(if is_wifi_direct {
            transport::wifi::WIFI_DIRECT_PROBE_TIMEOUT_MS
        } else {
            10_000
        }),
    };
    let rpc_timeout = if is_wifi_direct {
        transport::wifi::WIFI_DIRECT_CANCEL_RPC_TIMEOUT
    } else {
        CANCEL_RPC_TIMEOUT
    };
    let reply = state
        .agents
        .send_printer_request(&channel, MessageBody::DeviceCancel(req), rpc_timeout)
        .await?;
    match reply {
        MessageBody::DeviceCancelResult(res) => {
            if res.ok {
                Ok(())
            } else {
                bail!(
                    "{}",
                    transport::short_error_text(
                        res.error_code,
                        res.error_message.as_deref(),
                        transport::wifi_host_status_for(
                            state,
                            &channel.agent_id,
                            channel.transport
                        ),
                    )
                )
            }
        }
        MessageBody::Error(err) => {
            bail!(
                "{}",
                transport::short_error_text(
                    Some(err.code),
                    Some(&err.message),
                    transport::wifi_host_status_for(state, &channel.agent_id, channel.transport),
                )
            )
        }
        _ => bail!("代理返回了意外的取消结果"),
    }
}
